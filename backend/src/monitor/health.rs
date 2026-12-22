use sqlx::{Sqlite, Transaction};

use crate::{error::AppResult, models::monitor::MonitorRow, monitor::CheckResult};

pub async fn record_check(
    transaction: &mut Transaction<'_, Sqlite>,
    monitor: &MonitorRow,
    result: &CheckResult,
    previous_status: &str,
    checked_at: &str,
) -> AppResult<()> {
    let stat_date = crate::time::rfc3339_date_in_configured_timezone(checked_at)
        .unwrap_or_else(|| checked_at.get(..10).unwrap_or(checked_at).to_owned());
    let is_up = i64::from(result.status == "up");
    let is_down = i64::from(result.status == "down");
    let is_warning = i64::from(result.status == "warning");
    let is_unknown = i64::from(is_up + is_down + is_warning == 0);
    let is_incident = i64::from(result.status == "down" && previous_status != "down");
    let estimated_downtime_seconds = is_down * monitor.interval_sec.max(5);
    let latency_sum_ms = result.latency_ms.unwrap_or_default();
    let latency_count = i64::from(result.latency_ms.is_some());

    sqlx::query(
        "INSERT INTO monitor_daily_health_stats (monitor_id, stat_date, check_count, up_count, down_count, \
         warning_count, unknown_count, incident_count, estimated_downtime_seconds, latency_sum_ms, latency_count, updated_at) \
         VALUES (?, ?, 1, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT(monitor_id, stat_date) DO UPDATE SET \
         check_count = monitor_daily_health_stats.check_count + 1, \
         up_count = monitor_daily_health_stats.up_count + excluded.up_count, \
         down_count = monitor_daily_health_stats.down_count + excluded.down_count, \
         warning_count = monitor_daily_health_stats.warning_count + excluded.warning_count, \
         unknown_count = monitor_daily_health_stats.unknown_count + excluded.unknown_count, \
         incident_count = monitor_daily_health_stats.incident_count + excluded.incident_count, \
         estimated_downtime_seconds = monitor_daily_health_stats.estimated_downtime_seconds + excluded.estimated_downtime_seconds, \
         latency_sum_ms = monitor_daily_health_stats.latency_sum_ms + excluded.latency_sum_ms, \
         latency_count = monitor_daily_health_stats.latency_count + excluded.latency_count, \
         updated_at = excluded.updated_at",
    )
    .bind(&monitor.id)
    .bind(stat_date)
    .bind(is_up)
    .bind(is_down)
    .bind(is_warning)
    .bind(is_unknown)
    .bind(is_incident)
    .bind(estimated_downtime_seconds)
    .bind(latency_sum_ms)
    .bind(latency_count)
    .bind(checked_at)
    .execute(&mut **transaction)
    .await?;
    Ok(())
}
