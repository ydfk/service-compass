use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use chrono::{Duration, Utc};
use serde::Deserialize;
use sqlx::FromRow;

use crate::{
    error::{AppError, AppResult},
    state::AppState,
};

mod models;

use models::*;

#[derive(Deserialize)]
struct HealthStatisticsQuery {
    #[serde(default = "default_range")]
    range: String,
    space_id: Option<String>,
    group_id: Option<String>,
}

#[derive(FromRow)]
struct ServiceRow {
    service_id: String,
    service_name: String,
    icon_type: String,
    icon_value: Option<String>,
    group_id: String,
    group_name: String,
    space_id: String,
    space_name: String,
}

#[derive(FromRow)]
struct MonitorStateRow {
    service_id: String,
    current_status: String,
}

#[derive(FromRow)]
struct DailyRow {
    service_id: String,
    stat_date: String,
    check_count: i64,
    up_count: i64,
    down_count: i64,
    warning_count: i64,
    unknown_count: i64,
    incident_count: i64,
    estimated_downtime_seconds: i64,
    latency_sum_ms: i64,
    latency_count: i64,
}

pub fn router() -> Router<AppState> {
    Router::new().route("/api/health-statistics", get(health_statistics))
}

async fn health_statistics(
    State(state): State<AppState>,
    Query(query): Query<HealthStatisticsQuery>,
) -> AppResult<Json<HealthStatisticsPayload>> {
    let range_days = parse_range_days(&query.range)?;
    let today = crate::time::configured_date();
    let from_date = today - Duration::days(range_days - 1);
    let space_id = normalized_filter(query.space_id);
    let group_id = normalized_filter(query.group_id);

    let service_rows = load_services(&state, space_id.as_deref(), group_id.as_deref()).await?;
    let monitor_rows =
        load_monitor_states(&state, space_id.as_deref(), group_id.as_deref()).await?;
    let daily_rows = load_daily_rows(
        &state,
        &from_date.to_string(),
        space_id.as_deref(),
        group_id.as_deref(),
    )
    .await?;
    let dates = (0..range_days)
        .map(|offset| (from_date + Duration::days(offset)).to_string())
        .collect::<Vec<_>>();

    let mut aggregates = service_rows
        .iter()
        .map(|service| (service.service_id.clone(), ServiceAggregate::default()))
        .collect::<HashMap<_, _>>();
    for row in monitor_rows {
        if let Some(aggregate) = aggregates.get_mut(&row.service_id) {
            aggregate.current_status = if aggregate.monitor_count == 0 {
                normalized_status(&row.current_status).into()
            } else {
                worse_status(&aggregate.current_status, &row.current_status)
            };
            aggregate.monitor_count += 1;
        }
    }
    for row in daily_rows {
        if let Some(aggregate) = aggregates.get_mut(&row.service_id) {
            let stat_date = row.stat_date.clone();
            let counts = Counts::from(row);
            aggregate.counts.add(&counts);
            aggregate.daily.entry(stat_date).or_default().add(&counts);
        }
    }

    let spaces = build_spaces(service_rows, aggregates, &dates);
    let summary = summarize_spaces(&spaces);
    Ok(Json(HealthStatisticsPayload {
        range: query.range,
        range_days,
        from_date: from_date.to_string(),
        to_date: today.to_string(),
        generated_at: Utc::now().to_rfc3339(),
        summary,
        spaces,
    }))
}

async fn load_services(
    state: &AppState,
    space_id: Option<&str>,
    group_id: Option<&str>,
) -> AppResult<Vec<ServiceRow>> {
    Ok(sqlx::query_as(
        "SELECT s.id AS service_id, s.name AS service_name, s.icon_type, s.icon_value, \
         g.id AS group_id, g.name AS group_name, sp.id AS space_id, sp.name AS space_name \
         FROM services s JOIN groups g ON g.id = s.group_id JOIN spaces sp ON sp.id = g.space_id \
         WHERE s.enabled = 1 AND (? IS NULL OR sp.id = ?) AND (? IS NULL OR g.id = ?) \
         ORDER BY sp.sort_order, sp.name, g.sort_order, g.name, s.sort_order, s.name",
    )
    .bind(space_id)
    .bind(space_id)
    .bind(group_id)
    .bind(group_id)
    .fetch_all(&state.pool)
    .await?)
}

async fn load_monitor_states(
    state: &AppState,
    space_id: Option<&str>,
    group_id: Option<&str>,
) -> AppResult<Vec<MonitorStateRow>> {
    Ok(sqlx::query_as(
        "SELECT m.service_id, COALESCE(ms.current_status, 'unknown') AS current_status \
         FROM monitors m JOIN services s ON s.id = m.service_id JOIN groups g ON g.id = s.group_id \
         LEFT JOIN monitor_states ms ON ms.monitor_id = m.id \
         WHERE s.enabled = 1 AND m.enabled = 1 AND m.monitor_type <> 'cert' \
         AND (? IS NULL OR g.space_id = ?) AND (? IS NULL OR g.id = ?)",
    )
    .bind(space_id)
    .bind(space_id)
    .bind(group_id)
    .bind(group_id)
    .fetch_all(&state.pool)
    .await?)
}

