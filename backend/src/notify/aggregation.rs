use std::time::Duration;

use anyhow::Result;
use chrono::{Duration as ChronoDuration, Utc};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    models::monitor::MonitorRow,
    notify::{self, SendResult, dispatcher, policy},
    state::AppState,
};

mod message;

#[derive(Clone, FromRow)]
struct PendingEvent {
    monitor_id: String,
    channel_id: String,
    event_type: String,
}

#[derive(FromRow)]
struct PendingContext {
    service_name: Option<String>,
    local_url: Option<String>,
    public_url: Option<String>,
    group_id: Option<String>,
    group_name: Option<String>,
    space_name: Option<String>,
    current_status: String,
    last_checked_at: Option<String>,
    last_latency_ms: Option<i64>,
    last_error: Option<String>,
}

#[derive(FromRow)]
struct PendingChannel {
    id: String,
    channel_type: String,
    config_secret: String,
}

struct Candidate {
    pending: PendingEvent,
    monitor: MonitorRow,
    context: PendingContext,
}

pub fn start(state: AppState) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(2));
        loop {
            ticker.tick().await;
            if let Err(error) = flush_pending(&state).await {
                tracing::warn!(?error, "刷新 HTTP 聚合通知队列失败");
            }
        }
    });
}

pub async fn enqueue(
    state: &AppState,
    monitor_id: &str,
    channel_id: &str,
    event_type: &str,
    window_sec: i64,
) {
    let now = Utc::now();
    let result = sqlx::query(
        "INSERT OR IGNORE INTO notification_pending_events \
         (monitor_id, channel_id, event_type, due_at, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(monitor_id)
    .bind(channel_id)
    .bind(event_type)
    .bind((now + ChronoDuration::seconds(window_sec.max(1))).to_rfc3339())
    .bind(now.to_rfc3339())
    .execute(&state.pool)
    .await;
    match result {
        Ok(result) if result.rows_affected() > 0 => tracing::info!(
            monitor_id,
            channel_id,
            event_type,
            window_sec,
            "HTTP 通知已进入聚合等待窗口"
        ),
        Ok(_) => {}
        Err(error) => tracing::warn!(monitor_id, channel_id, ?error, "HTTP 通知入队失败"),
    }
}

pub async fn cancel_opposite(state: &AppState, monitor_id: &str, event_type: &str) {
    let opposite = match event_type {
        "monitor_down" => "monitor_recovery",
        "monitor_recovery" => "monitor_down",
        _ => return,
    };
    let result = sqlx::query(
        "DELETE FROM notification_pending_events WHERE monitor_id = ? AND event_type = ?",
    )
    .bind(monitor_id)
    .bind(opposite)
    .execute(&state.pool)
    .await;
    if let Ok(result) = result
        && result.rows_affected() > 0
    {
        tracing::info!(monitor_id, opposite, "监控状态反转，取消待发送 HTTP 通知");
    }
}

async fn flush_pending(state: &AppState) -> Result<()> {
    let pending = sqlx::query_as::<_, PendingEvent>(
        "SELECT monitor_id, channel_id, event_type \
         FROM notification_pending_events WHERE due_at <= ? ORDER BY due_at LIMIT 50",
    )
    .bind(Utc::now().to_rfc3339())
    .fetch_all(&state.pool)
    .await?;
    let threshold = policy::setting_i64(state, "notification_http_aggregation_threshold", 2)
        .await
        .max(2);
    for due in pending {
        process_due(state, due, threshold).await?;
    }
    Ok(())
}

async fn process_due(state: &AppState, due: PendingEvent, threshold: i64) -> Result<()> {
    let Some(context) = load_context(state, &due.monitor_id).await? else {
        delete_pending(state, &due).await?;
        return Ok(());
    };
    if due.event_type == "monitor_recovery"
        && let Some(aggregate_id) = load_aggregate_id(state, &due).await?
    {
        process_aggregate_recovery(state, &due, &aggregate_id).await?;
        return Ok(());
    }
    let batch = load_batch(state, &due, context.group_id.as_deref()).await?;
    let mut candidates = Vec::new();
    for pending in batch {
        if let Some(candidate) = load_candidate(state, pending).await? {
            candidates.push(candidate);
        }
    }
    if context.group_id.is_some() && candidates.len() as i64 >= threshold {
        send_aggregate(state, candidates).await?;
    } else if let Some(candidate) = candidates
        .into_iter()
        .find(|item| item.pending.monitor_id == due.monitor_id)
    {
        send_individual(state, candidate).await?;
    }
    Ok(())
}

async fn load_aggregate_id(state: &AppState, pending: &PendingEvent) -> Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT aggregate_id FROM notification_open_events \
         WHERE monitor_id = ? AND channel_id = ?",
    )
    .bind(&pending.monitor_id)
    .bind(&pending.channel_id)
    .fetch_optional(&state.pool)
    .await?
    .flatten())
}

