use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Context;
use rustls::{ClientConfig, RootCertStore, pki_types::ServerName};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use x509_parser::{extensions::GeneralName, parse_x509_certificate};

use crate::{models::monitor::MonitorRow, monitor::CheckResult, state::AppState};

pub async fn check(state: &AppState, monitor: &MonitorRow) -> CheckResult {
    let attempts = monitor.retries.max(0) + 1;
    let mut last = CheckResult::down("检查未执行");
    for attempt in 0..attempts {
        last = check_once(state, monitor).await;
        if last.status != "down" || attempt + 1 == attempts {
            return last;
        }
        tracing::warn!(
            monitor_id = %monitor.id,
            attempt = attempt + 1,
            attempts,
            error = last.error_message.as_deref().unwrap_or("证书检查失败"),
            "TLS 证书检查失败，等待重试"
        );
        tokio::time::sleep(Duration::from_secs(monitor.retry_interval_sec.max(0) as u64)).await;
    }
    last
}

async fn check_once(state: &AppState, monitor: &MonitorRow) -> CheckResult {
    match tokio::time::timeout(
        Duration::from_secs(monitor.timeout_sec.max(1) as u64),
        check_inner(state, monitor),
    )
    .await
    {
        Ok(result) => result.unwrap_or_else(|error| cert_failure_result(&error)),
        Err(_) => cert_transport_failure("证书检查超时"),
    }
}

fn cert_failure_result(error: &anyhow::Error) -> CheckResult {
    if error.chain().any(|cause| {
        let message = cause.to_string();
        message.contains("Temporary failure in name resolution")
            || message.contains("failed to lookup address information")
    }) {
        return cert_transport_failure("证书域名解析失败");
    }
    let message = error.to_string();
    if message.contains("Connection refused") {
        return cert_transport_failure("证书服务连接被拒绝");
    }
    if message.to_ascii_lowercase().contains("certificate")
        || message.to_ascii_lowercase().contains("tls")
    {
        return CheckResult::down("TLS 证书握手失败");
    }
    CheckResult::down(message)
}

fn cert_transport_failure(message: &str) -> CheckResult {
    let mut result = CheckResult::down(message);
    result.extra_json = Some(serde_json::json!({ "failure_kind": "transport" }).to_string());
    result
}

async fn check_inner(state: &AppState, monitor: &MonitorRow) -> anyhow::Result<CheckResult> {
    let domain = monitor
        .domain
        .as_deref()
        .filter(|value| !value.is_empty())
        .context("域名不能为空")?;
    let port = u16::try_from(monitor.cert_port).context("证书端口无效")?;
    tracing::info!(monitor_id = %monitor.id, domain, port, "开始 TLS 证书检查");
    let started = Instant::now();
    let stream = TcpStream::connect((domain, port)).await?;
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(config));
    let server_name = ServerName::try_from(domain.to_owned()).context("域名无效")?;
    let tls = connector.connect(server_name, stream).await?;
    let certificates = tls
        .get_ref()
        .1
        .peer_certificates()
        .context("服务端没有返回证书")?;
    let certificate = certificates.first().context("证书链为空")?;
    let (_, parsed) = parse_x509_certificate(certificate.as_ref())?;
    let not_after = parsed.validity().not_after.timestamp();
    let now = chrono::Utc::now().timestamp();
    let days_left = (not_after - now) / 86_400;
    let warning_days = cert_expiry_warning_days(state).await;
    let status = if days_left <= 0 {
        "down"
    } else if days_left <= warning_days {
        "warning"
    } else {
        "up"
    };
    tracing::info!(monitor_id = %monitor.id, domain, port, days_left, warning_days, status, "TLS 证书检查完成");
    let sans = parsed
        .subject_alternative_name()?
        .map(|extension| {
            extension
                .value
                .general_names
                .iter()
                .filter_map(|name| match name {
                    GeneralName::DNSName(value) => Some((*value).to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Ok(CheckResult {
        status: status.into(),
        latency_ms: Some(i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX)),
        status_code: None,
        error_message: (status != "up").then(|| format!("证书剩余 {days_left} 天")),
        extra_json: Some(
            serde_json::json!({
                "issuer": parsed.issuer().to_string(),
                "subject": parsed.subject().to_string(),
                "not_before": parsed.validity().not_before.to_rfc2822().ok(),
                "not_after": parsed.validity().not_after.to_rfc2822().ok(),
                "days_left": days_left,
                "warning_days": warning_days,
                "sans": sans
            })
            .to_string(),
        ),
        internal_error: false,
    })
}

async fn cert_expiry_warning_days(state: &AppState) -> i64 {
    sqlx::query_scalar::<_, String>(
        "SELECT value FROM settings WHERE key = 'cert_expiry_warning_days'",
    )
    .fetch_optional(&state.pool)
    .await
    .ok()
    .flatten()
    .and_then(|value| value.parse().ok())
    .unwrap_or(30)
}

#[cfg(test)]
mod tests {
    use super::cert_transport_failure;

    #[test]
    fn transport_failure_is_tagged_for_notification_deduplication() {
        let result = cert_transport_failure("证书检查超时");
        assert_eq!(result.status, "down");
        assert_eq!(
            result.extra_json.as_deref(),
            Some(r#"{"failure_kind":"transport"}"#)
        );
    }
}
