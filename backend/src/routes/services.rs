use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use chrono::Utc;
use reqwest::Url;
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    db::UNGROUPED_GROUP_ID,
    error::{AppError, AppResult},
    icon::local,
    models::{
        group::ReorderItem,
        monitor::{MonitorInput, MonitorRow},
        service::{Service, ServiceInput},
    },
    routes::monitors,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/services", get(list).post(create))
        .route("/api/services/reorder", post(reorder))
        .route(
            "/api/services/{id}",
            get(get_one).put(update).delete(remove),
        )
        .route("/api/services/{id}/test-open", post(test_open))
}

#[derive(Deserialize)]
struct OpenQuery {
    mode: Option<String>,
}

async fn list(State(state): State<AppState>) -> AppResult<Json<Vec<Service>>> {
    let services =
        sqlx::query_as::<_, Service>("SELECT * FROM services ORDER BY group_id, sort_order, name")
            .fetch_all(&state.pool)
            .await?;
    Ok(Json(services))
}

async fn get_one(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<Service>> {
    Ok(Json(find(&state, &id).await?))
}

async fn create(
    State(state): State<AppState>,
    Json(mut input): Json<ServiceInput>,
) -> AppResult<Json<Service>> {
    localize_service_icon(&state, &mut input).await;
    validate(&input)?;
    validate_unique_urls(&state, &input, None).await?;
    let id = Uuid::new_v4().to_string();
    persist(&state, &id, &input, true).await?;
    sync_service_monitors(&state, &id, &input).await?;
    tracing::info!(service_id = %id, name = input.name.trim(), "服务创建完成");
    Ok(Json(find(&state, &id).await?))
}

async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(mut input): Json<ServiceInput>,
) -> AppResult<Json<Service>> {
    localize_service_icon(&state, &mut input).await;
    validate(&input)?;
    validate_unique_urls(&state, &input, Some(&id)).await?;
    if !persist(&state, &id, &input, false).await? {
        return Err(AppError::NotFound);
    }
    sync_service_monitors(&state, &id, &input).await?;
    tracing::info!(service_id = %id, name = input.name.trim(), "服务更新完成");
    Ok(Json(find(&state, &id).await?))
}

async fn localize_service_icon(state: &AppState, input: &mut ServiceInput) {
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
    else {
        return;
    };
    match local::localize_icon_value(
        &state.config,
        &client,
        &input.icon_type,
        input.icon_value.as_deref(),
    )
    .await
    {
        Ok(Some((icon_type, icon_value))) => {
            input.icon_type = icon_type;
            input.icon_value = Some(icon_value);
        }
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(
                ?error,
                name = input.name.trim(),
                "服务图标本地化失败，保留原图标"
            );
        }
    }
}

