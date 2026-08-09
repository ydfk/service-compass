use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{error::AppResult, models::monitor::MonitorRow, monitor::CheckResult, state::AppState};

pub async fn persist(
    state: &AppState,
    monitor: &MonitorRow,
    result: &CheckResult,
) -> AppResult<()> {
    let now = Utc::now();
    let now_text = now.to_rfc3339();
    let next = (now + Duration::seconds(monitor.interval_sec.max(5))).to_rfc3339();
    let mut transaction = state.pool.begin().await?;
    let previous: Option<(String, i64, Option<String>)> = sqlx::query_as(
        "SELECT current_status, consecutive_failures, recent_checks_json FROM monitor_states WHERE monitor_id = ?",
    )
    .bind(&monitor.id)
    .fetch_optional(&mut *transaction)
    .await?;
    let previous_status = previous
        .as_ref()
        .map(|item| item.0.clone())
        .unwrap_or_else(|| "unknown".into());
    let failures = if result.status == "down" {
        previous.as_ref().map_or(1, |item| item.1 + 1)
    } else {
        0
    };
    let recent_checks_json = recent_checks_json(
        previous.as_ref().and_then(|item| item.2.as_deref()),
        result,
        &now_text,
    );

    sqlx::query(
        "INSERT INTO monitor_checks (id, monitor_id, status, latency_ms, status_code, error_message, checked_at, extra_json) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(&monitor.id)
    .bind(&result.status)
    .bind(result.latency_ms)
    .bind(result.status_code)
    .bind(&result.error_message)
    .bind(&now_text)
    .bind(&result.extra_json)
    .execute(&mut *transaction)
    .await?;

    super::health::record_check(
        &mut transaction,
        monitor,
        result,
        &previous_status,
        &now_text,
    )
    .await?;

    sqlx::query(
        "INSERT INTO monitor_states (monitor_id, current_status, previous_status, consecutive_failures, last_checked_at, \
         last_up_at, last_down_at, last_latency_ms, last_error, next_check_at, updated_at, recent_checks_json) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT(monitor_id) DO UPDATE SET current_status = excluded.current_status, \
         previous_status = monitor_states.current_status, consecutive_failures = excluded.consecutive_failures, \
         last_checked_at = excluded.last_checked_at, \
         last_up_at = COALESCE(excluded.last_up_at, monitor_states.last_up_at), \
         last_down_at = COALESCE(excluded.last_down_at, monitor_states.last_down_at), \
         last_latency_ms = excluded.last_latency_ms, last_error = excluded.last_error, \
         next_check_at = excluded.next_check_at, updated_at = excluded.updated_at, \
         recent_checks_json = excluded.recent_checks_json",
    )
    .bind(&monitor.id)
    .bind(&result.status)
    .bind(&previous_status)
    .bind(failures)
    .bind(&now_text)
    .bind((result.status == "up").then_some(&now_text))
    .bind((result.status == "down").then_some(&now_text))
    .bind(result.latency_ms)
    .bind(&result.error_message)
    .bind(next)
    .bind(&now_text)
    .bind(recent_checks_json)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    crate::notify::dispatcher::dispatch(
        state,
        monitor,
        &previous_status,
        failures,
        result,
        &now_text,
    )
    .await;
    tracing::info!(
        monitor_id = %monitor.id,
        previous_status,
        current_status = %result.status,
        "监控状态与历史已保存"
    );
    Ok(())
}

#[derive(Deserialize, Serialize)]
struct RecentCheck {
    status: String,
    checked_at: String,
    latency_ms: Option<i64>,
    status_code: Option<i64>,
    message: Option<String>,
}

fn recent_checks_json(existing: Option<&str>, result: &CheckResult, checked_at: &str) -> String {
    let mut checks = existing
        .and_then(|value| serde_json::from_str::<Vec<RecentCheck>>(value).ok())
        .unwrap_or_default();
    checks.push(RecentCheck {
        status: result.status.clone(),
        checked_at: checked_at.to_owned(),
        latency_ms: result.latency_ms,
        status_code: result.status_code,
        message: result.error_message.clone(),
    });
    if checks.len() > 30 {
        checks.drain(..checks.len() - 30);
    }
    serde_json::to_string(&checks).unwrap_or_else(|_| "[]".into())
}
