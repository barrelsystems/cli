use reqwest::blocking::Response;
use std::time::{Duration, SystemTime};

/// Shared base for every blocking HTTP client this crate builds: owns the
/// base URL and the underlying `reqwest` client, and joins request paths
/// consistently regardless of whether `base_url` carries a trailing slash.
pub(crate) struct HttpClient {
    base_url: String,
    pub(crate) inner: reqwest::blocking::Client,
}

impl HttpClient {
    pub(crate) fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            inner: reqwest::blocking::Client::new(),
        }
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url.trim_end_matches('/'))
    }
}

/// Retains the response body and retry instruction in the owning client's error type.
pub(crate) fn read_error_body(response: Response) -> (u16, String) {
    let status = response.status().as_u16();
    let delay = retry_after_delay(&response, SystemTime::now());
    let mut body = response.text().unwrap_or_default();

    if let Some(delay) = delay {
        let seconds = delay
            .as_secs()
            .saturating_add(u64::from(delay.subsec_nanos() > 0));
        body.push_str(&format!("\nRetry after {seconds} seconds."));
    }

    (status, body)
}

/// Parse the standard delay or HTTP-date without implementing a date parser here.
pub(crate) fn retry_after_delay(response: &Response, now: SystemTime) -> Option<Duration> {
    retry_after_value(
        response
            .headers()
            .get(reqwest::header::RETRY_AFTER)?
            .to_str()
            .ok()?,
        now,
    )
}

fn retry_after_value(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();

    if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Some(Duration::from_secs(
            value.parse::<u64>().unwrap_or(u64::MAX),
        ));
    }

    httpdate::parse_http_date(value)
        .ok()
        .map(|date| date.duration_since(now).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_retry_hints_and_rejects_invalid_values() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_791_504_000);

        for (header, expected) in [
            ("12", Some(Duration::from_secs(12))),
            ("0", Some(Duration::ZERO)),
            (
                "999999999999999999999999999999",
                Some(Duration::from_secs(u64::MAX)),
            ),
            ("1.5", None),
            ("-1", None),
            ("1e3", None),
            ("invalid", None),
        ] {
            assert_eq!(retry_after_value(header, now), expected);
        }

        let date = httpdate::fmt_http_date(now + Duration::from_secs(12));
        assert_eq!(retry_after_value(&date, now), Some(Duration::from_secs(12)));
        let past = httpdate::fmt_http_date(now - Duration::from_secs(12));
        assert_eq!(retry_after_value(&past, now), Some(Duration::ZERO));
    }
}
