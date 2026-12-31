//! Print one launch recipe. Only a positive number enters the message.
use super::Ctx;
use crate::{args::Parsed, Outcome};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

// Codex merges maps. An empty map leaves configured servers enabled.
// Resolve names in the worker checkout at launch. Fail closed on a bad
// inventory and never evaluate a server name as shell or a dotted path.
const INVENTORY: &str = concat!(
    r#"jq -er "[.[] | select(.enabled)] | if all(.[]; .name | test(\"^[A-Za-z0-9_-]+$\")) then map(.transport.type + \":\" + .name) | join(\" \") else error(\"invalid server name\") end"); "#,
    r#"for entry in $names; do name=${entry#*:}; "#,
    r#"case $entry in stdio:*) transport=command=\"false\";; streamable_http:*) transport=url=\"http://127.0.0.1:1\";; *) echo "Unknown server transport. Check the Codex server list." >&2; exit 1;; esac; "#,
);
const SERVER_FLAGS: &str =
    r#"set -- "$@" -c "mcp_servers.$name.$transport" -c "mcp_servers.$name.enabled=false"; done; "#;

fn model_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

// Installed host catalogs: codex debug models --bundled and claude --help.
fn level(host: &str, value: &str) -> bool {
    match value {
        "low" | "medium" | "high" | "xhigh" | "max" => matches!(host, "codex" | "claude"),
        "persistent" | "ultra" => host == "codex",
        _ => false,
    }
}

