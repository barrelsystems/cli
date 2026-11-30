use crate::http_client::{HttpClient, read_error_body};
use serde::Deserialize;

/// Device authorization and Session revocation transport.
pub trait DeviceAuthApiClient {
    fn start(&self) -> Result<DeviceAuthorization, DeviceAuthApiError>;
    fn poll(&self, device_authorization_id: &str) -> Result<PollOutcome, DeviceAuthApiError>;
    fn revoke(&self, session_id: &str, key: &str) -> Result<(), DeviceAuthApiError>;
}

/// `userCode` is what the developer types/sees in the browser; building the
/// actual verification URL from it is the caller's job (the backend's start
/// response carries no ready-made URL).
#[derive(Debug, Clone, Deserialize)]
pub struct DeviceAuthorization {
    #[serde(rename = "deviceAuthorizationId")]
    pub id: String,
    #[serde(rename = "userCode")]
    pub user_code: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollOutcome {
    Pending,
    Complete { session_id: String, key: String },
    Denied,
    Expired,
}

#[derive(Debug, Deserialize)]
struct SessionResponse {
    id: String,
}

#[derive(Debug, Deserialize)]
struct PollResponse {
    status: String,
    session: Option<SessionResponse>,
    key: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum DeviceAuthApiError {
    #[error("network error during sign-in: {0}")]
    Network(#[from] reqwest::Error),
    #[error("sign-in request rejected ({status}): {body}")]
    Rejected { status: u16, body: String },
    #[error("sign-in server returned an unrecognized status {0:?}")]
    UnrecognizedStatus(String),
}

pub struct HttpDeviceAuthApiClient {
    http: HttpClient,
}

impl HttpDeviceAuthApiClient {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            http: HttpClient::new(base_url),
        }
    }
}

impl DeviceAuthApiClient for HttpDeviceAuthApiClient {
    fn start(&self) -> Result<DeviceAuthorization, DeviceAuthApiError> {
        let response = self
            .http
            .inner
            .post(self.http.url("/device/authorize"))
            .send()?;
        handle_json(response)
    }

    fn poll(&self, device_authorization_id: &str) -> Result<PollOutcome, DeviceAuthApiError> {
        let response = self
            .http
            .inner
            .get(
                self.http
                    .url(&format!("/device/authorize/{device_authorization_id}/poll")),
            )
            .send()?;
        let parsed: PollResponse = handle_json(response)?;

        match parsed.status.as_str() {
            "pending" => Ok(PollOutcome::Pending),
            "complete" => match (parsed.session, parsed.key) {
                (Some(session), Some(key)) => Ok(PollOutcome::Complete {
                    session_id: session.id,
                    key,
                }),
                _ => Err(DeviceAuthApiError::UnrecognizedStatus(
                    "complete".to_string(),
                )),
            },
            "denied" => Ok(PollOutcome::Denied),
            "expired" => Ok(PollOutcome::Expired),
            other => Err(DeviceAuthApiError::UnrecognizedStatus(other.to_string())),
        }
    }

    fn revoke(&self, session_id: &str, key: &str) -> Result<(), DeviceAuthApiError> {
        let response = self
            .http
            .inner
            .post(
                self.http
                    .url(&format!("/account/sessions/{session_id}/revoke")),
            )
            .header("Authorization", format!("Bearer {key}"))
            .send()?;

        if response.status().is_success() {
            Ok(())
        } else {
            let (status, body) = read_error_body(response);
            Err(DeviceAuthApiError::Rejected { status, body })
        }
    }
}

fn handle_json<T>(response: reqwest::blocking::Response) -> Result<T, DeviceAuthApiError>
where
    T: serde::de::DeserializeOwned,
{
    if response.status().is_success() {
        Ok(response.json()?)
    } else {
        let (status, body) = read_error_body(response);
        Err(DeviceAuthApiError::Rejected { status, body })
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::cell::RefCell;

    /// Scripts a fixed sequence of poll outcomes so login-loop tests can
    /// assert on exactly how many polls happened without a real clock.
    #[derive(Default)]
    pub struct FakeDeviceAuthApiClient {
        pub start_result: Option<DeviceAuthorization>,
        pub poll_sequence: RefCell<Vec<PollOutcome>>,
        /// `(session_id, key)` pairs, one per `revoke` call, in order.
        pub revoked_with: RefCell<Vec<(String, String)>>,
        pub revoke_fails: bool,
    }

    impl DeviceAuthApiClient for FakeDeviceAuthApiClient {
        fn start(&self) -> Result<DeviceAuthorization, DeviceAuthApiError> {
            Ok(self.start_result.clone().unwrap_or(DeviceAuthorization {
                id: "da_fake".to_string(),
                user_code: "FAKE".to_string(),
            }))
        }

        fn poll(&self, _device_authorization_id: &str) -> Result<PollOutcome, DeviceAuthApiError> {
            let mut sequence = self.poll_sequence.borrow_mut();
            if sequence.is_empty() {
                return Ok(PollOutcome::Pending);
            }

            Ok(sequence.remove(0))
        }

        fn revoke(&self, session_id: &str, key: &str) -> Result<(), DeviceAuthApiError> {
            self.revoked_with
                .borrow_mut()
                .push((session_id.to_string(), key.to_string()));
            if self.revoke_fails {
                return Err(DeviceAuthApiError::Rejected {
                    status: 500,
                    body: "simulated failure".to_string(),
                });
            }

            Ok(())
        }
    }
}
