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

/// Claude Code adds the signed-in account to the model's context, and a labeled
/// answer is public, so a reply with a real-looking address is refused.
pub const ADDRESS_REFUSED: &str = "the answer holds an email address outside example.com, example.org and example.net; it was not shown or saved";

/// Top domains that count when an address is written with spaces or words, so
/// that "look at models.yaml" is not one.
const SPELLED_TLDS: [&str; 14] = [
    "com", "org", "net", "io", "dev", "me", "co", "ai", "edu", "test", "ca", "uk", "de", "ru",
];

pub fn holds_address(text: &str) -> bool {
    let pattern = |p: &str| regex::Regex::new(p).expect("valid pattern");
    let plain = text
        .to_ascii_lowercase()
        .replace("%40", "@")
        .replace("\\@", "@")
        .replace("\\.", ".");
    let plain = pattern(r"\s*[\[(]\s*at\s*[\])]\s*|\s+at\s+").replace_all(&plain, " @ ");
    let plain = pattern(r"\s*[\[(]\s*dot\s*[\])]\s*|\s+dot\s+").replace_all(&plain, " . ");
    let address = pattern(r"[a-z0-9._%+-]+\s*@\s*([a-z0-9-]+(?:\s*\.\s*[a-z0-9-]+)+)");
    let sentence_end = pattern(r"\.\s");
    let found = address.captures_iter(&plain).any(|hit| {
        let (all, raw) = (hit.get(0).expect("match"), hit.get(1).expect("domain"));
        // "a@example.com. Then" ends at the sentence.
        let end = sentence_end
            .find_iter(raw.as_str())
            .map(|m| m.start())
            .find(|at| raw.as_str()[..*at].contains('.'))
            .unwrap_or(raw.len());
        let domain: String = raw.as_str()[..end].split_whitespace().collect();
        let written = &plain[all.start()..raw.start() + end];
        let tld = domain.rsplit('.').next().unwrap_or_default();
        if written.contains(char::is_whitespace) {
            // A web path, as in "at github.com/o/r", is not an address.
            let path = plain[raw.start() + end..].starts_with('/');
            if path || !SPELLED_TLDS.contains(&tld) {
                return false;
            }
        }
        !["example.com", "example.org", "example.net"]
            .iter()
            .any(|ok| domain == *ok || domain.ends_with(&format!(".{ok}")))
    });
    found
}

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
    let mut command = Command::new(&program);
    // A parent agent session passes its own context down in these variables.
    for (name, _) in std::env::vars_os() {
        let name_text = name.to_string_lossy();
        if name_text == "CLAUDECODE"
            || (name_text.starts_with("CLAUDE_CODE_") && name_text != "CLAUDE_CODE_OAUTH_TOKEN")
        {
            command.env_remove(&name);
        }
    }
    let mut child = command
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
    let (text, used) = parse(&body, model)?;
    if holds_address(&text) {
        return Err(Error::llm(ADDRESS_REFUSED));
    }
    Ok((text, used))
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
