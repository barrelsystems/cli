use reqwest::blocking::Response;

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

/// Reads a non-success response's status and body, for callers to wrap in
/// their own error type -- every HTTP client in this crate rejects the same
/// way, but each keeps its own error enum rather than sharing one.
pub(crate) fn read_error_body(response: Response) -> (u16, String) {
    let status = response.status().as_u16();
    let body = response.text().unwrap_or_default();
    (status, body)
}
