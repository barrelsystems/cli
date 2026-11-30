mod common;

use common::{device_authorization_response, spawn_fake_backend};
use std::process::Command;

fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_barrel"));
    command.env_remove("BARREL_SERVICE_TOKEN");
    command
}

fn login_command(backend: &str, session_file: &std::path::Path) -> Command {
    let mut command = command();
    command
        .env("BARREL_API_BASE_URL", backend)
        .env("BARREL_SESSION_FILE", session_file)
        .arg("login");
    command
}

#[test]
fn login_json_is_one_document_reporting_signed_in() {
    let (backend, _requests) = spawn_fake_backend(vec![
        device_authorization_response(),
        (
            200,
            r#"{"status":"complete","session":{"id":"sess_json"},"key":"brl_session_json"}"#,
        ),
    ]);
    let session_file = tempfile::NamedTempFile::new().unwrap();

    let output = login_command(&backend, session_file.path())
        .args(["--output", "json"])
        .output()
        .unwrap();

    assert!(output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["signedIn"], true);
}

#[test]
fn piped_login_is_honest_plain_text_without_terminal_controls() {
    let (backend, _requests) = spawn_fake_backend(vec![
        device_authorization_response(),
        (
            200,
            r#"{"status":"complete","session":{"id":"sess_text"},"key":"brl_session_text"}"#,
        ),
    ]);
    let session_file = tempfile::NamedTempFile::new().unwrap();

    let output = login_command(&backend, session_file.path())
        .output()
        .unwrap();

    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Signed in"));
    assert!(!text.contains('\u{1b}'));
}

#[test]
fn quickstart_json_is_machine_readable() {
    let output = command().args(["--output", "json"]).output().unwrap();
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["name"], "barrel");
    assert!(output.stderr.is_empty());
}

#[test]
fn no_color_applies_to_help_even_with_a_forced_color_environment() {
    let output = command()
        .env("CLICOLOR_FORCE", "1")
        .args(["--no-color", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(!output.stdout.contains(&0x1b));
}
