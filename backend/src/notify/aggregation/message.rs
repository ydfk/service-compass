use chrono::Utc;

use crate::{
    models::notification::NotificationEvent,
    notify::{self, dispatcher},
};

use super::Candidate;

pub(super) fn individual_event(candidate: &Candidate) -> NotificationEvent {
    NotificationEvent {
        event_type: candidate.pending.event_type.clone(),
        monitor_id: candidate.monitor.id.clone(),
        monitor_name: candidate.monitor.name.clone(),
        check_label: dispatcher::check_label(&candidate.monitor).into(),
        service_name: candidate.context.service_name.clone(),
        space_name: candidate.context.space_name.clone(),
        group_name: candidate.context.group_name.clone(),
        status: candidate.context.current_status.clone(),
        message: candidate
            .context
            .last_error
            .clone()
            .unwrap_or_else(|| dispatcher::default_message(&candidate.context.current_status)),
        target: notify::resolve_monitor_target(
            &candidate.monitor,
            candidate.context.local_url.as_deref(),
            candidate.context.public_url.as_deref(),
        ),
        latency_ms: candidate.context.last_latency_ms,
        status_code: None,
        checked_at: candidate
            .context
            .last_checked_at
            .clone()
            .unwrap_or_else(|| Utc::now().to_rfc3339()),
    }
}

pub(super) fn aggregate_event(candidates: &[Candidate]) -> NotificationEvent {
    let first = &candidates[0];
    let recovery = first.pending.event_type == "monitor_recovery";
    let names = candidates
        .iter()
        .filter_map(|item| item.context.service_name.as_deref())
        .take(8)
        .collect::<Vec<_>>();
    let remainder = candidates.len().saturating_sub(names.len());
    let affected = if remainder > 0 {
        format!("{} 等（另有 {remainder} 个）", names.join("、"))
    } else {
        names.join("、")
    };
    let message = if recovery {
        format!(
            "同一分组内 {} 个 HTTP 服务已恢复，公共入口或 DDNS 可能已恢复稳定。服务：{affected}",
            candidates.len()
        )
    } else {
        format!(
            "同一分组内 {} 个 HTTP 服务同时不可访问，可能是 DDNS、动态公网、网关或反向代理异常。服务：{affected}",
            candidates.len()
        )
    };
    NotificationEvent {
        event_type: first.pending.event_type.clone(),
        monitor_id: first.monitor.id.clone(),
        monitor_name: format!(
            "{} HTTP 聚合",
            first.context.group_name.as_deref().unwrap_or("未分组")
        ),
        check_label: "HTTP 聚合".into(),
        service_name: Some(format!("{} 个服务", candidates.len())),
        space_name: first.context.space_name.clone(),
        group_name: first.context.group_name.clone(),
        status: if recovery { "up" } else { "down" }.into(),
        message,
        target: None,
        latency_ms: None,
        status_code: None,
        checked_at: candidates
            .iter()
            .filter_map(|item| item.context.last_checked_at.as_deref())
            .max()
            .map(str::to_owned)
            .unwrap_or_else(|| Utc::now().to_rfc3339()),
    }
}
