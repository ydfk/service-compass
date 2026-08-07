use axum::{Json, Router, extract::State, routing::get};
use chrono::Utc;
use serde::Deserialize;

use crate::{
    access,
    error::{AppError, AppResult},
    logs,
    state::AppState,
};

#[derive(Deserialize)]
struct SettingsInput {
    retention_days: i64,
    #[serde(default = "default_retention_days")]
    log_retention_days: i64,
    #[serde(default = "default_monitor_checks_max_per_monitor")]
    monitor_checks_max_per_monitor: i64,
    cert_expiry_warning_days: i64,
    notification_cooldown_sec: i64,
    #[serde(default = "default_notification_failure_threshold")]
    notification_failure_threshold: i64,
    #[serde(default = "default_notification_group_burst_limit")]
    notification_group_burst_limit: i64,
    #[serde(default = "default_notification_group_burst_window")]
    notification_group_burst_window_sec: i64,
    #[serde(default = "default_notification_http_aggregation_window")]
    notification_http_aggregation_window_sec: i64,
    #[serde(default = "default_notification_http_aggregation_threshold")]
    notification_http_aggregation_threshold: i64,
    #[serde(default = "default_dashboard_refresh_interval")]
    dashboard_refresh_interval_sec: i64,
    #[serde(default = "default_anonymous_access_cidrs")]
    anonymous_access_cidrs: String,
}

const fn default_retention_days() -> i64 {
    30
}

const fn default_monitor_checks_max_per_monitor() -> i64 {
    2000
}

const fn default_dashboard_refresh_interval() -> i64 {
    30
}

const fn default_notification_failure_threshold() -> i64 {
    2
}

const fn default_notification_group_burst_limit() -> i64 {
    3
}

const fn default_notification_group_burst_window() -> i64 {
    120
}

const fn default_notification_http_aggregation_window() -> i64 {
    120
}

const fn default_notification_http_aggregation_threshold() -> i64 {
    2
}

fn default_anonymous_access_cidrs() -> String {
    access::DEFAULT_ANONYMOUS_CIDRS.to_owned()
}

pub fn router() -> Router<AppState> {
    Router::new().route("/api/settings", get(get_settings).put(update_settings))
}

async fn get_settings(State(state): State<AppState>) -> AppResult<Json<serde_json::Value>> {
    let retention_days = setting_i64(&state, "retention_days", 30).await?;
    let log_retention_days = setting_i64(&state, "log_retention_days", 30).await?;
    let monitor_checks_max_per_monitor =
        setting_i64(&state, "monitor_checks_max_per_monitor", 2000).await?;
    let cert_expiry_warning_days = setting_i64(&state, "cert_expiry_warning_days", 30).await?;
    let notification_cooldown_sec = setting_i64(&state, "notification_cooldown_sec", 300).await?;
    let notification_failure_threshold =
        setting_i64(&state, "notification_failure_threshold", 2).await?;
    let notification_group_burst_limit =
        setting_i64(&state, "notification_group_burst_limit", 3).await?;
    let notification_group_burst_window_sec =
        setting_i64(&state, "notification_group_burst_window_sec", 120).await?;
    let notification_http_aggregation_window_sec =
        setting_i64(&state, "notification_http_aggregation_window_sec", 120).await?;
    let notification_http_aggregation_threshold =
        setting_i64(&state, "notification_http_aggregation_threshold", 2).await?;
    let dashboard_refresh_interval_sec =
        setting_i64(&state, "dashboard_refresh_interval_sec", 30).await?;
    let anonymous_access_cidrs = setting_string(
        &state,
        "anonymous_access_cidrs",
        access::DEFAULT_ANONYMOUS_CIDRS,
    )
    .await?;
    Ok(Json(serde_json::json!({
        "retention_days": retention_days,
        "log_retention_days": log_retention_days,
        "monitor_checks_max_per_monitor": monitor_checks_max_per_monitor,
        "cert_expiry_warning_days": cert_expiry_warning_days,
        "notification_cooldown_sec": notification_cooldown_sec,
        "notification_failure_threshold": notification_failure_threshold,
        "notification_group_burst_limit": notification_group_burst_limit,
        "notification_group_burst_window_sec": notification_group_burst_window_sec,
        "notification_http_aggregation_window_sec": notification_http_aggregation_window_sec,
        "notification_http_aggregation_threshold": notification_http_aggregation_threshold,
        "dashboard_refresh_interval_sec": dashboard_refresh_interval_sec,
        "anonymous_access_cidrs": anonymous_access_cidrs,
        "timezone": crate::time::configured_timezone()
    })))
}

