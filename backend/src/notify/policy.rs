use chrono::{Duration, Utc};

use crate::state::AppState;

pub fn event_type(
    previous: &str,
    current: &str,
    consecutive_failures: i64,
    failure_threshold: i64,
) -> Option<&'static str> {
    match (previous, current) {
        (_, "down") if consecutive_failures >= failure_threshold.max(1) => Some("monitor_down"),
        (_, "up") => Some("monitor_recovery"),
        ("up" | "unknown", "warning") => Some("monitor_warning"),
        _ => None,
    }
}

pub async fn in_cooldown(
    state: &AppState,
    monitor_id: &str,
    channel_id: &str,
    event_type: &str,
    cooldown_sec: i64,
) -> bool {
    let cutoff = (Utc::now() - Duration::seconds(cooldown_sec.max(0))).to_rfc3339();
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM notification_deliveries WHERE monitor_id = ? AND channel_id = ? \
         AND event_type = ? AND success = 1 AND delivered_at >= ?",
    )
    .bind(monitor_id)
    .bind(channel_id)
    .bind(event_type)
    .bind(cutoff)
    .fetch_one(&state.pool)
    .await
    .unwrap_or(0)
        > 0
}

pub async fn has_open_event(
    state: &AppState,
    monitor_id: &str,
    channel_id: &str,
    event_type: &str,
) -> bool {
    if tracked_open_event(state, monitor_id, channel_id, Some(event_type)).await {
        return true;
    }
    let row: Result<(Option<String>, Option<String>), _> = sqlx::query_as(
        "SELECT \
            MAX(CASE WHEN event_type = ? THEN delivered_at END), \
            MAX(CASE WHEN event_type = 'monitor_recovery' THEN delivered_at END) \
         FROM notification_deliveries \
         WHERE monitor_id = ? AND channel_id = ? AND success = 1",
    )
    .bind(event_type)
    .bind(monitor_id)
    .bind(channel_id)
    .fetch_one(&state.pool)
    .await;
    row.ok()
        .is_some_and(|(alert_at, recovery_at)| incident_is_open(alert_at, recovery_at))
}

pub async fn should_send_recovery(
    state: &AppState,
    monitor_id: &str,
    channel_id: &str,
    previous: &str,
) -> bool {
    if tracked_open_event(state, monitor_id, channel_id, None).await {
        return true;
    }
    if matches!(previous, "down" | "warning") {
        return has_open_alert(state, monitor_id, channel_id).await;
    }
    let cutoff = (Utc::now() - Duration::minutes(10)).to_rfc3339();
    let row: Result<(Option<String>, Option<String>, Option<String>), _> = sqlx::query_as(
        "SELECT \
            MAX(CASE WHEN event_type IN ('monitor_down', 'monitor_warning') AND success = 1 THEN delivered_at END), \
            MAX(CASE WHEN event_type = 'monitor_recovery' AND success = 1 THEN delivered_at END), \
            MAX(CASE WHEN event_type = 'monitor_recovery' AND success = 0 THEN delivered_at END) \
         FROM notification_deliveries \
         WHERE monitor_id = ? AND channel_id = ?",
    )
    .bind(monitor_id)
    .bind(channel_id)
    .fetch_one(&state.pool)
    .await;
    row.ok()
        .is_some_and(|(alert_at, recovery_at, failed_recovery_at)| {
            incident_is_open(alert_at.clone(), recovery_at)
                && failed_recovery_at.is_some_and(|failed_at| {
                    alert_at.is_some_and(|alert_at| failed_at > alert_at) && failed_at >= cutoff
                })
        })
}

pub async fn update_open_event(
    state: &AppState,
    monitor_id: &str,
    channel_id: &str,
    event_type: &str,
) {
    update_open_event_with_aggregate(state, monitor_id, channel_id, event_type, None).await;
}

pub async fn update_open_event_with_aggregate(
    state: &AppState,
    monitor_id: &str,
    channel_id: &str,
    event_type: &str,
    aggregate_id: Option<&str>,
) {
    let result = if event_type == "monitor_recovery" {
        sqlx::query("DELETE FROM notification_open_events WHERE monitor_id = ? AND channel_id = ?")
            .bind(monitor_id)
            .bind(channel_id)
            .execute(&state.pool)
            .await
    } else if matches!(event_type, "monitor_down" | "monitor_warning") {
        sqlx::query(
            "INSERT INTO notification_open_events \
             (monitor_id, channel_id, event_type, opened_at, aggregate_id) \
             VALUES (?, ?, ?, ?, ?) ON CONFLICT(monitor_id, channel_id) DO UPDATE SET \
             event_type = excluded.event_type, opened_at = excluded.opened_at, \
             aggregate_id = excluded.aggregate_id",
        )
        .bind(monitor_id)
        .bind(channel_id)
        .bind(event_type)
        .bind(Utc::now().to_rfc3339())
        .bind(aggregate_id)
        .execute(&state.pool)
        .await
    } else {
        return;
    };
    if let Err(error) = result {
        tracing::warn!(monitor_id, channel_id, ?error, "更新通知事件状态失败");
    }
}

