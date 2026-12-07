use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

const PROJECT: &str = "01234567-89ab-7def-8123-456789abcdef";
const RELEASE: &str = "01234567-89ab-7def-8123-456789abcdee";

struct Request {
    line: String,
    headers: String,
    body: Value,
}

fn backend(responses: Vec<(u16, Value)>) -> (String, Receiver<Request>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();

    std::thread::spawn(move || {
        for (status, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut headers = String::new();
            let mut length = 0;

            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();

                if header == "\r\n" {
                    break;
                }

                if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }

                headers.push_str(&header);
            }

            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).unwrap();
            let request = Request {
                line,
                headers,
                body: if bytes.is_empty() {
                    Value::Null
                } else {
                    serde_json::from_slice(&bytes).unwrap()
                },
            };
            let body = body.to_string();
            write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            tx.send(request).unwrap();
        }
    });

    (address, rx)
}

fn command(directory: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_barrel"));
    command
        .current_dir(directory)
        .env("BARREL_SERVICE_TOKEN", "brl_service_test")
        .env("BARREL_SESSION_FILE", directory.join("session.json"))
        .env("BARREL_NO_UPDATE_CHECK", "1");
    command
}

fn artifacts() -> Value {
    json!([
        {"path":"arm64.zip","url":"https://example.com/arm64.zip","platform":"electron","architecture":"arm64","format":"zip"},
        {"path":"x64.zip","url":"https://example.com/x64.zip","platform":"electron","architecture":"x64","format":"zip"}
    ])
}

fn fixture() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("arm64.zip"), b"arm build").unwrap();
    std::fs::write(directory.path().join("x64.zip"), b"x64 build").unwrap();
    directory
}

