use crate::http_client::{HttpClient, read_error_body, retry_after_delay};
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime};

/// `POST /projects/:projectId/releases`, authenticated by
/// `Authorization: Bearer <session or service token>` plus an optional
/// `idempotency-key` header. See `device_auth.rs` for the sign-in API calls.
pub trait ReleaseApiClient {
    fn create_release(&self, request: &CreateReleaseRequest) -> Result<Release, ApiClientError>;
    fn release_details(
        &self,
        project_id: &str,
        release_id: &str,
        bearer_token: &str,
    ) -> Result<ReleaseDetails, ApiClientError>;
    fn delete_preview(
        &self,
        project_id: &str,
        release_id: &str,
        bearer_token: &str,
    ) -> Result<DeleteReleasePreview, ApiClientError>;
    fn delete_release(
        &self,
        project_id: &str,
        release_id: &str,
        bearer_token: &str,
    ) -> Result<(), ApiClientError>;
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind")]
pub enum ArtifactIntegrity {
    #[serde(rename = "checksum")]
    Checksum { algorithm: String, value: String },
    #[serde(rename = "vendorDigest")]
    VendorDigest { source: String, value: String },
    #[serde(rename = "urlOnly")]
    UrlOnly,
}

/// A release's stored artifact as `GET .../details` returns it -- the
/// output shape, with a flat `integrityKind` plus nullable per-kind fields,
/// not the tagged `integrity` union `create`'s own input payload uses.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredReleaseArtifact {
    pub filename: String,
    pub platform: String,
    pub architecture: String,
    pub format: String,
    pub size_bytes: u64,
    pub url: String,
    pub integrity_kind: String,
    pub checksum_algorithm: Option<String>,
    pub checksum_value: Option<String>,
    pub digest_source: Option<String>,
    pub digest_value: Option<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("release {0:?} has integrityKind {1:?} but is missing the fields that kind requires")]
pub struct MalformedStoredArtifact(String, String);

impl StoredReleaseArtifact {
    /// Reconstructs `create`'s own tagged `integrity` input from this
    /// release's stored, flat representation of the same fact.
    pub fn into_input(self) -> Result<ReleaseArtifactInput, MalformedStoredArtifact> {
        let integrity = match self.integrity_kind.as_str() {
            "checksum" => match (self.checksum_algorithm, self.checksum_value) {
                (Some(algorithm), Some(value)) => ArtifactIntegrity::Checksum { algorithm, value },
                _ => {
                    return Err(MalformedStoredArtifact(self.filename, self.integrity_kind));
                }
            },
            "vendorDigest" => match (self.digest_source, self.digest_value) {
                (Some(source), Some(value)) => ArtifactIntegrity::VendorDigest { source, value },
                _ => {
                    return Err(MalformedStoredArtifact(self.filename, self.integrity_kind));
                }
            },
            "urlOnly" => ArtifactIntegrity::UrlOnly,
            _ => return Err(MalformedStoredArtifact(self.filename, self.integrity_kind)),
        };

        Ok(ReleaseArtifactInput {
            filename: self.filename,
            platform: self.platform,
            architecture: self.architecture,
            format: self.format,
            size_bytes: self.size_bytes,
            url: self.url,
            integrity,
        })
    }
}

