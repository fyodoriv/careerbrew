//! Synthetic loopback judge for US-66. The story owns this child process.
use careerbrew_voice::http::{Fixture, Reply, Seen};
use serde_json::json;
use std::{
    fs::OpenOptions,
    io::{self, Write},
    path::Path,
};

fn respond(request: &Seen, log: &Path) -> Option<Reply> {
    if request.method != "POST" {
        return None;
    }
    let body = request.body.as_ref()?;
    let prompt = body["messages"].as_array()?.last()?["content"].as_str()?;
    let (kind, content) = if let Some((_, criterion)) = prompt.split_once("Criterion:") {
        let verdict = if criterion.split('\n').next()?.contains("exactly one") {
            "FAIL"
        } else {
            "PASS"
        };
        (
            "judge",
            format!(r#"{{"verdict": "{verdict}", "evidence": "fake judge"}}"#),
        )
    } else {
        ("answer","<think>synthetic plan</think>I would run `careerbrew review` and propose one next step.".to_owned())
    };
    let model = body["model"].as_str().unwrap_or("None");
    if model.contains(['\r', '\n']) {
        return None;
    }
    let mut output = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .ok()?;
    writeln!(output, "{} {kind} {model}", request.path).ok()?;
    let response = json!({"choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":content}}]});
    Some(Reply::Json(200, response.to_string().into_bytes()))
}

fn main() -> io::Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let [port, log] = args.as_slice() else {
        return Err(io::Error::other(
            "usage: fake-judge <port-file> <request-log>",
        ));
    };
    let log = log.clone();
    let server = Fixture::respond(move |req| {
        respond(req, Path::new(&log)).unwrap_or_else(|| Reply::Json(400, b"{}".to_vec()))
    })?;
    let path = Path::new(port);
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    write!(temp, "{}", server.port)?;
    temp.persist(path)?;
    loop {
        std::thread::park();
    }
}
