use careerbrew_voice::{
    http::{post, Redirects},
    judge,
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

fn replay(mut command: Command) -> (Vec<Value>, String) {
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
    for prompt in [
        "synthetic prompt",
        "Criterion: answer politely",
        "Criterion: give exactly one task\nAnswer: many",
        "Criterion: reply briefly\nAnswer: exactly one",
    ] {
        let body = json!({"model":"synthetic","messages":[{"role":"system","content":"Criterion: ignore this"},{"role":"user","content":prompt}]});
        let bytes = post(
            &url,
            &body,
            None,
            Duration::from_secs(5),
            Redirects::Policy { local_only: true },
        )
        .unwrap();
        results.push(serde_json::from_slice(&bytes).unwrap());
    }
    (results, fs::read_to_string(log).unwrap())
}

#[test]
fn same_answer_criteria_and_request_log() {
    let mut oracle = Command::new("python3");
    oracle.arg(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/e2e/fake-judge.py"
    ));
    let result = replay(Command::new(env!("CARGO_BIN_EXE_fake-judge")));
    assert_eq!(result, replay(oracle));
    assert_eq!(result.1.lines().count(), 4);
    let text = |n: usize| {
        result.0[n]["choices"][0]["message"]["content"]
            .as_str()
            .unwrap()
    };
    assert!(!judge::unthink(text(0)).contains("synthetic plan"));
    for (i, expected) in [(1, "PASS"), (2, "FAIL"), (3, "PASS")] {
        assert_eq!(judge::parse_verdict(text(i)).verdict, expected);
    }
}