async fn load_daily_rows(
    state: &AppState,
    from_date: &str,
    space_id: Option<&str>,
    group_id: Option<&str>,
) -> AppResult<Vec<DailyRow>> {
    Ok(sqlx::query_as(
        "SELECT m.service_id, d.stat_date, SUM(d.check_count) AS check_count, \
         SUM(d.up_count) AS up_count, SUM(d.down_count) AS down_count, \
         SUM(d.warning_count) AS warning_count, SUM(d.unknown_count) AS unknown_count, \
         SUM(d.incident_count) AS incident_count, \
         SUM(d.estimated_downtime_seconds) AS estimated_downtime_seconds, \
         SUM(d.latency_sum_ms) AS latency_sum_ms, SUM(d.latency_count) AS latency_count \
         FROM monitor_daily_health_stats d JOIN monitors m ON m.id = d.monitor_id \
         JOIN services s ON s.id = m.service_id JOIN groups g ON g.id = s.group_id \
         WHERE s.enabled = 1 AND m.enabled = 1 AND m.monitor_type <> 'cert' AND d.stat_date >= ? \
         AND (? IS NULL OR g.space_id = ?) AND (? IS NULL OR g.id = ?) \
         GROUP BY m.service_id, d.stat_date ORDER BY d.stat_date",
    )
    .bind(from_date)
    .bind(space_id)
    .bind(space_id)
    .bind(group_id)
    .bind(group_id)
    .fetch_all(&state.pool)
    .await?)
}

fn build_spaces(
    service_rows: Vec<ServiceRow>,
    mut aggregates: HashMap<String, ServiceAggregate>,
    dates: &[String],
) -> Vec<HealthSpace> {
    let mut spaces: Vec<HealthSpace> = Vec::new();
    for row in service_rows {
        let aggregate = aggregates.remove(&row.service_id).unwrap_or_default();
        let service = build_service(&row, aggregate, dates);
        let space_index = spaces
            .iter()
            .position(|space| space.id == row.space_id)
            .unwrap_or_else(|| {
                spaces.push(HealthSpace {
                    id: row.space_id.clone(),
                    name: row.space_name.clone(),
                    summary: HealthSummary::default(),
                    groups: Vec::new(),
                });
                spaces.len() - 1
            });
        let groups = &mut spaces[space_index].groups;
        let group_index = groups
            .iter()
            .position(|group| group.id == row.group_id)
            .unwrap_or_else(|| {
                groups.push(HealthGroup {
                    id: row.group_id.clone(),
                    name: row.group_name.clone(),
                    summary: HealthSummary::default(),
                    services: Vec::new(),
                });
                groups.len() - 1
            });
        groups[group_index].services.push(service);
    }
    for space in &mut spaces {
        for group in &mut space.groups {
            group.summary = summarize_services(&group.services);
        }
        space.summary = summarize_groups(&space.groups);
    }
    spaces
}

fn build_service(row: &ServiceRow, aggregate: ServiceAggregate, dates: &[String]) -> HealthService {
    let coverage_days = aggregate
        .daily
        .values()
        .filter(|counts| counts.check_count > 0)
        .count();
    let daily = dates
        .iter()
        .map(|date| {
            let counts = aggregate.daily.get(date).cloned().unwrap_or_default();
            DailyHealthPoint {
                date: date.clone(),
                status: daily_status(&counts),
                check_count: counts.check_count,
                availability_percent: percent(counts.up_count, counts.check_count),
                fault_rate_percent: percent(counts.down_count, counts.check_count),
            }
        })
        .collect();
    HealthService {
        id: row.service_id.clone(),
        name: row.service_name.clone(),
        icon_type: row.icon_type.clone(),
        icon_value: row.icon_value.clone(),
        current_status: normalized_status(&aggregate.current_status).into(),
        monitor_count: aggregate.monitor_count,
        coverage_days,
        metrics: aggregate.counts.metrics(),
        daily,
    }
}

fn summarize_services(services: &[HealthService]) -> HealthSummary {
    let mut summary = HealthSummary::default();
    let mut counts = Counts::default();
    for service in services {
        summary.service_count += 1;
        summary.monitor_count += service.monitor_count;
        add_status(&mut summary, &service.current_status);
        summary.data_days = summary.data_days.max(service.coverage_days);
        counts.add_metrics(&service.metrics);
    }
    summary.metrics = counts.metrics();
    summary
}

fn summarize_groups(groups: &[HealthGroup]) -> HealthSummary {
    groups
        .iter()
        .fold(HealthSummary::default(), |mut summary, group| {
            summary.add(&group.summary);
            summary
        })
}

fn summarize_spaces(spaces: &[HealthSpace]) -> HealthSummary {
    spaces
        .iter()
        .fold(HealthSummary::default(), |mut summary, space| {
            summary.add(&space.summary);
            summary
        })
}

