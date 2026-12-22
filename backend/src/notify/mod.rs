pub mod aggregation;
pub mod bark;
pub mod dispatcher;
pub mod policy;
pub mod synology_chat;
pub mod webhook;

use anyhow::{Context, Result, bail};
use reqwest::Client;
use serde::Serialize;
use serde_json::Value;
use std::{
    error::Error,
    fmt,
    sync::OnceLock,
    time::Duration,
};

use crate::{
    models::{monitor::MonitorRow, notification::NotificationEvent},
    monitor, time,
};

/// 复用的通知 HTTP 客户端，避免无超时请求阻塞通知聚合队列。
pub fn http_client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(15))
            .build()
            .expect("无法初始化通知 HTTP 客户端")
    })
}

/// 根据监控地址来源解析实际目标，用于通知展示。
pub fn resolve_monitor_target(
    monitor: &MonitorRow,
    local_url: Option<&str>,
    public_url: Option<&str>,
) -> Option<String> {
    if matches!(monitor.monitor_type.as_str(), "http" | "http_keyword") {
        let resolved = match monitor.target_url_mode.as_str() {
            "custom" => monitor::http::clean_url(monitor.target_url.clone()),
            "local" => monitor::http::clean_url(local_url.map(ToOwned::to_owned)),
            "public" => monitor::http::clean_url(public_url.map(ToOwned::to_owned)),
            _ => None,
        };
        if resolved.is_some() {
            return resolved;
        }
    }
    monitor::http::clean_url(monitor.target_url.clone())
        .or_else(|| monitor::http::clean_url(monitor.domain.clone()))
}

#[derive(Clone, Debug, Serialize)]
pub struct SendResult {
    pub status_code: u16,
    pub response_summary: String,
    pub request_method: String,
    pub request_url: String,
    pub request_payload: String,
}

#[derive(Debug)]
pub struct SendFailure {
    pub result: SendResult,
    pub message: String,
}

impl fmt::Display for SendFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for SendFailure {}

impl SendResult {
    pub fn empty() -> Self {
        Self {
            status_code: 0,
            response_summary: String::new(),
            request_method: String::new(),
            request_url: String::new(),
            request_payload: String::new(),
        }
    }
}

pub fn failure_result(error: &anyhow::Error) -> Option<SendResult> {
    error
        .downcast_ref::<SendFailure>()
        .map(|failure| failure.result.clone())
}

pub async fn send(
    client: &reqwest::Client,
    channel_type: &str,
    config: &Value,
    event: &NotificationEvent,
) -> Result<SendResult> {
    tracing::info!(
        channel_type,
        monitor_id = %event.monitor_id,
        event_type = %event.event_type,
        "开始发送第三方通知"
    );
    let result = match channel_type {
        "bark" => bark::send(client, config, event).await,
        "webhook" => webhook::send(client, config, event).await,
        "synology_chat" => synology_chat::send(client, config, event).await,
        _ => bail!("不支持的通知类型"),
    };
    match &result {
        Ok(value) => tracing::info!(
            channel_type,
            status_code = value.status_code,
            "第三方通知发送完成"
        ),
        Err(error) => tracing::warn!(
            channel_type,
            error = %redact_sensitive_text(&error.to_string()),
            "第三方通知发送失败"
        ),
    }
    result
}

pub async fn response_result(
    response: reqwest::Response,
    request_method: impl Into<String>,
    request_url: impl Into<String>,
    request_payload: impl Into<String>,
) -> Result<SendResult> {
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    let summary = redact_sensitive_text(&body.chars().take(512).collect::<String>());
    let result = SendResult {
        status_code: status.as_u16(),
        response_summary: summary.clone(),
        request_method: request_method.into(),
        request_url: request_url.into(),
        request_payload: request_payload.into().chars().take(2048).collect(),
    };
    if !status.is_success() {
        return Err(SendFailure {
            result,
            message: format!("通知服务返回 HTTP {}：{}", status.as_u16(), summary),
        }
        .into());
    }
    Ok(result)
}

pub fn required<'a>(config: &'a Value, key: &str) -> Result<&'a str> {
    config
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .with_context(|| format!("缺少通知配置 {key}"))
}

pub fn redact_sensitive_text(input: &str) -> String {
    [
        "access_token",
        "refresh_token",
        "api_key",
        "apikey",
        "token",
        "secret",
        "password",
        "device_key",
    ]
    .into_iter()
    .fold(input.to_owned(), |text, key| redact_parameter(&text, key))
}

