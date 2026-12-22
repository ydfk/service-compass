use chrono::Utc;
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    models::{monitor::MonitorRow, notification::NotificationEvent},
    monitor::CheckResult,
    notify::{self, SendResult, aggregation, policy},
    state::AppState,
};

#[derive(FromRow)]
struct DeliveryTarget {
    channel_id: String,
    channel_type: String,
    config_secret: String,
    cooldown_sec: i64,
    notify_on_down: bool,
    notify_on_recovery: bool,
    notify_on_warning: bool,
}

pub async fn dispatch(
    state: &AppState,
    monitor: &MonitorRow,
    previous: &str,
    consecutive_failures: i64,
    result: &CheckResult,
    checked_at: &str,
) {
    let failure_threshold = policy::setting_i64(state, "notification_failure_threshold", 2).await;
    let Some(event_type) = policy::event_type(
        previous,
        &result.status,
        consecutive_failures,
        failure_threshold,
    ) else {
        return;
    };
    let aggregate_http = matches!(monitor.monitor_type.as_str(), "http" | "http_keyword")
        && matches!(event_type, "monitor_down" | "monitor_recovery");
    if aggregate_http {
        aggregation::cancel_opposite(state, &monitor.id, event_type).await;
    }
    let targets = sqlx::query_as::<_, DeliveryTarget>(
        "SELECT c.id AS channel_id, c.channel_type, c.config_secret, r.cooldown_sec, \
         r.notify_on_down, r.notify_on_recovery, r.notify_on_warning \
         FROM notification_rules r JOIN notification_channels c ON c.id = r.channel_id \
         WHERE r.enabled = 1 AND c.enabled = 1 AND (r.monitor_id IS NULL OR r.monitor_id = ?)",
    )
    .bind(&monitor.id)
    .fetch_all(&state.pool)
    .await;
    let Ok(targets) = targets else {
        tracing::warn!(monitor_id = %monitor.id, "读取通知规则失败");
        return;
    };
    if targets.is_empty() {
        return;
    }
    let aggregation_window_sec = if aggregate_http {
        policy::setting_i64(state, "notification_http_aggregation_window_sec", 120).await
    } else {
        0
    };
    let client = notify::http_client();
    let mut event = None;
    let group_burst_settings = if event_type == "monitor_down" {
        Some((
            policy::setting_i64(state, "notification_group_burst_limit", 3).await,
            policy::setting_i64(state, "notification_group_burst_window_sec", 120).await,
        ))
    } else {
        None
    };
    for target in targets {
        if event_type == "monitor_recovery"
            && !policy::should_send_recovery(state, &monitor.id, &target.channel_id, previous).await
        {
            continue;
        }
        if !enabled_for(&target, event_type) {
            continue;
        }
        if event_type == "monitor_down"
            && is_cert_transport_failure(&monitor.monitor_type, result)
            && http_notification_covers_service(
                state,
                monitor.service_id.as_deref(),
                &target.channel_id,
            )
            .await
        {
            tracing::info!(
                monitor_id = %monitor.id,
                channel_id = %target.channel_id,
                "证书连接故障由同服务 HTTP 监控覆盖，跳过重复通知"
            );
            continue;
        }
        if event_type == "monitor_down"
            && policy::has_open_event(state, &monitor.id, &target.channel_id, "monitor_down").await
        {
            continue;
        }
        if event_type != "monitor_recovery"
            && policy::in_cooldown(
                state,
                &monitor.id,
                &target.channel_id,
                event_type,
                target.cooldown_sec,
            )
            .await
        {
            continue;
        }
        let config = state
            .secrets
            .decrypt(&target.config_secret)
            .ok()
            .and_then(|value| serde_json::from_str(&value).ok());
        let Some(config) = config else {
            tracing::warn!(channel_id = %target.channel_id, "通知配置解密失败");
            record_delivery(
                state,
                monitor,
                Some(&target.channel_id),
                event_type,
                None,
                Some("通知配置解密失败".into()),
            )
            .await;
            continue;
        };
        if !channel_allows_service(&config, monitor.service_id.as_deref()) {
            continue;
        }
        if aggregation_window_sec > 0 {
            aggregation::enqueue(
                state,
                &monitor.id,
                &target.channel_id,
                event_type,
                aggregation_window_sec,
            )
            .await;
            continue;
        }
        if let Some((limit, window_sec)) = group_burst_settings
            && policy::group_burst_limited(
                state,
                monitor.service_id.as_deref(),
                &target.channel_id,
                limit,
                window_sec,
            )
            .await
        {
            tracing::info!(
                monitor_id = %monitor.id,
                channel_id = %target.channel_id,
                "同一分组告警风暴限流中，跳过发送"
            );
            continue;
        }
        if event.is_none() {
            let service = load_service(state, monitor).await;
            event = Some(NotificationEvent {
                event_type: event_type.into(),
                monitor_id: monitor.id.clone(),
                monitor_name: monitor.name.clone(),
                check_label: check_label(monitor).into(),
                service_name: service.as_ref().map(|item| item.name.clone()),
                space_name: service.as_ref().and_then(|item| item.space_name.clone()),
                group_name: service.as_ref().and_then(|item| item.group_name.clone()),
                status: result.status.clone(),
                message: result
                    .error_message
                    .clone()
                    .unwrap_or_else(|| default_message(&result.status)),
                target: notify::resolve_monitor_target(
                    monitor,
                    service.as_ref().and_then(|item| item.local_url.as_deref()),
                    service.as_ref().and_then(|item| item.public_url.as_deref()),
                ),
                latency_ms: result.latency_ms,
                status_code: result.status_code,
                checked_at: checked_at.into(),
            });
        }
        match notify::send(
            client,
            &target.channel_type,
            &config,
            event.as_ref().expect("通知事件应已初始化"),
        )
        .await
        {
            Ok(result) => {
                record_delivery(
                    state,
                    monitor,
                    Some(&target.channel_id),
                    event_type,
                    Some(result),
                    None,
                )
                .await
            }
            Err(error) => {
                let message = notify::redact_sensitive_text(&error.to_string());
                let result = notify::failure_result(&error);
                tracing::warn!(
                    channel_id = %target.channel_id,
                    error = %message,
                    "通知发送失败"
                );
                record_delivery(
                    state,
                    monitor,
                    Some(&target.channel_id),
                    event_type,
                    result,
                    Some(message),
                )
                .await;
            }
        }
    }
}