impl From<DailyRow> for Counts {
    fn from(row: DailyRow) -> Self {
        Self {
            check_count: row.check_count,
            up_count: row.up_count,
            down_count: row.down_count,
            warning_count: row.warning_count,
            unknown_count: row.unknown_count,
            incident_count: row.incident_count,
            estimated_downtime_seconds: row.estimated_downtime_seconds,
            latency_sum_ms: row.latency_sum_ms,
            latency_count: row.latency_count,
        }
    }
}

impl Counts {
    fn add(&mut self, other: &Self) {
        self.check_count += other.check_count;
        self.up_count += other.up_count;
        self.down_count += other.down_count;
        self.warning_count += other.warning_count;
        self.unknown_count += other.unknown_count;
        self.incident_count += other.incident_count;
        self.estimated_downtime_seconds += other.estimated_downtime_seconds;
        self.latency_sum_ms += other.latency_sum_ms;
        self.latency_count += other.latency_count;
    }

    fn add_metrics(&mut self, metrics: &HealthMetrics) {
        self.check_count += metrics.check_count;
        self.up_count += metrics.up_count;
        self.down_count += metrics.down_count;
        self.warning_count += metrics.warning_count;
        self.unknown_count += metrics.unknown_count;
        self.incident_count += metrics.incident_count;
        self.estimated_downtime_seconds += metrics.estimated_downtime_seconds;
        if let Some(avg_latency_ms) = metrics.avg_latency_ms {
            self.latency_sum_ms += (avg_latency_ms * metrics.latency_sample_count as f64) as i64;
            self.latency_count += metrics.latency_sample_count;
        }
    }

    fn metrics(&self) -> HealthMetrics {
        HealthMetrics {
            check_count: self.check_count,
            up_count: self.up_count,
            down_count: self.down_count,
            warning_count: self.warning_count,
            unknown_count: self.unknown_count,
            incident_count: self.incident_count,
            estimated_downtime_seconds: self.estimated_downtime_seconds,
            availability_percent: percent(self.up_count, self.check_count),
            fault_rate_percent: percent(self.down_count, self.check_count),
            warning_rate_percent: percent(self.warning_count, self.check_count),
            avg_latency_ms: (self.latency_count > 0)
                .then(|| self.latency_sum_ms as f64 / self.latency_count as f64),
            latency_sample_count: self.latency_count,
        }
    }
}

impl HealthSummary {
    fn add(&mut self, other: &Self) {
        self.service_count += other.service_count;
        self.monitor_count += other.monitor_count;
        self.online_service_count += other.online_service_count;
        self.down_service_count += other.down_service_count;
        self.warning_service_count += other.warning_service_count;
        self.unknown_service_count += other.unknown_service_count;
        self.data_days = self.data_days.max(other.data_days);
        let mut counts = Counts::default();
        counts.add_metrics(&self.metrics);
        counts.add_metrics(&other.metrics);
        self.metrics = counts.metrics();
    }
}

fn add_status(summary: &mut HealthSummary, status: &str) {
    match normalized_status(status) {
        "up" => summary.online_service_count += 1,
        "down" => summary.down_service_count += 1,
        "warning" => summary.warning_service_count += 1,
        _ => summary.unknown_service_count += 1,
    }
}

fn default_range() -> String {
    "7d".into()
}

fn parse_range_days(range: &str) -> AppResult<i64> {
    match range {
        "7d" => Ok(7),
        "15d" => Ok(15),
        "30d" => Ok(30),
        "365d" => Ok(365),
        _ => Err(AppError::Validation(
            "统计范围仅支持 7d、15d、30d 或 365d".into(),
        )),
    }
}

fn normalized_filter(value: Option<String>) -> Option<String> {
    value
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty())
}

fn worse_status(current: &str, candidate: &str) -> String {
    if status_priority(candidate) < status_priority(current) {
        normalized_status(candidate).into()
    } else {
        normalized_status(current).into()
    }
}

fn normalized_status(status: &str) -> &'static str {
    match status {
        "up" => "up",
        "down" => "down",
        "warning" => "warning",
        _ => "unknown",
    }
}

fn status_priority(status: &str) -> u8 {
    match normalized_status(status) {
        "down" => 0,
        "warning" => 1,
        "unknown" => 2,
        _ => 3,
    }
}

fn daily_status(counts: &Counts) -> &'static str {
    if counts.check_count == 0 {
        "unknown"
    } else if counts.down_count > 0 {
        "down"
    } else if counts.warning_count > 0 {
        "warning"
    } else if counts.unknown_count > 0 {
        "unknown"
    } else {
        "up"
    }
}

fn percent(value: i64, total: i64) -> Option<f64> {
    (total > 0).then(|| ((value as f64 / total as f64 * 10_000.0).round()) / 100.0)
}

#[cfg(test)]
mod tests {
    use super::{parse_range_days, percent};

    #[test]
    fn only_supported_health_ranges_are_accepted() {
        assert_eq!(parse_range_days("15d").unwrap(), 15);
        assert!(parse_range_days("90d").is_err());
    }

    #[test]
    fn percentages_keep_two_decimal_places() {
        assert_eq!(percent(2, 3), Some(66.67));
        assert_eq!(percent(0, 0), None);
    }
}