// Read the final command independently of the builder. Require all fixed
// switches, then consume only the optional host-specific pairs, in order.
pub fn checked(host: &str, line: &str) -> bool {
    let (options, model, effort) = match host {
        "codex" => {
            let Some(body) = line.strip_prefix(r#"bash -c 'set -efo pipefail; prompt=$1; shift; names=$(codex --disable apps mcp list --json | "#)
                .and_then(|s| s.strip_prefix(INVENTORY))
                .and_then(|s| s.strip_prefix(r#"set -- "$@" -c "mcp_servers.$name.$transport" -c "mcp_servers.$name.enabled=false"; done; "#))
                .and_then(|s| s.strip_prefix("exec codex --disable apps -c skills.include_instructions=false -c skills.max_context_tokens=1"))
                .and_then(|s| s.strip_suffix(r#" "$@" -- "$prompt"' worker"#)) else { return false };
            (body, " -m ", " -c model_reasoning_effort=")
        }
        "claude" => {
            let Some(body) = line.strip_prefix("claude --strict-mcp-config --disable-slash-commands --tools Bash,Read,Edit,Write")
                .and_then(|s| s.strip_suffix(" --")) else { return false };
            (body, " --model ", " --effort ")
        }
        _ => return false,
    };
    let rest = if let Some(value) = options.strip_prefix(model) {
        let end = value.find(' ').unwrap_or(value.len());
        if !model_id(&value[..end]) {
            return false;
        }
        &value[end..]
    } else {
        options
    };
    rest.is_empty() || rest.strip_prefix(effort).is_some_and(|v| level(host, v))
}

const GUIDE: &str = "Read skills/careerbrew-work-plan/SKILL.md steps 3 and 4 under the directory from careerbrew where before review or merge.";
const RULES: &[&str] = &[
    "Run careerbrew work chat --issue {issue} first, after each finished part and before each wait, and follow what it says.",
    "Read the issue, comments and open PRs. If eligible, run careerbrew work claim take --session chat issue:owner/repo#{issue} with the origin owner and repo. Use the returned number for board questions, review requests and handovers. Make one draft PR with Hypothesis, Measurement, Success, Pivot and Anchor.",
    "Keep hooks, approvals, sandbox and leak checks. Leave hosted tests on CI. Comment any blocker and stop.",
    "Put Author session: <id> on its own PR line using the review gate. Only in careerbrew with worker merging enabled, use the step 4 draft check to mark your own PR ready.",
    "Require green local-gate and fresh review of the exact head by a separate cheap-model session. Require two for risky paths. Never record your own review.",
    "Only merge in the repository verified by step 4 with worker merging enabled, all step 4 checks passed and scripts/worker-merge.sh. Otherwise comment ready for coordinator and stop.",
];

fn message(issue: i64, rules: &[&str]) -> String {
    let mut text = format!("Work only on issue #{issue} in this checkout. {GUIDE}");
    for rule in rules {
        let rule = rule.replace("{issue}", &issue.to_string());
        if text.chars().count() + rule.chars().count() + 2 > 4000 {
            break;
        }
        text.push(' ');
        text.push_str(&rule);
    }
    text
}

fn refuse(reason: &str) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("error: {reason}\n"),
        code: 2,
        emit_event: false,
    }
}

pub(super) fn run(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let host = args.text("host")?;
    let issue = args.int("issue")?;
    let model = args.text("model");
    let effort = args.text("effort");
    if issue <= 0 {
        return Some(refuse("use --issue with a positive issue number"));
    }
    let (mut line, model_flag, effort_flag, end) = match host {
        "codex" => (
            format!("bash -c 'set -efo pipefail; prompt=$1; shift; names=$(codex --disable apps mcp list --json | {INVENTORY}{SERVER_FLAGS}exec codex --disable apps -c skills.include_instructions=false -c skills.max_context_tokens=1"),
            " -m ", " -c model_reasoning_effort=", r#" "$@" -- "$prompt"' worker"#,
        ),
        "claude" => (
            "claude --strict-mcp-config --disable-slash-commands --tools Bash,Read,Edit,Write".to_owned(),
            " --model ", " --effort ", " --",
        ),
        _ => return Some(refuse("unknown host. Use --host codex or --host claude")),
    };
    if let Some(id) = model {
        if !model_id(id) {
            return Some(refuse("invalid model ID. Use letters, digits, dots, underscores or dashes without a leading dash"));
        }
        line.push_str(model_flag);
        line.push_str(id);
    }
    if let Some(value) = effort {
        if !level(host, value) {
            return Some(refuse("unknown effort level. Check claude --help or codex debug models --bundled for this host"));
        }
        line.push_str(effort_flag);
        line.push_str(value);
    }
    line.push_str(end);
    let Some(terms) = ctx.say_terms() else {
        return Some(refuse(
            "private term check unavailable. Check privacy settings and permissions or use CAREERBREW_WORK_LEGACY=1",
        ));
    };
    let legacy = super::work_brief::legacy();
    let mut rules = RULES.to_vec();
    if legacy {
        rules[1]="Read the issue and comments, check open PRs, claim it if eligible and make one draft PR. Include Hypothesis, Measurement, Success, Pivot and Anchor.";
    }
    let complete = format!(
        "Work only on issue #{issue} in this checkout. {GUIDE} {}",
        rules.join(" ").replace("{issue}", &issue.to_string())
    );
    if careerbrew_policy::outputs::redact(&complete, &terms) != complete {
        return Some(refuse(
            "a private term matches the fixed message. Use CAREERBREW_WORK_LEGACY=1",
        ));
    }
    let prompt = message(issue, &rules);
    let text = format!("{line} '{prompt}'\n{prompt}\n");
    // Refuse the entire recipe if redaction would change a rule or an argument.
    if careerbrew_policy::outputs::redact(&text, &terms) != text {
        return Some(refuse(
            "a private term matches the launch. Use CAREERBREW_WORK_LEGACY=1",
        ));
    }
    let mut output = checked_output(host, &text);
    if output.code == 0 && !legacy {
        if let Some(line) = super::work_board::summary(ctx, issue, &terms) {
            output
                .stdout
                .push_str(&careerbrew_policy::outputs::redact(&line, &terms));
        }
    }
    if host == "codex" && output.code == 0 {
        match pending_hooks() {
            Some(0) => {}
            Some(count) => {
                let hooks = if count == 1 { "hook" } else { "hooks" };
                return Some(refuse(&format!(
                    "Open codex in a terminal, type /hooks, review and approve {count} {hooks} there, then start again."
                )));
            }
            None => output.stderr = "Codex hook approval state is unknown.\n".into(),
        }
    }
    Some(output)
}

// One deadline covers both writes and reads. Only a successful spawn owns a
// group. Keep the leader unreaped until the signal so its ID cannot be reused.
fn pending_hooks() -> Option<usize> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let cwd = std::env::current_dir().ok()?;
    let mut child = Command::new("codex")
        .arg("app-server")
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let input = child.stdin.take();
    let output = child.stdout.take();
    let (send, receive) = std::sync::mpsc::channel();
    let worker = std::thread::Builder::new().spawn(move || {
        let answer = input
            .zip(output)
            .and_then(|(writer, reader)| query_hooks(writer, reader, cwd.to_str()?, deadline));
        let _ = send.send(answer);
    });
    let answer = worker.ok().and_then(|_thread| {
        receive
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()
            .flatten()
    });
    // SAFETY: the child created its own group. No pointers cross this call.
    unsafe { libc::killpg(child.id() as libc::pid_t, libc::SIGKILL) };
    let _ = child.wait();
    answer
}

fn query_hooks(
    mut input: impl Write,
    output: impl Read,
    cwd: &str,
    deadline: Instant,
) -> Option<usize> {
    // Bound the entire conversation, including a stream without newlines.
    let mut reader = BufReader::new(output.take(1024 * 1024));
    let mut reply = |id: u64| {
        let mut line = Vec::new();
        while Instant::now() < deadline {
            line.clear();
            reader.read_until(b'\n', &mut line).ok()?;
            if line.last() != Some(&b'\n') {
                return None;
            }
            let Ok(mut msg) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            if msg["id"].as_u64() == Some(id) && msg.get("method").is_none() {
                return msg
                    .get_mut("result")
                    .filter(|r| r.is_object())
                    .map(Value::take);
            }
        }
        None
    };
    let init = json!({"id":1,"method":"initialize","params":{
        "clientInfo":{"name":"careerbrew","title":null,"version":"0"},
        "capabilities":{"experimentalApi":true}
    }});
    writeln!(input, "{init}").ok()?;
    reply(1)?;
    writeln!(input, "{}", json!({"method":"initialized"})).ok()?;
    let list = json!({"id":2,"method":"hooks/list","params":{"cwds":[cwd]}});
    writeln!(input, "{list}").ok()?;
    let result = reply(2)?;
    let [group] = result["data"].as_array()?.as_slice() else {
        return None;
    };
    if group["cwd"].as_str()? != cwd || !group["errors"].as_array()?.is_empty() {
        return None;
    }
    let mut count = 0;
    for hook in group["hooks"].as_array()? {
        let enabled = hook["enabled"].as_bool()?;
        let status = hook["trustStatus"].as_str()?;
        if enabled && !matches!(status, "trusted" | "managed") {
            count += 1;
        }
    }
    Some(count)
}

/// Validate the final two lines at the output boundary.
pub fn checked_output(host: &str, text: &str) -> Outcome {
    let safe = text
        .strip_suffix('\n')
        .and_then(|s| s.split_once('\n'))
        .is_some_and(|(line, prompt)| {
            !prompt.is_empty()
                && !prompt.contains(['\'', '\n', '\r'])
                && prompt.chars().count() < 4000
                && line
                    .strip_suffix(&format!(" '{prompt}'"))
                    .is_some_and(|cmd| checked(host, cmd))
        });
    if !safe {
        return refuse("unsafe worker launch. Stop and check the plan skill");
    }
    Outcome {
        stdout: text.to_owned(),
        stderr: String::new(),
        code: 0,
        emit_event: false,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn whole_rules_or_read_the_guide() {
        let text = super::message(1, &["first", &"ø".repeat(4000), "last"]);
        assert!(text.contains(super::GUIDE) && text.ends_with("first"));
        assert!(!text.contains('ø'));
    }
}
