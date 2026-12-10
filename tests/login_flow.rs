mod common;

use common::{device_authorization_response, spawn_fake_backend};
use std::process::Command;

fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_barrel"));
    command.env_remove("BARREL_SERVICE_TOKEN");
    command
}

#[test]
fn login_stores_a_session_once_the_backend_approves_it() {
    let (backend, _requests) = spawn_fake_backend(vec![
        device_authorization_response(),
        (
            200,
            r#"{"status":"complete","session":{"id":"sess_e2e"},"key":"brl_session_e2e"}"#,
        ),
    ]);
    let session_file = tempfile::NamedTempFile::new().unwrap();
    std::fs::remove_file(session_file.path()).unwrap();

    let output = command()
        .env("BARREL_API_BASE_URL", &backend)
        .env("BARREL_SESSION_FILE", session_file.path())
        .args(["login", "--output", "json"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["signedIn"], true);
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(session_file.path()).unwrap()).unwrap();
    assert_eq!(stored["id"], "sess_e2e");
    assert_eq!(stored["key"], "brl_session_e2e");
}

#[test]
fn login_fails_without_storing_anything_when_the_backend_denies_it() {
    let (backend, _requests) = spawn_fake_backend(vec![
        device_authorization_response(),
        (200, r#"{"status":"denied"}"#),
    ]);
    let session_file = tempfile::NamedTempFile::new().unwrap();
    std::fs::remove_file(session_file.path()).unwrap();

    let output = command()
        .env("BARREL_API_BASE_URL", &backend)
        .env("BARREL_SESSION_FILE", session_file.path())
        .args(["login", "--output", "json"])
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(!session_file.path().exists());
}

#[test]
fn logout_revokes_the_stored_session_remotely_and_removes_it_locally() {
    let (backend, _requests) = spawn_fake_backend(vec![(200, "{}")]);
    let session_file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        session_file.path(),
        r#"{"id":"sess_existing","key":"brl_session_existing"}"#,
    )
    .unwrap();

    let output = command()
        .env("BARREL_API_BASE_URL", &backend)
        .env("BARREL_SESSION_FILE", session_file.path())
        .args(["logout", "--output", "json"])
        .output()
        .unwrap();

    assert!(output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["signedOut"], true);
    assert_eq!(value["revokedRemotely"], true);
    assert!(!session_file.path().exists());
}

#[test]
fn logout_still_clears_the_local_session_when_the_backend_is_unreachable() {
    let session_file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        session_file.path(),
        r#"{"id":"sess_existing","key":"brl_session_existing"}"#,
    )
    .unwrap();

    let output = command()
        // An unavailable endpoint exercises logout's immediate failure without retries.
        .env("BARREL_API_BASE_URL", "http://127.0.0.1:1")
        .env("BARREL_SESSION_FILE", session_file.path())
        .args(["logout", "--output", "json"])
        .output()
        .unwrap();

    assert!(output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["revokedRemotely"], false);
    assert!(!session_file.path().exists());
}

#[test]
fn release_publish_sends_the_stored_session_not_the_service_token_env_var() {
    let (backend, requests) = spawn_fake_backend(vec![(
        200,
        r#"{"id":"rel_1","channelId":"stable","version":"1.0.0","buildNumber":1,"releaseNotes":"","createdAt":"2026-01-01T00:00:00.000Z"}"#,
    )]);

    let session_file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        session_file.path(),
        r#"{"id":"sess_wins","key":"brl_session_wins"}"#,
    )
    .unwrap();

    let artifact = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(artifact.path(), b"fake artifact bytes").unwrap();

    let output = command()
        .env("BARREL_API_BASE_URL", &backend)
        .env("BARREL_SERVICE_TOKEN", "brl_service_should_not_be_used")
        .env("BARREL_SESSION_FILE", session_file.path())
        .args([
            "release",
            "publish",
            "--artifact",
            artifact.path().to_str().unwrap(),
            "--platform",
            "tauri",
            "--arch",
            "arm64",
            "--format",
            "dmg",
            "--version",
            "1.0.0",
            "--channel",
            "stable",
            "--project-id",
            "proj_123",
            "--url",
            "https://cdn.example.test/App.dmg",
        ])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        requests.recv().unwrap(),
        Some("Bearer brl_session_wins".to_string())
    );
}

#[test]
fn release_publish_uses_service_token_without_a_session_and_does_not_persist_it() {
    for status in [200, 401] {
        let body = if status == 200 {
            r#"{"id":"rel_service","channelId":"stable","version":"1.0.0","buildNumber":1,"releaseNotes":"","createdAt":"2026-01-01T00:00:00.000Z"}"#
        } else {
            r#"{"_tag":"Unauthorized"}"#
        };
        let (backend, requests) = spawn_fake_backend(vec![(status, body)]);
        let directory = tempfile::tempdir().unwrap();
        let session_file = directory.path().join("session.json");
        let artifact = directory.path().join("App.zip");
        std::fs::write(&artifact, b"test artifact").unwrap();

        let output = command()
            .env("BARREL_API_BASE_URL", backend)
            .env("BARREL_SERVICE_TOKEN", "brl_service_automation")
            .env("BARREL_SESSION_FILE", &session_file)
            .args(["release", "publish", "--artifact"])
            .arg(&artifact)
            .args([
                "--platform",
                "electron",
                "--arch",
                "arm64",
                "--format",
                "zip",
                "--version",
                "1.0.0",
                "--channel",
                "stable",
                "--project-id",
                "proj_123",
                "--url",
                "https://cdn.example.test/App.zip",
            ])
            .output()
            .unwrap();

        assert_eq!(
            output.status.code(),
            Some(if status == 200 { 0 } else { 3 })
        );
        assert_eq!(
            requests.recv().unwrap(),
            Some("Bearer brl_service_automation".to_string())
        );
        assert!(!session_file.exists());
        for captured in [&output.stdout, &output.stderr] {
            assert!(!String::from_utf8_lossy(captured).contains("brl_service_automation"));
        }
    }
}
