use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;

pub fn configured_timezone() -> String {
    std::env::var("TZ")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "UTC".into())
}

pub fn configured_tz() -> Tz {
    configured_timezone()
        .parse::<Tz>()
        .unwrap_or(chrono_tz::UTC)
}

pub fn now_in_configured_timezone() -> DateTime<Tz> {
    Utc::now().with_timezone(&configured_tz())
}

pub fn configured_date() -> NaiveDate {
    now_in_configured_timezone().date_naive()
}

pub fn filename_timestamp() -> String {
    now_in_configured_timezone()
        .format("%Y%m%d-%H%M%S")
        .to_string()
}

pub fn format_rfc3339_for_display(value: &str) -> String {
    DateTime::parse_from_rfc3339(value)
        .map(|time| {
            time.with_timezone(&configured_tz())
                .format("%Y-%m-%d %H:%M:%S%.3f")
                .to_string()
        })
        .unwrap_or_else(|_| value.to_owned())
}

pub fn rfc3339_date_in_configured_timezone(value: &str) -> Option<String> {
    DateTime::parse_from_rfc3339(value).ok().map(|time| {
        time.with_timezone(&configured_tz())
            .format("%Y-%m-%d")
            .to_string()
    })
}