#[test]
fn file_and_stdin_modes_prepare_the_same_multi_artifact_payload() {
    let directory = fixture();
    std::fs::create_dir(directory.path().join("metadata")).unwrap();
    let mut input = artifacts();

    for artifact in input.as_array_mut().unwrap() {
        artifact["path"] = json!(format!("../{}", artifact["path"].as_str().unwrap()));
    }

    std::fs::write(
        directory.path().join("metadata/artifacts.json"),
        input.to_string(),
    )
    .unwrap();
    std::fs::write(
        directory.path().join("notes.md"),
        "# Fixes\nMulti-platform update",
    )
    .unwrap();

    let arguments = [
        "release",
        "create",
        "--version",
        "1.2.3",
        "--channel",
        "stable",
        "--project-id",
        PROJECT,
        "--ramp",
        "25",
        "--release-notes-file",
        "notes.md",
        "--dry-run",
        "--output",
        "json",
    ];
    let file = command(directory.path())
        .args(arguments)
        .args(["--artifacts", "metadata/artifacts.json"])
        .output()
        .unwrap();
    assert!(
        file.status.success(),
        "{}",
        String::from_utf8_lossy(&file.stderr)
    );
    let mut process = command(directory.path())
        .args(arguments)
        .args(["--artifacts", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    process
        .stdin
        .take()
        .unwrap()
        .write_all(artifacts().to_string().as_bytes())
        .unwrap();
    let stdin = process.wait_with_output().unwrap();
    assert!(
        stdin.status.success(),
        "{}",
        String::from_utf8_lossy(&stdin.stderr)
    );
    let value: Value = serde_json::from_slice(&file.stdout).unwrap();
    assert_eq!(
        value,
        serde_json::from_slice::<Value>(&stdin.stdout).unwrap()
    );
    assert_eq!(value["payload"]["rampPercentage"], 25);
    assert_eq!(
        value["payload"]["releaseNotes"],
        "# Fixes\nMulti-platform update"
    );
    assert_eq!(value["payload"]["artifacts"].as_array().unwrap().len(), 2);
    assert_ne!(
        value["payload"]["artifacts"][0]["integrity"]["value"],
        value["payload"]["artifacts"][1]["integrity"]["value"]
    );
    assert!(!String::from_utf8_lossy(&stdin.stdout).contains("brl_service_test"));
}

#[test]
fn registers_all_artifacts_in_one_request_with_service_token_or_local_session() {
    for local in [false, true] {
        let directory = fixture();
        std::fs::write(
            directory.path().join("artifacts.json"),
            artifacts().to_string(),
        )
        .unwrap();

        if local {
            std::fs::write(
                directory.path().join("session.json"),
                json!({"id":"session","key":"brl_session_local"}).to_string(),
            )
            .unwrap();
        }

        let (url, requests) = backend(vec![(
            200,
            json!({"id":RELEASE,"channelId":"stable","version":"1.2.3","releaseNotes":"","createdAt":"2026-12-07T00:00:00Z"}),
        )]);
        let output = command(directory.path())
            .env("BARREL_API_BASE_URL", url)
            .args([
                "release",
                "create",
                "--version",
                "1.2.3",
                "--channel",
                "stable",
                "--project-id",
                PROJECT,
                "--artifacts",
                "artifacts.json",
                "--ramp",
                "0",
                "--idempotency-key",
                "registration-key",
                "--output",
                "json",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let request = requests.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            request
                .line
                .starts_with(&format!("POST /projects/{PROJECT}/releases "))
        );
        assert!(request.headers.contains(if local {
            "Bearer brl_session_local"
        } else {
            "Bearer brl_service_test"
        }));
        assert!(request.headers.contains("registration-key"));
        assert_eq!(request.body["artifacts"].as_array().unwrap().len(), 2);
        assert_eq!(request.body["rampPercentage"], 0);
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap()["id"],
            RELEASE
        );
    }
}

#[test]
fn rejects_invalid_artifact_inputs_before_contacting_the_api() {
    let directory = fixture();
    let mut duplicate = artifacts();
    duplicate[1]["architecture"] = json!("arm64");
    let mut missing = artifacts();
    missing[1]["path"] = json!("missing.zip");
    let mut invalid_url = artifacts();
    invalid_url[0]["url"] = json!("file:///local");

    let mut unknown = artifacts();
    unknown[0]["arch"] = json!("typo");

    for input in [json!([]), duplicate, missing, invalid_url, unknown] {
        std::fs::write(directory.path().join("artifacts.json"), input.to_string()).unwrap();
        let output = command(directory.path())
            .env("BARREL_API_BASE_URL", "http://127.0.0.1:1")
            .args([
                "release",
                "create",
                "--version",
                "1.2.3",
                "--channel",
                "stable",
                "--project-id",
                PROJECT,
                "--artifacts",
                "artifacts.json",
            ])
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    for extra in [
        vec!["--artifact", "arm64.zip"],
        vec!["--ramp", "101"],
        vec!["--ramp", "1.5"],
    ] {
        let output = command(directory.path())
            .args([
                "release",
                "create",
                "--version",
                "1.2.3",
                "--artifacts",
                "artifacts.json",
            ])
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
    }
}

#[test]
fn controls_read_once_and_send_version_guarded_changes_without_prompts() {
    for action in ["ramp", "hold", "lift"] {
        let directory = tempfile::tempdir().unwrap();

        if action == "lift" {
            std::fs::write(
                directory.path().join("session.json"),
                json!({"id":"session","key":"brl_session_local"}).to_string(),
            )
            .unwrap();
        }

        let (url, requests) = backend(vec![
            (
                200,
                json!({"version":4,"rampPercentage":25,"heldAt":null,"heldReason":null}),
            ),
            (200, json!({"version":5,"rampPercentage":50})),
        ]);
        let mut cmd = command(directory.path());
        cmd.env("BARREL_API_BASE_URL", url).args([
            "release",
            action,
            RELEASE,
            "--project-id",
            PROJECT,
            "--output",
            "json",
            "--idempotency-key",
            "control-key",
        ]);

        if action == "ramp" {
            cmd.args(["--percentage", "50"]);
        }

        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let read = requests.recv_timeout(Duration::from_secs(5)).unwrap();
        let write = requests.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(read.line.starts_with("GET "));
        assert!(write.line.starts_with(&format!(
            "POST /projects/{PROJECT}/releases/{RELEASE}/{action} "
        )));
        assert_eq!(write.body["expectedVersion"], 4);
        assert!(write.headers.contains("control-key"));
        assert!(write.headers.contains(if action == "lift" {
            "Bearer brl_session_local"
        } else {
            "Bearer brl_service_test"
        }));
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap()["version"],
            5
        );

        if action == "ramp" {
            assert_eq!(write.body["rampPercentage"], 50);
        }

        if action == "hold" {
            assert!(write.body.get("reason").is_none());
        }
    }
}

#[test]
fn explicit_version_skips_read_and_conflicts_are_not_retried() {
    let directory = tempfile::tempdir().unwrap();
    let (url, requests) = backend(vec![(409, json!({"message":"Configuration changed"}))]);
    let output = command(directory.path())
        .env("BARREL_API_BASE_URL", url)
        .args([
            "release",
            "ramp",
            RELEASE,
            "--project-id",
            PROJECT,
            "--percentage",
            "50",
            "--expected-version",
            "7",
            "--output",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
    let request = requests.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(request.body["expectedVersion"], 7);
    assert!(request.line.starts_with("POST "));

    let dry = command(directory.path())
        .env("BARREL_API_BASE_URL", "http://127.0.0.1:1")
        .args([
            "release",
            "hold",
            RELEASE,
            "--project-id",
            PROJECT,
            "--expected-version",
            "7",
            "--reason",
            "Investigating",
            "--dry-run",
            "--output",
            "json",
        ])
        .output()
        .unwrap();
    assert!(dry.status.success());
    let preview: Value = serde_json::from_slice(&dry.stdout).unwrap();
    assert_eq!(preview["payload"]["reason"], "Investigating");
    assert_eq!(preview["dryRun"], true);
}
