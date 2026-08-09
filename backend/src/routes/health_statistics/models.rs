use std::collections::HashMap;

use serde::Serialize;

#[derive(Clone, Default)]
pub(super) struct Counts {
    pub(super) check_count: i64,
    pub(super) up_count: i64,
    pub(super) down_count: i64,
    pub(super) warning_count: i64,
    pub(super) unknown_count: i64,
    pub(super) incident_count: i64,
    pub(super) estimated_downtime_seconds: i64,
    pub(super) latency_sum_ms: i64,
    pub(super) latency_count: i64,
}

#[derive(Default)]
pub(super) struct ServiceAggregate {
    pub(super) counts: Counts,
    pub(super) daily: HashMap<String, Counts>,
    pub(super) monitor_count: usize,
    pub(super) current_status: String,
}

#[derive(Serialize)]
pub(super) struct HealthStatisticsPayload {
    pub(super) range: String,
    pub(super) range_days: i64,
    pub(super) from_date: String,
    pub(super) to_date: String,
    pub(super) generated_at: String,
    pub(super) summary: HealthSummary,
    pub(super) spaces: Vec<HealthSpace>,
}

#[derive(Serialize)]
pub(super) struct HealthSpace {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) summary: HealthSummary,
    pub(super) groups: Vec<HealthGroup>,
}

#[derive(Serialize)]
pub(super) struct HealthGroup {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) summary: HealthSummary,
    pub(super) services: Vec<HealthService>,
}

#[derive(Serialize)]
pub(super) struct HealthService {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) icon_type: String,
    pub(super) icon_value: Option<String>,
    pub(super) current_status: String,
    pub(super) monitor_count: usize,
    pub(super) coverage_days: usize,
    pub(super) metrics: HealthMetrics,
    pub(super) daily: Vec<DailyHealthPoint>,
}

#[derive(Clone, Default, Serialize)]
pub(super) struct HealthSummary {
    pub(super) service_count: usize,
    pub(super) monitor_count: usize,
    pub(super) online_service_count: usize,
    pub(super) down_service_count: usize,
    pub(super) warning_service_count: usize,
    pub(super) unknown_service_count: usize,
    pub(super) data_days: usize,
    #[serde(flatten)]
    pub(super) metrics: HealthMetrics,
}

#[derive(Clone, Default, Serialize)]
pub(super) struct HealthMetrics {
    pub(super) check_count: i64,
    pub(super) up_count: i64,
    pub(super) down_count: i64,
    pub(super) warning_count: i64,
    pub(super) unknown_count: i64,
    pub(super) incident_count: i64,
    pub(super) estimated_downtime_seconds: i64,
    pub(super) availability_percent: Option<f64>,
    pub(super) fault_rate_percent: Option<f64>,
    pub(super) warning_rate_percent: Option<f64>,
    pub(super) avg_latency_ms: Option<f64>,
    #[serde(skip)]
    pub(super) latency_sample_count: i64,
}

#[derive(Serialize)]
pub(super) struct DailyHealthPoint {
    pub(super) date: String,
    pub(super) status: &'static str,
    pub(super) check_count: i64,
    pub(super) availability_percent: Option<f64>,
    pub(super) fault_rate_percent: Option<f64>,
}
