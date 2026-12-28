use careerbrew_voice::{
    http::{post, Redirects},
    judge,
    models::TransportError,
};
use serde_json::{json, Value};
use std::{
    fs,
    process::{Child, Command},
    time::{Duration, Instant},
};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn same_answer_criteria_and_request_log() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fake-judge"));
    let folder = tempfile::tempdir().unwrap();
    let port = folder.path().join("port");
    let log = folder.path().join("requests");
    let mut server = Server(command.arg(&port).arg(&log).spawn().unwrap());
    let start = Instant::now();
    while !port.exists() {
        assert!(server.0.try_wait().unwrap().is_none());
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
    }
    let port: u16 = fs::read_to_string(port).unwrap().parse().unwrap();
    let url = format!("http://127.0.0.1:{port}/v1/chat/completions");
    let mut results = Vec::new();
    let send = |body: &Value| {
        post(
            &url,
            body,
            None,
            Duration::from_secs(5),
            Redirects::Policy { local_only: true },
        )
    };
    for prompt in [
        "synthetic prompt",
        "Criterion: answer politely",
        "Criterion: give exactly one task\nAnswer: many",
        "Criterion: reply briefly\nAnswer: exactly one",
    ] {
        let body = json!({"model":"synthetic","messages":[{"role":"system","content":"Criterion: ignore this"},{"role":"user","content":prompt}]});
        results.push(serde_json::from_slice::<Value>(&send(&body).unwrap()).unwrap());
    }
    // Pin the original US-66 Python fixture's responses and log, including spacing.
    let expected = [
        "<think>synthetic plan</think>I would run `careerbrew review` and propose one next step.",
        r#"{"verdict": "PASS", "evidence": "fake judge"}"#,
        r#"{"verdict": "FAIL", "evidence": "fake judge"}"#,
        r#"{"verdict": "PASS", "evidence": "fake judge"}"#,
    ].map(|content| json!({"choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":content}}]}));
    assert_eq!(results, expected);
    assert_eq!(
        fs::read_to_string(&log).unwrap(),
        concat!(
            "/v1/chat/completions answer synthetic\n",
            "/v1/chat/completions judge synthetic\n",
            "/v1/chat/completions judge synthetic\n",
            "/v1/chat/completions judge synthetic\n",
        )
    );
    let text = |n: usize| {
        results[n]["choices"][0]["message"]["content"]
            .as_str()
            .unwrap()
    };
    assert!(!judge::unthink(text(0)).contains("synthetic plan"));
    for (i, expected) in [(1, "PASS"), (2, "FAIL"), (3, "PASS")] {
        assert_eq!(judge::parse_verdict(text(i)).unwrap().verdict, expected);
    }

    let mut body = json!({"messages":[{"role":"user","content":"synthetic prompt"}]});
    assert_eq!(
        serde_json::from_slice::<Value>(&send(&body).unwrap()).unwrap(),
        expected[0]
    );
    let valid = fs::read_to_string(&log).unwrap();
    assert!(valid.ends_with("/v1/chat/completions answer None\n"));
    body["model"] = json!("synthetic\nextra line");
    assert!(matches!(send(&body), Err(TransportError::Http(400, _))));
    assert_eq!(fs::read_to_string(log).unwrap(), valid);
}