async fn tracked_open_event(
    state: &AppState,
    monitor_id: &str,
    channel_id: &str,
    event_type: Option<&str>,
) -> bool {
    let count = if let Some(event_type) = event_type {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM notification_open_events \
             WHERE monitor_id = ? AND channel_id = ? AND event_type = ?",
        )
        .bind(monitor_id)
        .bind(channel_id)
        .bind(event_type)
        .fetch_one(&state.pool)
        .await
    } else {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM notification_open_events WHERE monitor_id = ? AND channel_id = ?",
        )
        .bind(monitor_id)
        .bind(channel_id)
        .fetch_one(&state.pool)
        .await
    };
    count.unwrap_or(0) > 0
}

pub async fn group_burst_limited(
    state: &AppState,
    service_id: Option<&str>,
    channel_id: &str,
    limit: i64,
    window_sec: i64,
) -> bool {
    if limit <= 0 {
        return false;
    }
    let Some(service_id) = service_id else {
        return false;
    };
    let cutoff = (Utc::now() - Duration::seconds(window_sec.max(10))).to_rfc3339();
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(DISTINCT d.monitor_id) \
         FROM notification_deliveries d \
         JOIN monitors m ON m.id = d.monitor_id \
         JOIN services s ON s.id = m.service_id \
         WHERE d.channel_id = ? AND d.event_type = 'monitor_down' AND d.success = 1 \
         AND d.delivered_at >= ? \
         AND s.group_id = (SELECT group_id FROM services WHERE id = ?)",
    )
    .bind(channel_id)
    .bind(cutoff)
    .bind(service_id)
    .fetch_one(&state.pool)
    .await
    .unwrap_or(0)
        >= limit
}

pub async fn setting_i64(state: &AppState, key: &str, fallback: i64) -> i64 {
    sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(&state.pool)
        .await
        .ok()
        .flatten()
        .and_then(|value| value.parse().ok())
        .unwrap_or(fallback)
}

fn has_open_alert_query() -> &'static str {
    "SELECT \
        MAX(CASE WHEN event_type IN ('monitor_down', 'monitor_warning') THEN delivered_at END), \
        MAX(CASE WHEN event_type = 'monitor_recovery' THEN delivered_at END) \
     FROM notification_deliveries \
     WHERE monitor_id = ? AND channel_id = ? AND success = 1"
}

async fn has_open_alert(state: &AppState, monitor_id: &str, channel_id: &str) -> bool {
    let row: Result<(Option<String>, Option<String>), _> = sqlx::query_as(has_open_alert_query())
        .bind(monitor_id)
        .bind(channel_id)
        .fetch_one(&state.pool)
        .await;
    row.ok()
        .is_some_and(|(alert_at, recovery_at)| incident_is_open(alert_at, recovery_at))
}

fn incident_is_open(alert_at: Option<String>, recovery_at: Option<String>) -> bool {
    alert_at.is_some_and(|alert_at| recovery_at.is_none_or(|recovery_at| alert_at > recovery_at))
}

#[cfg(test)]
mod tests {
    use super::{event_type, incident_is_open};

    #[test]
    fn consecutive_failures_control_down_events() {
        assert_eq!(event_type("up", "down", 1, 2), None);
        assert_eq!(event_type("down", "down", 2, 2), Some("monitor_down"));
        assert_eq!(event_type("down", "up", 0, 2), Some("monitor_recovery"));
        assert_eq!(event_type("up", "up", 0, 2), Some("monitor_recovery"));
        assert_eq!(
            event_type("unknown", "warning", 0, 2),
            Some("monitor_warning")
        );
        assert_eq!(event_type("warning", "warning", 0, 2), None);
    }

    #[test]
    fn recovery_only_closes_a_newer_open_incident() {
        assert!(incident_is_open(Some("2026-07-16T10:00:00Z".into()), None));
        assert!(incident_is_open(
            Some("2026-07-16T10:00:00Z".into()),
            Some("2026-07-16T09:00:00Z".into())
        ));
        assert!(!incident_is_open(
            Some("2026-07-16T10:00:00Z".into()),
            Some("2026-07-16T11:00:00Z".into())
        ));
        assert!(!incident_is_open(None, None));
    }
}