async fn process_aggregate_recovery(
    state: &AppState,
    due: &PendingEvent,
    aggregate_id: &str,
) -> Result<()> {
    let monitor_ids = sqlx::query_scalar::<_, String>(
        "SELECT monitor_id FROM notification_open_events \
         WHERE channel_id = ? AND aggregate_id = ? ORDER BY opened_at",
    )
    .bind(&due.channel_id)
    .bind(aggregate_id)
    .fetch_all(&state.pool)
    .await?;
    let mut recovered = Vec::with_capacity(monitor_ids.len());
    let mut has_unrecovered = false;
    for monitor_id in monitor_ids {
        let pending = PendingEvent {
            monitor_id,
            channel_id: due.channel_id.clone(),
            event_type: "monitor_recovery".into(),
        };
        let Some(candidate) = load_open_recovery_candidate(state, pending).await? else {
            continue;
        };
        if candidate.context.current_status != "up" {
            has_unrecovered = true;
            continue;
        }
        recovered.push(candidate);
    }
    if has_unrecovered {
        let max_wait_sec =
            policy::setting_i64(state, "notification_http_aggregation_window_sec", 120)
                .await
                .max(300);
        if !aggregate_recovery_wait_expired(state, &due.channel_id, aggregate_id, max_wait_sec)
            .await?
        {
            postpone_aggregate_recovery(state, &due.channel_id, aggregate_id).await?;
            return Ok(());
        }
        tracing::info!(
            channel_id = %due.channel_id,
            aggregate_id,
            recovered = recovered.len(),
            max_wait_sec,
            "聚合恢复等待超时，先发送已恢复服务的恢复通知"
        );
    }
    if recovered.is_empty() {
        delete_pending(state, due).await?;
        return Ok(());
    }
    if recovered.len() == 1 {
        let candidate = recovered.into_iter().next().expect("应存在单个已恢复候选");
        send_individual(state, candidate).await
    } else {
        send_aggregate(state, recovered).await
    }
}

async fn aggregate_recovery_wait_expired(
    state: &AppState,
    channel_id: &str,
    aggregate_id: &str,
    max_wait_sec: i64,
) -> Result<bool> {
    let earliest: Option<String> = sqlx::query_scalar(
        "SELECT MIN(created_at) FROM notification_pending_events \
         WHERE channel_id = ? AND event_type = 'monitor_recovery' \
         AND monitor_id IN (SELECT monitor_id FROM notification_open_events \
                            WHERE channel_id = ? AND aggregate_id = ?)",
    )
    .bind(channel_id)
    .bind(channel_id)
    .bind(aggregate_id)
    .fetch_optional(&state.pool)
    .await?
    .flatten();
    let Some(earliest) = earliest.and_then(|value| chrono::DateTime::parse_from_rfc3339(&value).ok())
    else {
        return Ok(false);
    };
    Ok(Utc::now().signed_duration_since(earliest.with_timezone(&Utc))
        >= ChronoDuration::seconds(max_wait_sec))
}

async fn load_open_recovery_candidate(
    state: &AppState,
    pending: PendingEvent,
) -> Result<Option<Candidate>> {
    let monitor = sqlx::query_as::<_, MonitorRow>("SELECT * FROM monitors WHERE id = ?")
        .bind(&pending.monitor_id)
        .fetch_optional(&state.pool)
        .await?;
    let context = load_context(state, &pending.monitor_id).await?;
    Ok(monitor.zip(context).map(|(monitor, context)| Candidate {
        pending,
        monitor,
        context,
    }))
}

async fn postpone_aggregate_recovery(
    state: &AppState,
    channel_id: &str,
    aggregate_id: &str,
) -> Result<()> {
    sqlx::query(
        "UPDATE notification_pending_events SET due_at = ? WHERE channel_id = ? \
         AND event_type = 'monitor_recovery' AND monitor_id IN (SELECT monitor_id \
         FROM notification_open_events WHERE channel_id = ? AND aggregate_id = ?)",
    )
    .bind((Utc::now() + ChronoDuration::seconds(30)).to_rfc3339())
    .bind(channel_id)
    .bind(channel_id)
    .bind(aggregate_id)
    .execute(&state.pool)
    .await?;
    Ok(())
}