fn is_cert_transport_failure(monitor_type: &str, result: &CheckResult) -> bool {
    monitor_type == "cert"
        && result
            .extra_json
            .as_deref()
            .and_then(|value| serde_json::from_str::<serde_json::Value>(value).ok())
            .and_then(|value| value.get("failure_kind")?.as_str().map(str::to_owned))
            .is_some_and(|kind| kind == "transport")
}

async fn http_notification_covers_service(
    state: &AppState,
    service_id: Option<&str>,
    channel_id: &str,
) -> bool {
    let Some(service_id) = service_id else {
        return false;
    };
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM monitors m \
         JOIN notification_rules r ON (r.monitor_id IS NULL OR r.monitor_id = m.id) \
         JOIN notification_channels c ON c.id = r.channel_id \
         WHERE m.service_id = ? AND m.enabled = 1 \
         AND m.monitor_type IN ('http', 'http_keyword') \
         AND r.channel_id = ? AND r.enabled = 1 AND r.notify_on_down = 1 AND c.enabled = 1",
    )
    .bind(service_id)
    .bind(channel_id)
    .fetch_one(&state.pool)
    .await
    .unwrap_or(0)
        > 0
}

pub(super) fn default_message(status: &str) -> String {
    match status {
        "up" => "healthy",
        "warning" => "warning",
        "down" => "down",
        _ => "unknown",
    }
    .into()
}