async fn update_settings(
    State(state): State<AppState>,
    Json(input): Json<SettingsInput>,
) -> AppResult<Json<serde_json::Value>> {
    if !(1..=365).contains(&input.retention_days) {
        return Err(AppError::Validation(
            "历史保留天数必须在 1 到 365 之间".into(),
        ));
    }
    if !(1..=365).contains(&input.log_retention_days) {
        return Err(AppError::Validation(
            "系统日志保留天数必须在 1 到 365 之间".into(),
        ));
    }
    if !(100..=200_000).contains(&input.monitor_checks_max_per_monitor) {
        return Err(AppError::Validation(
            "每个监控保留记录数必须在 100 到 200000 之间".into(),
        ));
    }
    if !(1..=365).contains(&input.cert_expiry_warning_days) {
        return Err(AppError::Validation(
            "证书到期提醒天数必须在 1 到 365 之间".into(),
        ));
    }
    if !(0..=86_400).contains(&input.notification_cooldown_sec) {
        return Err(AppError::Validation(
            "通知冷却时间必须在 0 到 86400 秒之间".into(),
        ));
    }
    if !(1..=10).contains(&input.notification_failure_threshold) {
        return Err(AppError::Validation(
            "连续失败通知阈值必须在 1 到 10 次之间".into(),
        ));
    }
    if !(0..=100).contains(&input.notification_group_burst_limit) {
        return Err(AppError::Validation(
            "同分组告警数量上限必须在 0 到 100 条之间".into(),
        ));
    }
    if !(10..=3600).contains(&input.notification_group_burst_window_sec) {
        return Err(AppError::Validation(
            "同分组告警统计窗口必须在 10 到 3600 秒之间".into(),
        ));
    }
    if !(0..=3600).contains(&input.notification_http_aggregation_window_sec) {
        return Err(AppError::Validation(
            "HTTP 通知聚合窗口必须在 0 到 3600 秒之间".into(),
        ));
    }
    if !(2..=100).contains(&input.notification_http_aggregation_threshold) {
        return Err(AppError::Validation(
            "HTTP 通知聚合阈值必须在 2 到 100 个之间".into(),
        ));
    }
    if !(5..=3600).contains(&input.dashboard_refresh_interval_sec) {
        return Err(AppError::Validation(
            "首页刷新间隔必须在 5 到 3600 秒之间".into(),
        ));
    }
    access::validate_cidrs(&input.anonymous_access_cidrs)?;
    save_setting(&state, "retention_days", input.retention_days).await?;
    save_setting(&state, "log_retention_days", input.log_retention_days).await?;
    save_setting(
        &state,
        "monitor_checks_max_per_monitor",
        input.monitor_checks_max_per_monitor,
    )
    .await?;
    save_setting(
        &state,
        "cert_expiry_warning_days",
        input.cert_expiry_warning_days,
    )
    .await?;
    save_setting(
        &state,
        "notification_cooldown_sec",
        input.notification_cooldown_sec,
    )
    .await?;
    save_setting(
        &state,
        "notification_failure_threshold",
        input.notification_failure_threshold,
    )
    .await?;
    save_setting(
        &state,
        "notification_group_burst_limit",
        input.notification_group_burst_limit,
    )
    .await?;
    save_setting(
        &state,
        "notification_group_burst_window_sec",
        input.notification_group_burst_window_sec,
    )
    .await?;
    save_setting(
        &state,
        "notification_http_aggregation_window_sec",
        input.notification_http_aggregation_window_sec,
    )
    .await?;
    save_setting(
        &state,
        "notification_http_aggregation_threshold",
        input.notification_http_aggregation_threshold,
    )
    .await?;
    save_setting(
        &state,
        "dashboard_refresh_interval_sec",
        input.dashboard_refresh_interval_sec,
    )
    .await?;
    save_setting_string(
        &state,
        "anonymous_access_cidrs",
        &input.anonymous_access_cidrs,
    )
    .await?;
    sync_existing_values(&state, &input).await?;
    logs::set_retention_days(input.log_retention_days)
        .map_err(|error| AppError::Internal(error.into()))?;
    Ok(Json(serde_json::json!({
        "retention_days": input.retention_days,
        "log_retention_days": input.log_retention_days,
        "monitor_checks_max_per_monitor": input.monitor_checks_max_per_monitor,
        "cert_expiry_warning_days": input.cert_expiry_warning_days,
        "notification_cooldown_sec": input.notification_cooldown_sec,
        "notification_failure_threshold": input.notification_failure_threshold,
        "notification_group_burst_limit": input.notification_group_burst_limit,
        "notification_group_burst_window_sec": input.notification_group_burst_window_sec,
        "notification_http_aggregation_window_sec": input.notification_http_aggregation_window_sec,
        "notification_http_aggregation_threshold": input.notification_http_aggregation_threshold,
        "dashboard_refresh_interval_sec": input.dashboard_refresh_interval_sec,
        "anonymous_access_cidrs": input.anonymous_access_cidrs,
        "timezone": crate::time::configured_timezone()
    })))
}

async fn sync_existing_values(state: &AppState, input: &SettingsInput) -> AppResult<()> {
    sqlx::query("UPDATE monitors SET cert_warning_days = ? WHERE monitor_type = 'cert'")
        .bind(input.cert_expiry_warning_days)
        .execute(&state.pool)
        .await?;
    sqlx::query("UPDATE notification_rules SET cooldown_sec = ?")
        .bind(input.notification_cooldown_sec)
        .execute(&state.pool)
        .await?;
    if input.notification_http_aggregation_window_sec == 0 {
        sqlx::query("DELETE FROM notification_pending_events")
            .execute(&state.pool)
            .await?;
    }
    crate::monitor::history::cleanup(state, true).await?;
    Ok(())
}

async fn setting_i64(state: &AppState, key: &str, fallback: i64) -> AppResult<i64> {
    let value: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(&state.pool)
        .await?;
    Ok(value
        .and_then(|value| value.parse().ok())
        .unwrap_or(fallback))
}

async fn setting_string(state: &AppState, key: &str, fallback: &str) -> AppResult<String> {
    let value: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(&state.pool)
        .await?;
    Ok(value.unwrap_or_else(|| fallback.to_owned()))
}

async fn save_setting(state: &AppState, key: &str, value: i64) -> AppResult<()> {
    save_setting_string(state, key, &value.to_string()).await
}

async fn save_setting_string(state: &AppState, key: &str, value: &str) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO settings (key, value, updated_at) VALUES (?, ?, ?) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(key)
    .bind(value.trim())
    .bind(Utc::now().to_rfc3339())
    .execute(&state.pool)
    .await?;
    Ok(())
}