async fn load_batch(
    state: &AppState,
    due: &PendingEvent,
    group_id: Option<&str>,
) -> Result<Vec<PendingEvent>> {
    let Some(group_id) = group_id else {
        return Ok(vec![due.clone()]);
    };
    Ok(sqlx::query_as::<_, PendingEvent>(
        "SELECT p.monitor_id, p.channel_id, p.event_type \
         FROM notification_pending_events p \
         JOIN monitors m ON m.id = p.monitor_id \
         JOIN services s ON s.id = m.service_id \
         WHERE p.channel_id = ? AND p.event_type = ? AND s.group_id = ? \
         ORDER BY p.created_at",
    )
    .bind(&due.channel_id)
    .bind(&due.event_type)
    .bind(group_id)
    .fetch_all(&state.pool)
    .await?)
}

async fn load_candidate(state: &AppState, pending: PendingEvent) -> Result<Option<Candidate>> {
    let monitor = sqlx::query_as::<_, MonitorRow>("SELECT * FROM monitors WHERE id = ?")
        .bind(&pending.monitor_id)
        .fetch_optional(&state.pool)
        .await?;
    let context = load_context(state, &pending.monitor_id).await?;
    let enabled = notification_still_enabled(state, &pending).await?;
    let Some((monitor, context)) = monitor.zip(context) else {
        delete_pending(state, &pending).await?;
        return Ok(None);
    };
    if !enabled || !status_matches(&pending.event_type, &context.current_status) {
        delete_pending(state, &pending).await?;
        return Ok(None);
    }
    Ok(Some(Candidate {
        pending,
        monitor,
        context,
    }))
}

async fn load_context(state: &AppState, monitor_id: &str) -> Result<Option<PendingContext>> {
    Ok(sqlx::query_as::<_, PendingContext>(
        "SELECT s.name AS service_name, s.local_url, s.public_url, s.group_id, g.name AS group_name, sp.name AS space_name, \
         ms.current_status, ms.last_checked_at, ms.last_latency_ms, ms.last_error \
         FROM monitors m JOIN monitor_states ms ON ms.monitor_id = m.id \
         LEFT JOIN services s ON s.id = m.service_id \
         LEFT JOIN groups g ON g.id = s.group_id \
         LEFT JOIN spaces sp ON sp.id = g.space_id WHERE m.id = ?",
    )
    .bind(monitor_id)
    .fetch_optional(&state.pool)
    .await?)
}

async fn notification_still_enabled(state: &AppState, pending: &PendingEvent) -> Result<bool> {
    let column = if pending.event_type == "monitor_recovery" {
        "r.notify_on_recovery"
    } else {
        "r.notify_on_down"
    };
    let query = format!(
        "SELECT COUNT(*) FROM notification_rules r \
         JOIN notification_channels c ON c.id = r.channel_id \
         WHERE r.channel_id = ? AND r.enabled = 1 AND c.enabled = 1 \
         AND (r.monitor_id IS NULL OR r.monitor_id = ?) AND {column} = 1"
    );
    let count: i64 = sqlx::query_scalar(&query)
        .bind(&pending.channel_id)
        .bind(&pending.monitor_id)
        .fetch_one(&state.pool)
        .await?;
    Ok(count > 0)
}

async fn send_individual(state: &AppState, candidate: Candidate) -> Result<()> {
    let pending = candidate.pending.clone();
    let Some((channel, config)) = load_channel(state, &pending.channel_id).await? else {
        delete_pending(state, &pending).await?;
        return Ok(());
    };
    if !dispatcher::channel_allows_service(&config, candidate.monitor.service_id.as_deref()) {
        delete_pending(state, &pending).await?;
        return Ok(());
    }
    let event = message::individual_event(&candidate);
    let client = notify::http_client();
    match notify::send(client, &channel.channel_type, &config, &event).await {
        Ok(result) => {
            dispatcher::record_delivery(
                state,
                &candidate.monitor,
                Some(&channel.id),
                &pending.event_type,
                Some(result),
                None,
            )
            .await;
        }
        Err(error) => {
            record_failure(
                state,
                &candidate.monitor,
                &channel.id,
                &pending.event_type,
                error,
            )
            .await;
        }
    }
    delete_pending(state, &pending).await?;
    Ok(())
}

