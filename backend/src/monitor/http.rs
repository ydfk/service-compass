use std::{
    fmt,
    sync::OnceLock,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use reqwest::{Client, Method, header::CONTENT_TYPE, redirect::Policy};

use crate::{models::monitor::MonitorRow, monitor::CheckResult, state::AppState};

/// 仅用于标识本地配置/解密异常，避免被当作网络故障重试或计入宕机。
#[derive(Debug)]
struct LocalConfigError(String);

impl fmt::Display for LocalConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for LocalConfigError {}

pub async fn check(state: &AppState, monitor: &MonitorRow) -> CheckResult {
    let attempts = monitor.retries.max(0) + 1;
    let mut last = CheckResult::down("检查未执行");
    for attempt in 0..attempts {
        last = match check_once(state, monitor).await {
            Ok(result) => result,
            Err(error) => {
                if error.downcast_ref::<sqlx::Error>().is_some() {
                    return CheckResult::internal("HTTP 检查读取本地配置失败");
                }
                if let Some(config_error) = error.downcast_ref::<LocalConfigError>() {
                    tracing::warn!(
                        monitor_id = %monitor.id,
                        error = %config_error,
                        "HTTP 监控本地敏感配置异常，跳过重试"
                    );
                    return CheckResult::internal(config_error.to_string());
                }
                tracing::warn!(
                    monitor_id = %monitor.id,
                    attempt = attempt + 1,
                    attempts,
                    ?error,
                    "HTTP 监控请求失败"
                );
                CheckResult::down(request_error_message(&error))
            }
        };
        if last.status == "up" || attempt + 1 == attempts {
            return last;
        }
        tokio::time::sleep(Duration::from_secs(monitor.retry_interval_sec.max(0) as u64)).await;
    }
    last
}

async fn check_once(state: &AppState, monitor: &MonitorRow) -> Result<CheckResult> {
    let url = resolve_url(state, monitor).await?;
    tracing::info!(
        monitor_id = %monitor.id,
        method = %monitor.method,
        target_url_mode = %monitor.target_url_mode,
        url = %url,
        "开始 HTTP 监控请求"
    );
    let client = shared_client(monitor.tls_verify, monitor.follow_redirects)?;
    let method = Method::from_bytes(monitor.method.as_bytes()).context("请求方法无效")?;
    let mut request = client
        .request(method, &url)
        .timeout(Duration::from_secs(monitor.timeout_sec.max(1) as u64));
    if monitor.auth_type == "basic" {
        let username = monitor.auth_username.as_deref().unwrap_or_default();
        let password = secret_text(state, monitor.auth_password_secret.as_deref())?
            .unwrap_or_default();
        request = request.basic_auth(username, Some(password));
    }
    if let Some(headers) = request_headers(state, monitor)? {
        for (key, value) in headers {
            request = request.header(key, value);
        }
    }
    if monitor.method == "POST"
        && let Some(body) = secret_text(state, monitor.request_body_secret.as_deref())?
    {
        request = request.body(body);
        if monitor.request_body_type == "form" {
            request = request.header(CONTENT_TYPE, "application/x-www-form-urlencoded");
        } else {
            request = request.header(CONTENT_TYPE, "application/json");
        }
    }

    let started = Instant::now();
    let response = request.send().await?;
    let latency_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    let status_code = i64::from(response.status().as_u16());
    tracing::info!(
        monitor_id = %monitor.id,
        status_code,
        latency_ms,
        "HTTP 监控收到响应"
    );
    if !(monitor.expected_status_min..=monitor.expected_status_max).contains(&status_code) {
        bail!("HTTP 状态码 {status_code} 不在预期范围");
    }
    if monitor.monitor_type == "http_keyword" {
        let keyword = monitor.keyword.as_deref().context("关键字不能为空")?;
        let body = response.text().await?;
        if !body.contains(keyword) {
            bail!("响应内容不包含关键字");
        }
    }
    Ok(CheckResult {
        status: "up".into(),
        latency_ms: Some(latency_ms),
        status_code: Some(status_code),
        error_message: None,
        extra_json: None,
        internal_error: false,
    })
}

fn request_error_message(error: &anyhow::Error) -> String {
    if error.chain().any(|cause| {
        let message = cause.to_string();
        message.contains("Temporary failure in name resolution")
            || message.contains("failed to lookup address information")
    }) {
        return "HTTP 域名解析失败".into();
    }
    if let Some(error) = error.downcast_ref::<reqwest::Error>() {
        if error.is_timeout() {
            return "HTTP 请求超时".into();
        }
        if error.is_connect() {
            return "HTTP 连接失败".into();
        }
        if error.is_decode() {
            return "HTTP 响应解析失败".into();
        }
    }
    error.to_string()
}

fn shared_client(tls_verify: bool, follow_redirects: bool) -> Result<&'static Client> {
    static VERIFY_REDIRECT: OnceLock<Client> = OnceLock::new();
    static VERIFY_NO_REDIRECT: OnceLock<Client> = OnceLock::new();
    static INSECURE_REDIRECT: OnceLock<Client> = OnceLock::new();
    static INSECURE_NO_REDIRECT: OnceLock<Client> = OnceLock::new();

    let cell = match (tls_verify, follow_redirects) {
        (true, true) => &VERIFY_REDIRECT,
        (true, false) => &VERIFY_NO_REDIRECT,
        (false, true) => &INSECURE_REDIRECT,
        (false, false) => &INSECURE_NO_REDIRECT,
    };
    if let Some(client) = cell.get() {
        return Ok(client);
    }
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .danger_accept_invalid_certs(!tls_verify)
        .redirect(if follow_redirects {
            Policy::limited(10)
        } else {
            Policy::none()
        })
        .build()?;
    Ok(cell.get_or_init(|| client))
}

