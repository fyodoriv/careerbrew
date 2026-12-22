//! Answers from the coding agent that runs the skills: `claude -p`, with the
//! case's skill as its system prompt. `--safe-mode` and an empty folder keep
//! the person's own instructions out of the answer, which a label makes public.

use crate::judge::TIMEOUT_S;
use crate::{Error, Result};
use serde_json::Value;
use std::io::{Read, Seek, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const PROVIDER: &str = "claude-code";

/// The reply text and the model id the agent reports.
pub fn answer(model: &str, system: &str, input: &str) -> Result<(String, String)> {
    let program = std::env::var("EVALS_CLAUDE")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "claude".into());
    let folder = tempfile::tempdir()?;
    let mut prompt = tempfile::tempfile()?;
    prompt.write_all(input.as_bytes())?;
    prompt.rewind()?;
    let mut reply = tempfile::tempfile()?;
    let mut child = Command::new(&program)
        .args(["-p", "--safe-mode", "--tools", "", "--strict-mcp-config"])
        .args(["--no-session-persistence", "--output-format", "json"])
        .args(["--model", model, "--system-prompt", system])
        .current_dir(folder.path())
        .stdin(Stdio::from(prompt))
        .stdout(Stdio::from(reply.try_clone()?))
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| {
            Error::llm(format!(
                "host answers: could not start `{program}`. Fix: install Claude Code and sign in"
            ))
        })?;
    let deadline = Instant::now() + Duration::from_secs(TIMEOUT_S);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::llm(format!(
                "host answers: no reply within {TIMEOUT_S} s"
            )));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let mut body = String::new();
    reply.rewind()?;
    reply.read_to_string(&mut body)?;
    if !status.success() {
        return Err(Error::llm(format!(
            "host answers: `{program}` failed. Fix: run `claude -p hello` and sign in if it asks"
        )));
    }
    parse(&body, model)
}

/// Only a finished, error-free result counts.
pub fn parse(body: &str, alias: &str) -> Result<(String, String)> {
    let value: Value = serde_json::from_str(body.trim())
        .map_err(|_| Error::llm("host answers: the reply is not JSON"))?;
    let complete = value["is_error"] == false
        && value["subtype"] == "success"
        && value["stop_reason"]
            .as_str()
            .is_none_or(|r| r == "end_turn");
    let Some(text) = value["result"].as_str().filter(|_| complete) else {
        return Err(Error::llm(
            "host answers: the reply is incomplete or an error",
        ));
    };
    let used = value["modelUsage"]
        .as_object()
        .and_then(|m| m.keys().find(|k| k.contains(alias)).cloned());
    Ok((text.to_owned(), used.unwrap_or_else(|| alias.to_owned())))
}
