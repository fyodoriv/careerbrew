//! A fake OpenAI-compatible model and a checkout that routes to it.
use super::common::{copy_tree, repo, with_env, Home, MODEL_SERVERS};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Answers every `POST /v1/chat/completions` with `answer`.
#[allow(dead_code)]
pub fn fake_model(answer: &str) -> u16 {
    fake_reply(serde_json::json!({
        "choices": [{"message": {"role": "assistant", "content": answer}}]
    }))
    .0
}

/// Answers every request with `body`, and counts the requests.
pub fn fake_reply(body: serde_json::Value) -> (u16, Arc<AtomicUsize>) {
    fake_status("200 OK", body)
}

/// `fake_reply` with another status line.
pub fn fake_status(status: &'static str, body: serde_json::Value) -> (u16, Arc<AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    serve(listener, status, body)
}

/// Answers every request on `listener`, and counts the requests.
pub fn serve(
    listener: std::net::TcpListener,
    status: &'static str,
    body: serde_json::Value,
) -> (u16, Arc<AtomicUsize>) {
    let port = listener.local_addr().unwrap().port();
    let body = body.to_string();
    let count = Arc::new(AtomicUsize::new(0));
    let asked = count.clone();
    std::thread::spawn(move || {
        'connection: for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
            let mut seen = Vec::new();
            let mut chunk = [0u8; 4096];
            let mut need = None;
            loop {
                if let Some(need) = need {
                    if seen.len() >= need {
                        break;
                    }
                } else if let Some(end) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&seen[..end]).to_ascii_lowercase();
                    // This fixture only reads a single, fixed-length body.
                    if head
                        .lines()
                        .any(|line| line.starts_with("transfer-encoding:"))
                    {
                        continue 'connection;
                    }
                    let mut lengths = head
                        .lines()
                        .filter_map(|line| line.strip_prefix("content-length:"));
                    let Some(value) = lengths.next().map(str::trim) else {
                        continue 'connection;
                    };
                    if lengths.next().is_some() || !value.bytes().all(|b| b.is_ascii_digit()) {
                        continue 'connection;
                    }
                    let Some(total) = value
                        .parse::<usize>()
                        .ok()
                        .and_then(|n| (end + 4).checked_add(n))
                    else {
                        continue 'connection;
                    };
                    need = Some(total);
                    continue;
                }
                match stream.read(&mut chunk) {
                    // A read interruption is not the end of the POST. Never
                    // count or answer a connection that stopped mid-request.
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Ok(0) | Err(_) => continue 'connection,
                    Ok(n) => seen.extend_from_slice(&chunk[..n]),
                }
            }
            asked.fetch_add(1, Ordering::SeqCst);
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(reply.as_bytes());
            let _ = stream.flush();
        }
    });
    (port, count)
}

/// Points both sides at a synthetic checkout whose `config/models.yaml`
/// has one private local route on `port`: a copy of `config` (and of
/// `src/careerbrew` for a Python side), and links to the rest. It also
/// declares that server, so the case may reach it.
pub fn model_repo(h: &mut Home, port: u16, python: bool) {
    let dir = h._dir.path().join("repo");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    for entry in std::fs::read_dir(repo()).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == "src" || name == "config" {
            continue;
        }
        std::os::unix::fs::symlink(entry.path(), dir.join(&name)).unwrap();
    }
    if python {
        copy_tree(&repo().join("src/careerbrew"), &dir.join("src/careerbrew"));
    }
    copy_tree(&repo().join("config"), &dir.join("config"));
    std::fs::write(
        dir.join("config/models.yaml"),
        format!(
            "routes:\n  - name: local\n    provider: ollama\n    base_url: http://127.0.0.1:{port}/v1\n    model: synthetic:1b\n    private_data: true\n"
        ),
    )
    .unwrap();
    let dir = dir.display().to_string();
    with_env(h, "PYTHONPATH", &format!("{dir}/src"));
    with_env(h, "CAREERBREW_NATIVE_REPO", &dir);
    with_env(h, MODEL_SERVERS, &format!("127.0.0.1:{port}"));
    with_env(h, "NO_PROXY", "*");
    with_env(h, "no_proxy", "*");
}
