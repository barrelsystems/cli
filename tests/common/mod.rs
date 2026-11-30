use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};

// Local fake backend for command-level authentication tests.
pub fn spawn_fake_backend(
    responses: Vec<(u16, &'static str)>,
) -> (String, Receiver<Option<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = mpsc::channel();

    std::thread::spawn(move || {
        for (status, body) in responses {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let authorization = consume_request(&stream);
            respond(stream, status, body);
            let _ = tx.send(authorization);
        }
    });

    (format!("http://{addr}"), rx)
}

fn respond(stream: TcpStream, status: u16, body: &str) {
    let response = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = (&mut &stream).write_all(response.as_bytes());
}

fn consume_request(stream: &TcpStream) -> Option<String> {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut content_length = 0usize;
    let mut authorization = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return authorization;
        }

        let line = line.trim_end();
        if line.is_empty() {
            break;
        }

        let lower = line.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("content-length: ") {
            content_length = value.trim().parse().unwrap_or(0);
        }

        if let Some(value) = lower.strip_prefix("authorization: ") {
            authorization = Some(line[line.len() - value.len()..].to_string());
        }
    }

    let mut body = vec![0u8; content_length];
    let _ = reader.read_exact(&mut body);
    authorization
}

/// The JSON body `POST /device/authorize` returns, identical across tests
/// since none of them assert on the device-authorization id itself.
pub fn device_authorization_response() -> (u16, &'static str) {
    (
        200,
        r#"{"deviceAuthorizationId":"da_test","userCode":"TEST"}"#,
    )
}
