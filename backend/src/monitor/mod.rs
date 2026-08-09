pub mod cert;
pub mod dns;
pub mod docker;
pub mod health;
pub mod history;
pub mod http;
pub mod postgres;
pub mod scheduler;
pub mod status;

use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct CheckResult {
    pub status: String,
    pub latency_ms: Option<i64>,
    pub status_code: Option<i64>,
    pub error_message: Option<String>,
    pub extra_json: Option<String>,
    #[serde(skip)]
    pub internal_error: bool,
}

impl CheckResult {
    pub fn down(message: impl Into<String>) -> Self {
        Self {
            status: "down".into(),
            latency_ms: None,
            status_code: None,
            error_message: Some(message.into()),
            extra_json: None,
            internal_error: false,
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            status: "unknown".into(),
            latency_ms: None,
            status_code: None,
            error_message: Some(message.into()),
            extra_json: None,
            internal_error: true,
        }
    }
}