fn redact_parameter(input: &str, key: &str) -> String {
    let pattern = format!("{key}=");
    let mut output = input.to_owned();
    let mut search_from = 0;
    loop {
        let lowercase = output.to_ascii_lowercase();
        let Some(relative_start) = lowercase[search_from..].find(&pattern) else {
            return output;
        };
        let value_start = search_from + relative_start + pattern.len();
        let value_end = output.as_bytes()[value_start..]
            .iter()
            .position(|byte| matches!(byte, b'&' | b' ' | b')' | b']' | b'}' | b'"' | b'\''))
            .map_or(output.len(), |offset| value_start + offset);
        output.replace_range(value_start..value_end, "***");
        search_from = value_start + 3;
    }
}

pub fn status_icon(status: &str) -> &'static str {
    match status {
        "up" => "✅ Up",
        "warning" => "🟡 Warning",
        "down" => "🔴 Down",
        _ => "⚪ Unknown",
    }
}

pub fn status_message(event: &NotificationEvent) -> String {
    let service = event.service_name.as_deref().unwrap_or(&event.monitor_name);
    let target = event.target.as_deref().unwrap_or("");
    let status = status_icon(&event.status);
    let latency = event
        .latency_ms
        .map(|value| format!("{value} ms"))
        .unwrap_or_else(|| "—".into());
    let checked_at = format_checked_at(&event.checked_at);
    let detail = detail_text(event);
    let location = location_line(event);
    let summary_location = summary_location(event);
    let status_code = event
        .status_code
        .map(|value| format!("\n状态码：{value}"))
        .unwrap_or_default();

    format!(
        "{status} · {summary_location}{service} · {check_label}\n{detail}\n\n服务：{service}{location}\n检查项：{check_label}\n监控名称：{monitor}\n地址：{target}\n状态：{status}\n响应时间：{latency}\n检查时间：{checked_at}{status_code}\n详情：{detail}\n\n—— ServiceCompass ——",
        check_label = event.check_label,
        monitor = event.monitor_name
    )
}

fn location_line(event: &NotificationEvent) -> String {
    let Some(space) = event.space_name.as_deref() else {
        return String::new();
    };
    let group = event.group_name.as_deref().unwrap_or("未分组");
    format!("\n位置：{space} / {group}")
}

fn summary_location(event: &NotificationEvent) -> String {
    let Some(space) = event.space_name.as_deref() else {
        return String::new();
    };
    let group = event.group_name.as_deref().unwrap_or("未分组");
    format!(
        "{} / {} · ",
        compact_text(space, 12),
        compact_text(group, 12)
    )
}

fn compact_text(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();
    let text = chars.by_ref().take(max_chars).collect::<String>();
    if chars.next().is_some() {
        format!("{text}…")
    } else {
        text
    }
}

fn detail_text(event: &NotificationEvent) -> String {
    if !event.message.trim().is_empty() {
        return event.message.clone();
    }
    match event.status.as_str() {
        "up" => "healthy".into(),
        "warning" => "warning".into(),
        "down" => "down".into(),
        _ => "unknown".into(),
    }
}

fn format_checked_at(value: &str) -> String {
    time::format_rfc3339_for_display(value)
}

#[cfg(test)]
mod tests {
    use crate::{
        models::notification::NotificationEvent,
        notify::{redact_sensitive_text, status_message},
    };

    #[test]
    fn status_message_matches_chat_style() {
        let event = NotificationEvent {
            event_type: "monitor_down".into(),
            monitor_id: "monitor-1".into(),
            monitor_name: "HTTP".into(),
            check_label: "HTTP".into(),
            service_name: Some("new-api".into()),
            space_name: Some("Domestic".into()),
            group_name: Some("home".into()),
            status: "down".into(),
            message: "Request failed with status code 404".into(),
            target: Some("https://example.com".into()),
            latency_ms: Some(123),
            status_code: Some(404),
            checked_at: "2026-06-24T19:01:00.170+08:00".into(),
        };

        let message = status_message(&event);
        assert!(message.starts_with(
            "🔴 Down · Domestic / home · new-api · HTTP\nRequest failed with status code 404"
        ));
        assert!(message.contains("服务：new-api"));
        assert!(message.contains("位置：Domestic / home"));
        assert!(message.contains("检查项：HTTP"));
        assert!(message.contains("监控名称：HTTP"));
        assert!(message.contains("状态：🔴 Down"));
        assert!(message.contains("响应时间：123 ms"));
        assert!(message.contains("状态码：404"));
        assert!(message.contains("详情：Request failed with status code 404"));
        assert!(message.ends_with("—— ServiceCompass ——"));
    }

    #[test]
    fn sensitive_query_values_are_redacted() {
        let text = "request failed: https://example.com/hook?token=secret&api_key=abc)";
        let redacted = redact_sensitive_text(text);
        assert_eq!(
            redacted,
            "request failed: https://example.com/hook?token=***&api_key=***)"
        );
    }
}