/// `GET /projects/:projectId/releases/:releaseId/details` -- enough of an
/// existing release's identity to re-register it on another channel via
/// `release promote`, which otherwise shares no code with `create` (each
/// language-side CLI/console caller independently assembles its own
/// `create` payload; there is no shared core function between them).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseDetails {
    pub version: String,
    pub release_notes: String,
    pub artifacts: Vec<StoredReleaseArtifact>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReleaseArtifactInput {
    pub filename: String,
    pub platform: String,
    pub architecture: String,
    pub format: String,
    #[serde(rename = "sizeBytes")]
    pub size_bytes: u64,
    pub url: String,
    pub integrity: ArtifactIntegrity,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreateReleasePayload {
    #[serde(rename = "channelId")]
    pub channel_id: String,
    pub version: String,
    #[serde(rename = "releaseNotes")]
    pub release_notes: String,
    pub artifacts: Vec<ReleaseArtifactInput>,
}

#[derive(Debug, Clone)]
pub struct CreateReleaseRequest {
    pub project_id: String,
    /// The resolved session or service token; the client adds the `Bearer ` prefix.
    pub bearer_token: String,
    pub idempotency_key: Option<String>,
    pub payload: CreateReleasePayload,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Release {
    #[serde(
        rename = "channelKey",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub channel_key: Option<String>,
    pub id: String,
    #[serde(rename = "channelId")]
    pub channel_id: String,
    pub version: String,
    #[serde(rename = "releaseNotes")]
    pub release_notes: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

/// The next registered release after deleting the latest registration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextCandidateAfterDelete {
    pub id: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteReleasePreview {
    pub is_current_candidate: bool,
    pub next_candidate: Option<NextCandidateAfterDelete>,
}

#[derive(Debug, thiserror::Error)]
pub enum ApiClientError {
    #[error("network error calling the release API: {0}")]
    Network(#[from] reqwest::Error),
    #[error("release API rejected the request ({status}): {body}")]
    Rejected { status: u16, body: String },
}

const MAX_ATTEMPTS: u32 = 3;
const INITIAL_BACKOFF: Duration = Duration::from_secs(1);
// A long server-requested wait returns control to the caller rather than blocking a CI job.
const MAX_RETRY_WAIT: Duration = Duration::from_secs(30);

/// Delay before the next attempt, or `None` if this outcome shouldn't be
/// retried at all. `attempt` is 1-based (the attempt that just finished).
fn retry_delay(attempt: u32, retryable: bool) -> Option<Duration> {
    if !retryable || attempt >= MAX_ATTEMPTS {
        return None;
    }
    Some(INITIAL_BACKOFF * 2u32.pow(attempt - 1))
}

fn is_retryable_status(status: reqwest::StatusCode) -> bool {
    status.is_server_error()
}

pub struct HttpReleaseApiClient {
    http: HttpClient,
}

impl HttpReleaseApiClient {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            http: HttpClient::new(base_url),
        }
    }

    fn send_once(
        &self,
        request: &CreateReleaseRequest,
    ) -> reqwest::Result<reqwest::blocking::Response> {
        let url = self
            .http
            .url(&format!("/projects/{}/releases", request.project_id));

        let mut builder = self
            .http
            .inner
            .post(&url)
            .header("Authorization", format!("Bearer {}", request.bearer_token))
            .json(&request.payload);

        if let Some(key) = &request.idempotency_key {
            builder = builder.header("idempotency-key", key);
        }

        builder.send()
    }
}

impl ReleaseApiClient for HttpReleaseApiClient {
    fn create_release(&self, request: &CreateReleaseRequest) -> Result<Release, ApiClientError> {
        let mut attempt = 0;
        loop {
            attempt += 1;

            match self.send_once(request) {
                Ok(response) if response.status().is_success() => {
                    return Ok(response.json::<Release>()?);
                }
                Ok(response) => {
                    let status = response.status();
                    if let Some(delay) = retry_delay(attempt, is_retryable_status(status)) {
                        let delay = delay.max(
                            retry_after_delay(&response, SystemTime::now()).unwrap_or_default(),
                        );

                        if delay <= MAX_RETRY_WAIT {
                            std::thread::sleep(delay);
                            continue;
                        }
                    }

                    let (status, body) = read_error_body(response);
                    return Err(ApiClientError::Rejected { status, body });
                }
                Err(err) => {
                    let network_errors_are_always_retryable = true;
                    if let Some(delay) = retry_delay(attempt, network_errors_are_always_retryable) {
                        std::thread::sleep(delay);
                        continue;
                    }

                    return Err(ApiClientError::Network(err));
                }
            }
        }
    }

    fn release_details(
        &self,
        project_id: &str,
        release_id: &str,
        bearer_token: &str,
    ) -> Result<ReleaseDetails, ApiClientError> {
        let response = self
            .http
            .inner
            .get(self.http.url(&format!(
                "/projects/{project_id}/releases/{release_id}/details"
            )))
            .bearer_auth(bearer_token)
            .send()?;
        decode_response(response)
    }

    fn delete_preview(
        &self,
        project_id: &str,
        release_id: &str,
        bearer_token: &str,
    ) -> Result<DeleteReleasePreview, ApiClientError> {
        let response = self
            .http
            .inner
            .get(self.http.url(&format!(
                "/projects/{project_id}/releases/{release_id}/deletePreview"
            )))
            .bearer_auth(bearer_token)
            .send()?;
        decode_response(response)
    }

    fn delete_release(
        &self,
        project_id: &str,
        release_id: &str,
        bearer_token: &str,
    ) -> Result<(), ApiClientError> {
        let response = self
            .http
            .inner
            .delete(
                self.http
                    .url(&format!("/projects/{project_id}/releases/{release_id}")),
            )
            .bearer_auth(bearer_token)
            .send()?;
        decode_empty_response(response)
    }
}

fn decode_response<T: serde::de::DeserializeOwned>(
    response: reqwest::blocking::Response,
) -> Result<T, ApiClientError> {
    if response.status().is_success() {
        return Ok(response.json()?);
    }

    let (status, body) = read_error_body(response);
    Err(ApiClientError::Rejected { status, body })
}

/// For an endpoint whose success body is empty (`Schema.Void`) -- `.json()`
/// would fail to parse nothing at all.
fn decode_empty_response(response: reqwest::blocking::Response) -> Result<(), ApiClientError> {
    if response.status().is_success() {
        return Ok(());
    }

    let (status, body) = read_error_body(response);
    Err(ApiClientError::Rejected { status, body })
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::cell::RefCell;

    /// Records every request it was asked to send, so tests can assert on
    /// exactly what was sent rather than matching a wire-level HTTP mock.
    #[derive(Default)]
    pub struct FakeReleaseApiClient {
        pub requests: RefCell<Vec<CreateReleaseRequest>>,
        pub respond_with: Option<Release>,
        pub fail_with: Option<ApiClientError>,
        pub details_requests: RefCell<Vec<(String, String)>>,
        pub details_respond_with: Option<ReleaseDetails>,
        pub details_fail_with: Option<ApiClientError>,
        pub delete_preview_requests: RefCell<Vec<(String, String)>>,
        pub delete_preview_respond_with: Option<DeleteReleasePreview>,
        pub delete_preview_fail_with: Option<ApiClientError>,
        pub delete_requests: RefCell<Vec<(String, String)>>,
        pub delete_fail_with: Option<ApiClientError>,
    }

    impl ReleaseApiClient for FakeReleaseApiClient {
        fn create_release(
            &self,
            request: &CreateReleaseRequest,
        ) -> Result<Release, ApiClientError> {
            self.requests.borrow_mut().push(request.clone());

            if let Some(err) = &self.fail_with {
                return Err(match err {
                    ApiClientError::Rejected { status, body } => ApiClientError::Rejected {
                        status: *status,
                        body: body.clone(),
                    },
                    ApiClientError::Network(_) => ApiClientError::Rejected {
                        status: 0,
                        body: "simulated network error".to_string(),
                    },
                });
            }

            Ok(self.respond_with.clone().unwrap_or_else(|| Release {
                channel_key: Some("stable".to_string()),
                id: "rel_fake".to_string(),
                channel_id: request.payload.channel_id.clone(),
                version: request.payload.version.clone(),
                release_notes: request.payload.release_notes.clone(),
                created_at: "2026-01-01T00:00:00.000Z".to_string(),
            }))
        }

        fn release_details(
            &self,
            project_id: &str,
            release_id: &str,
            _bearer_token: &str,
        ) -> Result<ReleaseDetails, ApiClientError> {
            self.details_requests
                .borrow_mut()
                .push((project_id.to_string(), release_id.to_string()));

            if let Some(err) = &self.details_fail_with {
                return Err(match err {
                    ApiClientError::Rejected { status, body } => ApiClientError::Rejected {
                        status: *status,
                        body: body.clone(),
                    },
                    ApiClientError::Network(_) => ApiClientError::Rejected {
                        status: 0,
                        body: "simulated network error".to_string(),
                    },
                });
            }

            Ok(self
                .details_respond_with
                .clone()
                .unwrap_or_else(|| ReleaseDetails {
                    version: "1.0.0".to_string(),
                    release_notes: String::new(),
                    artifacts: vec![],
                }))
        }

        fn delete_preview(
            &self,
            project_id: &str,
            release_id: &str,
            _bearer_token: &str,
        ) -> Result<DeleteReleasePreview, ApiClientError> {
            self.delete_preview_requests
                .borrow_mut()
                .push((project_id.to_string(), release_id.to_string()));

            if let Some(err) = &self.delete_preview_fail_with {
                return Err(match err {
                    ApiClientError::Rejected { status, body } => ApiClientError::Rejected {
                        status: *status,
                        body: body.clone(),
                    },
                    ApiClientError::Network(_) => ApiClientError::Rejected {
                        status: 0,
                        body: "simulated network error".to_string(),
                    },
                });
            }

            Ok(self
                .delete_preview_respond_with
                .clone()
                .unwrap_or(DeleteReleasePreview {
                    is_current_candidate: false,
                    next_candidate: None,
                }))
        }

        fn delete_release(
            &self,
            project_id: &str,
            release_id: &str,
            _bearer_token: &str,
        ) -> Result<(), ApiClientError> {
            self.delete_requests
                .borrow_mut()
                .push((project_id.to_string(), release_id.to_string()));

            if let Some(err) = &self.delete_fail_with {
                return Err(match err {
                    ApiClientError::Rejected { status, body } => ApiClientError::Rejected {
                        status: *status,
                        body: body.clone(),
                    },
                    ApiClientError::Network(_) => ApiClientError::Rejected {
                        status: 0,
                        body: "simulated network error".to_string(),
                    },
                });
            }

            Ok(())
        }
    }
}

#[cfg(test)]
mod retry_tests {
    use super::*;

    #[test]
    fn retries_a_retryable_outcome_with_doubling_backoff_up_to_the_attempt_cap() {
        assert_eq!(retry_delay(1, true), Some(Duration::from_secs(1)));
        assert_eq!(retry_delay(2, true), Some(Duration::from_secs(2)));
        assert_eq!(retry_delay(MAX_ATTEMPTS, true), None);
    }

    #[test]
    fn never_retries_a_non_retryable_outcome_regardless_of_attempt() {
        assert_eq!(retry_delay(1, false), None);
    }

    #[test]
    fn classifies_5xx_as_retryable_and_4xx_as_not() {
        assert!(is_retryable_status(
            reqwest::StatusCode::INTERNAL_SERVER_ERROR
        ));
        assert!(is_retryable_status(
            reqwest::StatusCode::SERVICE_UNAVAILABLE
        ));
        assert!(!is_retryable_status(reqwest::StatusCode::BAD_REQUEST));
        assert!(!is_retryable_status(reqwest::StatusCode::UNAUTHORIZED));
        assert!(!is_retryable_status(reqwest::StatusCode::NOT_FOUND));
    }
}

#[cfg(test)]
mod http_retry_tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;

    /// A minimal HTTP/1.1 server: replies to exactly `responses.len()`
    /// connections with each given status in turn, and reports the
    /// `idempotency-key` header it received on each one.
    fn spawn_fake_server(responses: Vec<u16>) -> (String, mpsc::Receiver<Option<String>>) {
        spawn_fake_server_with_headers(responses.into_iter().map(|status| (status, None)).collect())
    }

    fn spawn_fake_server_with_headers(
        responses: Vec<(u16, Option<&'static str>)>,
    ) -> (String, mpsc::Receiver<Option<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();

        std::thread::spawn(move || {
            for (status, retry_after) in responses {
                let (stream, _) = listener.accept().unwrap();
                tx.send(handle_one_request(stream, status, retry_after))
                    .unwrap();
            }
        });

        (format!("http://{addr}"), rx)
    }

    fn handle_one_request(
        stream: TcpStream,
        status: u16,
        retry_after: Option<&str>,
    ) -> Option<String> {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut idempotency_key = None;
        let mut content_length = 0usize;

        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.strip_prefix("idempotency-key: ") {
                idempotency_key = Some(value.to_string());
            }
            if let Some(value) = line.strip_prefix("content-length: ") {
                content_length = value.trim().parse().unwrap_or(0);
            }
        }

        let mut body = vec![0u8; content_length];
        reader.read_exact(&mut body).unwrap();

        let payload = r#"{"id":"rel_1","channelId":"chn","version":"1.0.0","buildNumber":1,"releaseNotes":"","createdAt":"2026-01-01T00:00:00.000Z"}"#;
        let header = retry_after
            .map(|value| format!("Retry-After: {value}\r\n"))
            .unwrap_or_default();
        let response = format!(
            "HTTP/1.1 {status} X\r\n{header}Content-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        );
        (&mut &stream).write_all(response.as_bytes()).unwrap();

        idempotency_key
    }

    fn sample_request() -> CreateReleaseRequest {
        CreateReleaseRequest {
            project_id: "proj_123".to_string(),
            bearer_token: "brl_service_test".to_string(),
            idempotency_key: Some("idem_abc".to_string()),
            payload: CreateReleasePayload {
                channel_id: "chn_stable".to_string(),
                version: "1.0.0".to_string(),
                release_notes: String::new(),
                artifacts: vec![],
            },
        }
    }

    #[test]
    fn retries_a_5xx_and_succeeds_on_the_next_attempt_with_the_same_idempotency_key() {
        let (base_url, rx) = spawn_fake_server(vec![500, 200]);
        let client = HttpReleaseApiClient::new(base_url);

        let release = client.create_release(&sample_request()).unwrap();
        assert_eq!(release.id, "rel_1");

        assert_eq!(rx.recv().unwrap(), Some("idem_abc".to_string()));
        assert_eq!(rx.recv().unwrap(), Some("idem_abc".to_string()));
    }

    #[test]
    fn never_retries_a_4xx() {
        let (base_url, rx) = spawn_fake_server(vec![400]);
        let client = HttpReleaseApiClient::new(base_url);

        let result = client.create_release(&sample_request());
        assert!(matches!(
            result,
            Err(ApiClientError::Rejected { status: 400, .. })
        ));

        assert_eq!(rx.recv().unwrap(), Some("idem_abc".to_string()));
        assert!(rx.recv().is_err(), "a second request was made for a 4xx");
    }

    #[test]
    fn returns_long_retry_hints_without_retrying_early_or_blocking_the_caller() {
        for status in [429, 503] {
            let (base_url, rx) = spawn_fake_server_with_headers(vec![(status, Some("60"))]);
            let client = HttpReleaseApiClient::new(base_url);
            let error = client.create_release(&sample_request()).unwrap_err();

            assert!(
                matches!(&error, ApiClientError::Rejected { status: actual, .. } if *actual == status)
            );
            assert!(error.to_string().contains("Retry after 60 seconds."));
            assert_eq!(rx.recv().unwrap(), Some("idem_abc".to_string()));
            assert!(
                rx.recv().is_err(),
                "a request was retried before the server allowed it"
            );
        }
    }

    #[test]
    fn honors_a_short_server_wait_before_replaying_the_same_release_request() {
        let (base_url, rx) = spawn_fake_server_with_headers(vec![(503, Some("2")), (200, None)]);
        let client = HttpReleaseApiClient::new(base_url);
        let started = std::time::Instant::now();

        assert!(client.create_release(&sample_request()).is_ok());
        assert!(started.elapsed() >= Duration::from_secs(2));
        assert_eq!(rx.recv().unwrap(), Some("idem_abc".to_string()));
        assert_eq!(rx.recv().unwrap(), Some("idem_abc".to_string()));
    }
}