pub(super) fn check_label(monitor: &MonitorRow) -> &'static str {
    match monitor.monitor_type.as_str() {
        "http" => "HTTP",
        "http_keyword" => "HTTP 关键字",
        "docker" => "Docker",
        "cert" => "HTTPS 证书",
        "dns" => "DNS",
        "postgres" => "PostgreSQL",
        _ => "监控检查",
    }
}

fn enabled_for(target: &DeliveryTarget, event_type: &str) -> bool {
    match event_type {
        "monitor_down" => target.notify_on_down,
        "monitor_recovery" => target.notify_on_recovery,
        "monitor_warning" => target.notify_on_warning,
        _ => false,
    }
}

pub(super) async fn record_delivery(
    state: &AppState,
    monitor: &MonitorRow,
    channel_id: Option<&str>,
    event_type: &str,
    result: Option<SendResult>,
    error_message: Option<String>,
) {
    let success = result.is_some() && error_message.is_none();
    let (request_method, request_url, request_payload, response_status_code, response_summary) =
        result
            .map(|value| {
                (
                    Some(value.request_method),
                    Some(value.request_url),
                    Some(value.request_payload),
                    Some(i64::from(value.status_code)),
                    Some(value.response_summary),
                )
            })
            .unwrap_or_default();
    let _ = sqlx::query(
        "INSERT INTO notification_deliveries (id, monitor_id, channel_id, event_type, success, \
         request_method, request_url, request_payload, response_status_code, response_summary, error_message, delivered_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(&monitor.id)
    .bind(channel_id)
    .bind(event_type)
    .bind(success)
    .bind(request_method)
    .bind(request_url)
    .bind(request_payload)
    .bind(response_status_code)
    .bind(response_summary)
    .bind(
        error_message
            .as_deref()
            .map(notify::redact_sensitive_text),
    )
    .bind(Utc::now().to_rfc3339())
    .execute(&state.pool)
    .await;
    if success && let Some(channel_id) = channel_id {
        policy::update_open_event(state, &monitor.id, channel_id, event_type).await;
    }
}

#[derive(FromRow)]
pub(super) struct ServiceContext {
    name: String,
    space_name: Option<String>,
    group_name: Option<String>,
    local_url: Option<String>,
    public_url: Option<String>,
}

pub(super) async fn load_service(state: &AppState, monitor: &MonitorRow) -> Option<ServiceContext> {
    let id = monitor.service_id.as_deref()?;
    sqlx::query_as(
        "SELECT s.name, sp.name AS space_name, g.name AS group_name, s.local_url, s.public_url FROM services s \
         LEFT JOIN groups g ON g.id = s.group_id \
         LEFT JOIN spaces sp ON sp.id = g.space_id WHERE s.id = ?",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await
    .ok()
    .flatten()
}

pub(super) fn channel_allows_service(config: &serde_json::Value, service_id: Option<&str>) -> bool {
    let Some(service_ids) = config
        .get("service_ids")
        .and_then(serde_json::Value::as_array)
        .filter(|items| !items.is_empty())
    else {
        return true;
    };
    let Some(service_id) = service_id else {
        return false;
    };
    service_ids
        .iter()
        .filter_map(serde_json::Value::as_str)
        .any(|item| item == service_id)
}

#[cfg(test)]
mod tests {
    use super::{default_message, is_cert_transport_failure};
    use crate::monitor::CheckResult;

    #[test]
    fn default_recovery_message_is_healthy() {
        assert_eq!(default_message("up"), "healthy");
    }

    #[test]
    fn only_tagged_certificate_transport_failures_are_deduplicated() {
        let mut transport = CheckResult::down("证书检查超时");
        transport.extra_json = Some(r#"{"failure_kind":"transport"}"#.into());
        assert!(is_cert_transport_failure("cert", &transport));
        assert!(!is_cert_transport_failure(
            "cert",
            &CheckResult::down("TLS 证书握手失败")
        ));
        assert!(!is_cert_transport_failure("http", &transport));
    }
}