async fn remove(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    let result = sqlx::query("DELETE FROM services WHERE id = ?")
        .bind(&id)
        .execute(&state.pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    tracing::info!(service_id = %id, "服务删除完成");
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn reorder(
    State(state): State<AppState>,
    Json(items): Json<Vec<ReorderItem>>,
) -> AppResult<Json<serde_json::Value>> {
    let count = items.len();
    let mut transaction = state.pool.begin().await?;
    for item in items {
        sqlx::query("UPDATE services SET sort_order = ?, updated_at = ? WHERE id = ?")
            .bind(item.sort_order)
            .bind(Utc::now().to_rfc3339())
            .bind(item.id)
            .execute(&mut *transaction)
            .await?;
    }
    transaction.commit().await?;
    tracing::info!(count, "服务排序更新完成");
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn test_open(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<OpenQuery>,
) -> AppResult<Json<serde_json::Value>> {
    let service = find(&state, &id).await?;
    let (url, source_mode) = service_open_url(&service, query.mode.as_deref());
    let url = match url {
        Some(url) => open_url_with_basic_auth(&state, &service.id, &url, source_mode).await?,
        None => None,
    };
    Ok(Json(serde_json::json!({ "url": url })))
}

async fn find(state: &AppState, id: &str) -> AppResult<Service> {
    sqlx::query_as::<_, Service>("SELECT * FROM services WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or(AppError::NotFound)
}

async fn persist(
    state: &AppState,
    id: &str,
    input: &ServiceInput,
    insert: bool,
) -> AppResult<bool> {
    let now = Utc::now().to_rfc3339();
    let result = if insert {
        sqlx::query(
            "INSERT INTO services (id, group_id, name, description, icon_type, icon_value, local_url, \
             public_url, docker_endpoint_id, docker_container_id, docker_name, \
             docker_image, docker_compose_project, docker_compose_service, enabled, sort_order, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(group_id(input))
        .bind(input.name.trim())
        .bind(&input.description)
        .bind(&input.icon_type)
        .bind(&input.icon_value)
        .bind(clean_url(input.local_url.as_deref()))
        .bind(clean_url(input.public_url.as_deref()))
        .bind(&input.docker_endpoint_id)
        .bind(&input.docker_container_id)
        .bind(&input.docker_name)
        .bind(&input.docker_image)
        .bind(&input.docker_compose_project)
        .bind(&input.docker_compose_service)
        .bind(input.enabled)
        .bind(input.sort_order)
        .bind(&now)
        .bind(&now)
        .execute(&state.pool)
        .await?
    } else {
        sqlx::query(
            "UPDATE services SET group_id = ?, name = ?, description = ?, icon_type = ?, icon_value = ?, \
             local_url = ?, public_url = ?, docker_endpoint_id = ?, \
             docker_container_id = ?, docker_name = ?, docker_image = ?, docker_compose_project = ?, \
             docker_compose_service = ?, enabled = ?, sort_order = ?, updated_at = ? WHERE id = ?",
        )
        .bind(group_id(input))
        .bind(input.name.trim())
        .bind(&input.description)
        .bind(&input.icon_type)
        .bind(&input.icon_value)
        .bind(clean_url(input.local_url.as_deref()))
        .bind(clean_url(input.public_url.as_deref()))
        .bind(&input.docker_endpoint_id)
        .bind(&input.docker_container_id)
        .bind(&input.docker_name)
        .bind(&input.docker_image)
        .bind(&input.docker_compose_project)
        .bind(&input.docker_compose_service)
        .bind(input.enabled)
        .bind(input.sort_order)
        .bind(&now)
        .bind(id)
        .execute(&state.pool)
        .await?
    };
    Ok(result.rows_affected() > 0)
}

fn group_id(input: &ServiceInput) -> &str {
    input
        .group_id
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(UNGROUPED_GROUP_ID)
}

fn clean_url(value: Option<&str>) -> Option<String> {
    let value = value?.trim();
    if value.is_empty() || matches!(value, "http://" | "https://") {
        None
    } else {
        Some(value.to_owned())
    }
}

fn normalized_url(value: Option<&str>) -> Option<String> {
    let value = clean_url(value)?;
    Some(
        Url::parse(&value)
            .map(|url| url.to_string())
            .unwrap_or(value),
    )
}

async fn validate_unique_urls(
    state: &AppState,
    input: &ServiceInput,
    current_service_id: Option<&str>,
) -> AppResult<()> {
    let input_urls = [
        ("外网地址", normalized_url(input.public_url.as_deref())),
        ("内网地址", normalized_url(input.local_url.as_deref())),
    ];
    if input_urls[0].1.is_some() && input_urls[0].1 == input_urls[1].1 {
        return Err(AppError::Validation(
            "外网地址与当前服务的内网地址重复".into(),
        ));
    }

    let services = sqlx::query_as::<_, (String, Option<String>, Option<String>)>(
        "SELECT name, local_url, public_url FROM services WHERE group_id = ? AND id != ?",
    )
    .bind(group_id(input))
    .bind(current_service_id.unwrap_or_default())
    .fetch_all(&state.pool)
    .await?;

    for (input_label, input_url) in input_urls {
        let Some(input_url) = input_url else {
            continue;
        };
        for (service_name, local_url, public_url) in &services {
            let existing_urls = [
                ("内网地址", normalized_url(local_url.as_deref())),
                ("外网地址", normalized_url(public_url.as_deref())),
            ];
            for (existing_label, existing_url) in existing_urls {
                if existing_url.as_deref() == Some(input_url.as_str()) {
                    return Err(AppError::Validation(format!(
                        "{input_label}与同一空间和分组内的服务「{service_name}」的{existing_label}重复"
                    )));
                }
            }
        }
    }
    Ok(())
}

fn service_open_url(service: &Service, mode: Option<&str>) -> (Option<String>, &'static str) {
    match mode {
        Some("local") => (
            service
                .local_url
                .clone()
                .or_else(|| service.public_url.clone()),
            if service.local_url.is_some() {
                "local"
            } else {
                "public"
            },
        ),
        _ => (
            service
                .public_url
                .clone()
                .or_else(|| service.local_url.clone()),
            if service.public_url.is_some() {
                "public"
            } else {
                "local"
            },
        ),
    }
}

async fn open_url_with_basic_auth(
    state: &AppState,
    service_id: &str,
    url: &str,
    source_mode: &str,
) -> AppResult<Option<String>> {
    let Ok(parsed_url) = Url::parse(url) else {
        return Ok(Some(url.to_owned()));
    };
    let monitors = sqlx::query_as::<_, MonitorRow>(
        "SELECT * FROM monitors WHERE service_id = ? AND monitor_type IN ('http', 'http_keyword') \
         AND auth_type = 'basic' ORDER BY created_at",
    )
    .bind(service_id)
    .fetch_all(&state.pool)
    .await?;
    let Some(monitor) = monitors
        .iter()
        .find(|monitor| monitor_matches_open_url(monitor, &parsed_url, source_mode))
    else {
        return Ok(Some(url.to_owned()));
    };
    let Some(username) = monitor
        .auth_username
        .as_deref()
        .filter(|value| !value.is_empty())
    else {
        return Ok(Some(url.to_owned()));
    };
    let Some(secret) = monitor.auth_password_secret.as_deref() else {
        return Ok(Some(url.to_owned()));
    };
    let password = state.secrets.decrypt(secret).map_err(AppError::Internal)?;
    Ok(Some(
        url_with_basic_auth(parsed_url, username, &password).unwrap_or_else(|| url.to_owned()),
    ))
}

fn monitor_matches_open_url(monitor: &MonitorRow, url: &Url, source_mode: &str) -> bool {
    if monitor.target_url_mode == source_mode {
        return true;
    }
    // 保留外网监控凭据兼容内网点击，但禁止把内网监控凭据拼接到外网地址。
    if monitor.target_url_mode == "public" && source_mode == "local" {
        return true;
    }
    monitor
        .target_url
        .as_deref()
        .filter(|_| monitor.target_url_mode == "custom")
        .and_then(|target| Url::parse(target).ok())
        .is_some_and(|target| same_url_origin(&target, url))
}

fn same_url_origin(left: &Url, right: &Url) -> bool {
    left.scheme() == right.scheme()
        && left.host_str() == right.host_str()
        && left.port_or_known_default() == right.port_or_known_default()
}

fn url_with_basic_auth(mut url: Url, username: &str, password: &str) -> Option<String> {
    if !url.username().is_empty() {
        return Some(url.to_string());
    }
    url.set_username(username).ok()?;
    url.set_password(Some(password)).ok()?;
    Some(url.to_string())
}

async fn sync_service_monitors(
    state: &AppState,
    service_id: &str,
    input: &ServiceInput,
) -> AppResult<()> {
    let mut legacy_monitor = input.create_monitor.then(|| {
        MonitorInput::service_http(
            service_id.to_string(),
            format!(
                "{} {}",
                input.name.trim(),
                primary_monitor_label(&input.monitor_type)
            ),
            input.monitor_type.clone(),
            input.monitor_target_url_mode.clone(),
        )
    });
    let notification = service_notification(input);
    let mut monitor_with_notify = input.monitor.clone();
    if let (Some(monitor), Some(notification)) = (&mut monitor_with_notify, notification.as_ref()) {
        apply_notification(monitor, notification);
    }
    if let (Some(monitor), Some(notification)) = (&mut legacy_monitor, notification.as_ref()) {
        apply_notification(monitor, notification);
    }
    let http_monitor = monitor_with_notify.as_ref().or(legacy_monitor.as_ref());
    monitors::sync_http_for_service(state, service_id, input.name.trim(), http_monitor).await?;
    let cert_monitor = http_monitor.and_then(|monitor| cert_monitor_input(input, monitor));
    monitors::sync_cert_for_service(
        state,
        service_id,
        input.name.trim(),
        cert_monitor.as_ref(),
        input.cert_expiry_notify,
    )
    .await?;
    let docker_enabled = input.docker_endpoint_id.is_some()
        && (input.docker_container_id.is_some()
            || input.docker_name.is_some()
            || (input.docker_compose_project.is_some() && input.docker_compose_service.is_some()));
    monitors::sync_docker_for_service(state, service_id, input.name.trim(), docker_enabled).await?;
    if let Some(notification) = notification {
        if docker_enabled {
            monitors::sync_notification_for_service_monitor(
                state,
                service_id,
                "docker",
                notification.enabled,
                &notification.channel_ids,
            )
            .await?;
        }
        if input.cert_expiry_notify {
            monitors::sync_notification_for_service_monitor(
                state,
                service_id,
                "cert",
                notification.enabled,
                &notification.channel_ids,
            )
            .await?;
        }
    }
    Ok(())
}

struct ServiceNotification {
    enabled: bool,
    channel_ids: Vec<String>,
}

fn service_notification(input: &ServiceInput) -> Option<ServiceNotification> {
    if input.status_notify_enabled.is_none() && input.status_notification_channel_ids.is_none() {
        return input.monitor.as_ref().map(|monitor| ServiceNotification {
            enabled: monitor.notify_enabled,
            channel_ids: monitor.notification_channel_ids.clone(),
        });
    }
    Some(ServiceNotification {
        enabled: input.status_notify_enabled.unwrap_or(false),
        channel_ids: input
            .status_notification_channel_ids
            .clone()
            .unwrap_or_default(),
    })
}

fn apply_notification(monitor: &mut MonitorInput, notification: &ServiceNotification) {
    monitor.notify_enabled = notification.enabled;
    monitor.notification_channel_ids = notification.channel_ids.clone();
    monitor.notify_on_down = true;
    monitor.notify_on_recovery = true;
    monitor.notify_on_warning = true;
}

fn cert_monitor_input(input: &ServiceInput, monitor: &MonitorInput) -> Option<MonitorInput> {
    let url = cert_source_url(input, monitor)?;
    let parsed = Url::parse(&url).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    let domain = parsed.host_str()?.to_owned();
    let mut cert = monitor.clone();
    cert.monitor_type = "cert".into();
    cert.domain = Some(domain);
    cert.cert_port = i64::from(parsed.port_or_known_default().unwrap_or(443));
    cert.notify_on_down = true;
    cert.notify_on_warning = true;
    cert.notify_on_recovery = true;
    Some(cert)
}

fn cert_source_url(input: &ServiceInput, monitor: &MonitorInput) -> Option<String> {
    match monitor.target_url_mode.as_str() {
        "custom" => clean_url(monitor.target_url.as_deref()),
        "local" => clean_url(input.local_url.as_deref()),
        "public" => clean_url(input.public_url.as_deref()),
        _ => None,
    }
}

fn validate(input: &ServiceInput) -> AppResult<()> {
    if input.name.trim().is_empty() {
        return Err(AppError::Validation("服务名称不能为空".into()));
    }
    validate_service_notification(input)?;
    if input.create_monitor {
        let mut monitor = input.monitor.clone().unwrap_or_else(|| {
            MonitorInput::service_http(
                "pending".into(),
                format!(
                    "{} {}",
                    input.name.trim(),
                    primary_monitor_label(&input.monitor_type)
                ),
                input.monitor_type.clone(),
                input.monitor_target_url_mode.clone(),
            )
        });
        if monitor.name.trim().is_empty() {
            monitor.name = format!(
                "{} {}",
                input.name.trim(),
                primary_monitor_label(&monitor.monitor_type)
            );
        }
        if monitor.service_id.is_none() {
            monitor.service_id = Some("pending".into());
        }
        validate_monitor_source(input, &monitor)?;
        monitors::validate_input(&monitor)?;
    }
    Ok(())
}

fn primary_monitor_label(monitor_type: &str) -> &str {
    match monitor_type {
        "postgres" => "PostgreSQL",
        "http_keyword" => "HTTP 关键字",
        _ => "HTTP",
    }
}

fn validate_service_notification(input: &ServiceInput) -> AppResult<()> {
    let notification = service_notification(input);
    if notification
        .as_ref()
        .is_some_and(|item| item.enabled && item.channel_ids.is_empty())
    {
        return Err(AppError::Validation("开启通知时必须选择通知通道".into()));
    }
    Ok(())
}

fn validate_monitor_source(input: &ServiceInput, monitor: &MonitorInput) -> AppResult<()> {
    if !matches!(monitor.monitor_type.as_str(), "http" | "http_keyword") {
        return Ok(());
    }
    match monitor.target_url_mode.as_str() {
        "custom" => {
            let url = clean_url(monitor.target_url.as_deref())
                .ok_or_else(|| AppError::Validation("目标 URL 不能为空".into()))?;
            validate_http_url(&url, "目标 URL")?;
        }
        "local" => {
            let url = clean_url(input.local_url.as_deref()).ok_or_else(|| {
                AppError::Validation("监控地址来源选择服务内网地址时，请先填写内网地址".into())
            })?;
            validate_http_url(&url, "内网地址")?;
        }
        "public" => {
            let url = clean_url(input.public_url.as_deref()).ok_or_else(|| {
                AppError::Validation("监控地址来源选择服务外网地址时，请先填写外网地址".into())
            })?;
            validate_http_url(&url, "外网地址")?;
        }
        _ => {
            return Err(AppError::Validation(
                "监控地址来源仅支持 custom、local 或 public".into(),
            ));
        }
    }
    Ok(())
}

fn validate_http_url(url: &str, label: &str) -> AppResult<()> {
    let parsed =
        Url::parse(url).map_err(|_| AppError::Validation(format!("{label}格式无效")))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(AppError::Validation(format!(
            "{label}必须以 http:// 或 https:// 开头"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{cert_source_url, monitor_matches_open_url};
    use crate::models::{monitor::MonitorInput, monitor::MonitorRow, service::ServiceInput};
    use reqwest::Url;

    fn sample_monitor(mode: &str) -> MonitorRow {
        MonitorRow {
            id: "m1".into(),
            service_id: Some("s1".into()),
            name: "test".into(),
            monitor_type: "http".into(),
            target_url: None,
            target_url_mode: mode.into(),
            method: "GET".into(),
            expected_status_min: 200,
            expected_status_max: 399,
            keyword: None,
            interval_sec: 60,
            timeout_sec: 10,
            retries: 0,
            retry_interval_sec: 5,
            follow_redirects: true,
            tls_verify: true,
            request_body_type: "json".into(),
            request_body_secret: None,
            request_headers_secret: None,
            auth_type: "basic".into(),
            auth_username: Some("alice".into()),
            auth_password_secret: Some("enc".into()),
            domain: None,
            record_type: "A".into(),
            expected_value: None,
            cert_port: 443,
            cert_warning_days: 30,
            cert_critical_days: 7,
            enabled: true,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn cert_source_url_ignores_empty_strings_and_matches_exact_mode() {
        let input = ServiceInput {
            group_id: None,
            name: "svc".into(),
            description: None,
            icon_type: "auto".into(),
            icon_value: None,
            local_url: Some(String::new()),
            public_url: Some("https://example.com".into()),
            docker_endpoint_id: None,
            docker_container_id: None,
            docker_name: None,
            docker_image: None,
            docker_compose_project: None,
            docker_compose_service: None,
            enabled: true,
            sort_order: 0,
            create_monitor: true,
            cert_expiry_notify: true,
            monitor_type: "http".into(),
            monitor_target_url_mode: "local".into(),
            monitor: None,
            status_notify_enabled: None,
            status_notification_channel_ids: None,
        };
        let local_monitor =
            MonitorInput::service_http("s1".into(), "m".into(), "http".into(), "local".into());
        assert_eq!(cert_source_url(&input, &local_monitor), None);

        let public_monitor =
            MonitorInput::service_http("s1".into(), "m".into(), "http".into(), "public".into());
        assert_eq!(
            cert_source_url(&input, &public_monitor).as_deref(),
            Some("https://example.com")
        );
    }

    #[test]
    fn local_monitor_basic_auth_does_not_apply_to_public_url() {
        let public_url = Url::parse("https://example.com/admin").unwrap();
        let local_url = Url::parse("http://10.0.0.2:8080/").unwrap();
        let local_monitor = sample_monitor("local");
        let public_monitor = sample_monitor("public");

        assert!(!monitor_matches_open_url(&local_monitor, &public_url, "public"));
        assert!(monitor_matches_open_url(&local_monitor, &local_url, "local"));
        assert!(monitor_matches_open_url(&public_monitor, &public_url, "public"));
        assert!(monitor_matches_open_url(&public_monitor, &local_url, "local"));
    }
}