async fn send_aggregate(state: &AppState, candidates: Vec<Candidate>) -> Result<()> {
    let first = candidates.first().expect("聚合候选不能为空");
    let event_type = first.pending.event_type.clone();
    let channel_id = first.pending.channel_id.clone();
    let Some((channel, config)) = load_channel(state, &channel_id).await? else {
        delete_candidates(state, &candidates).await?;
        return Ok(());
    };
    let mut allowed = Vec::new();
    for candidate in candidates {
        if dispatcher::channel_allows_service(&config, candidate.monitor.service_id.as_deref()) {
            allowed.push(candidate);
        } else {
            delete_pending(state, &candidate.pending).await?;
        }
    }
    let candidates = allowed;
    if candidates.is_empty() {
        return Ok(());
    }
    let event = message::aggregate_event(&candidates);
    let client = notify::http_client();
    match notify::send(client, &channel.channel_type, &config, &event).await {
        Ok(result) => {
            record_aggregate_success(state, &candidates, &channel.id, &event_type, result).await;
            tracing::info!(
                channel_id = %channel.id,
                event_type,
                count = candidates.len(),
                "同分组 HTTP 通知已聚合发送"
            );
        }
        Err(error) => {
            record_failure(
                state,
                &candidates[0].monitor,
                &channel.id,
                &event_type,
                error,
            )
            .await;
        }
    }
    delete_candidates(state, &candidates).await?;
    Ok(())
}

async fn load_channel(
    state: &AppState,
    channel_id: &str,
) -> Result<Option<(PendingChannel, serde_json::Value)>> {
    let channel = sqlx::query_as::<_, PendingChannel>(
        "SELECT id, channel_type, config_secret FROM notification_channels \
         WHERE id = ? AND enabled = 1",
    )
    .bind(channel_id)
    .fetch_optional(&state.pool)
    .await?;
    let Some(channel) = channel else {
        return Ok(None);
    };
    let config = state
        .secrets
        .decrypt(&channel.config_secret)
        .ok()
        .and_then(|value| serde_json::from_str(&value).ok());
    Ok(config.map(|config| (channel, config)))
}

async fn record_aggregate_success(
    state: &AppState,
    candidates: &[Candidate],
    channel_id: &str,
    event_type: &str,
    result: SendResult,
) {
    dispatcher::record_delivery(
        state,
        &candidates[0].monitor,
        Some(channel_id),
        event_type,
        Some(result),
        None,
    )
    .await;
    let aggregate_id = (event_type == "monitor_down").then(|| Uuid::new_v4().to_string());
    for candidate in candidates {
        policy::update_open_event_with_aggregate(
            state,
            &candidate.monitor.id,
            channel_id,
            event_type,
            aggregate_id.as_deref(),
        )
        .await;
    }
}

async fn record_failure(
    state: &AppState,
    monitor: &MonitorRow,
    channel_id: &str,
    event_type: &str,
    error: anyhow::Error,
) {
    let message = notify::redact_sensitive_text(&error.to_string());
    let result = notify::failure_result(&error);
    dispatcher::record_delivery(
        state,
        monitor,
        Some(channel_id),
        event_type,
        result,
        Some(message),
    )
    .await;
}

async fn delete_candidates(state: &AppState, candidates: &[Candidate]) -> Result<()> {
    for candidate in candidates {
        delete_pending(state, &candidate.pending).await?;
    }
    Ok(())
}

async fn delete_pending(state: &AppState, pending: &PendingEvent) -> Result<()> {
    sqlx::query(
        "DELETE FROM notification_pending_events \
         WHERE monitor_id = ? AND channel_id = ? AND event_type = ?",
    )
    .bind(&pending.monitor_id)
    .bind(&pending.channel_id)
    .bind(&pending.event_type)
    .execute(&state.pool)
    .await?;
    Ok(())
}

fn status_matches(event_type: &str, status: &str) -> bool {
    matches!(
        (event_type, status),
        ("monitor_down", "down") | ("monitor_recovery", "up")
    )
}

#[cfg(test)]
mod tests {
    use super::status_matches;

    #[test]
    fn pending_event_requires_matching_current_status() {
        assert!(status_matches("monitor_down", "down"));
        assert!(status_matches("monitor_recovery", "up"));
        assert!(!status_matches("monitor_down", "up"));
        assert!(!status_matches("monitor_recovery", "down"));
    }
}