fn secret_text(state: &AppState, secret: Option<&str>) -> Result<Option<String>> {
    secret
        .map(|value| {
            state.secrets.decrypt(value).map_err(|_| {
                anyhow::Error::new(LocalConfigError(
                    "HTTP 监控敏感配置解密失败，请重新保存监控配置".into(),
                ))
            })
        })
        .transpose()
}

fn request_headers(
    state: &AppState,
    monitor: &MonitorRow,
) -> Result<Option<Vec<(String, String)>>> {
    let Some(headers) = secret_text(state, monitor.request_headers_secret.as_deref())? else {
        return Ok(None);
    };
    let parsed = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&headers)
        .context("请求头必须是 JSON 对象")?;
    Ok(Some(
        parsed
            .into_iter()
            .filter_map(|(key, value)| value.as_str().map(|value| (key, value.to_string())))
            .collect(),
    ))
}

pub fn clean_url(value: Option<String>) -> Option<String> {
    let trimmed = value?.trim().to_owned();
    if trimmed.is_empty() || matches!(trimmed.as_str(), "http://" | "https://") {
        None
    } else {
        Some(trimmed)
    }
}

pub async fn resolve_target_url(state: &AppState, monitor: &MonitorRow) -> Result<String> {
    if monitor.target_url_mode == "custom" {
        return clean_url(monitor.target_url.clone()).context("目标 URL 不能为空");
    }
    let service_id = monitor.service_id.as_deref().context("监控未关联服务")?;
    let row: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT local_url, public_url FROM services WHERE id = ?")
            .bind(service_id)
            .fetch_optional(&state.pool)
            .await?;
    let (local, public) = row.context("关联服务不存在")?;
    match monitor.target_url_mode.as_str() {
        "local" => clean_url(local).context("关联服务未配置内网地址"),
        "public" => clean_url(public).context("关联服务未配置外网地址"),
        _ => bail!("监控地址来源配置无效"),
    }
}

async fn resolve_url(state: &AppState, monitor: &MonitorRow) -> Result<String> {
    resolve_target_url(state, monitor).await
}

#[cfg(test)]
mod tests {
    use super::clean_url;

    #[test]
    fn clean_url_filters_empty_and_scheme_only_values() {
        assert_eq!(clean_url(None), None);
        assert_eq!(clean_url(Some("   ".into())), None);
        assert_eq!(clean_url(Some("http://".into())), None);
        assert_eq!(clean_url(Some("https://".into())), None);
        assert_eq!(
            clean_url(Some("  http://10.0.0.2:8080/health  ".into())).as_deref(),
            Some("http://10.0.0.2:8080/health")
        );
    }
}
