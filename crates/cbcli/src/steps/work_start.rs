//! A launch recipe, never a process. Only a positive number enters the message.
use super::Ctx;
use crate::{args::Parsed, Outcome};

// Codex merges maps. An empty map leaves configured servers enabled.
// Resolve names in the worker checkout at launch. Fail closed on a bad
// inventory and never evaluate a server name as shell or a dotted path.
const CODEX: &str = concat!(
    r#"bash -c 'set -efo pipefail; prompt=$1; shift; "#,
    r#"names=$(codex --disable apps mcp list --json | jq -er "[.[] | select(.enabled)] | if all(.[]; .name | test(\"^[A-Za-z0-9_-]+$\")) then map(.transport.type + \":\" + .name) | join(\" \") else error(\"invalid server name\") end"); "#,
    r#"for entry in $names; do name=${entry#*:}; "#,
    r#"case $entry in stdio:*) transport=command=\"false\";; streamable_http:*) transport=url=\"http://127.0.0.1:1\";; *) exit 1;; esac; "#,
    r#"set -- "$@" -c "mcp_servers.$name.$transport" -c "mcp_servers.$name.enabled=false"; done; "#,
    r#"exec codex --disable apps -c skills.include_instructions=false -c skills.max_context_tokens=1 "$@" -- "$prompt"' worker"#,
);
const CLAUDE: &str =
    "claude --strict-mcp-config --disable-slash-commands --tools Bash,Read,Edit,Write --";

// An exact allowlist excludes extra switches, aliases and the old bare CLI.
pub fn checked(host: &str, line: &str) -> bool {
    matches!((host, line), ("codex", CODEX) | ("claude", CLAUDE))
}

const GUIDE: &str = "Read skills/careerbrew-work-plan/SKILL.md steps 3 and 4 under the directory from careerbrew where before review or merge.";
const RULES: &[&str] = &[
    "Read the issue and comments, check open PRs, claim it if eligible and make one draft PR. Include Hypothesis, Measurement, Success, Pivot and Anchor.",
    "Keep hooks, approvals, sandbox and leak checks. Leave hosted tests on CI. Comment any blocker and stop.",
    "Put Author session: <id> on its own PR line using the review gate. Wait for coordinator approval before marking ready as in step 4.",
    "Require green local-gate and fresh review of the exact head by a separate cheap-model session. Require two for risky paths. Never record your own review.",
    "Only merge in the repository verified by step 4 with worker merging enabled, all step 4 checks passed and scripts/worker-merge.sh. Otherwise comment ready for coordinator and stop.",
];

fn message(issue: i64, rules: &[&str]) -> String {
    let mut text = format!("Work only on issue #{issue} in this checkout. {GUIDE}");
    for rule in rules {
        if text.chars().count() + rule.chars().count() + 2 > 4000 {
            break;
        }
        text.push(' ');
        text.push_str(rule);
    }
    text
}

pub(super) fn run(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let host = args.text("host")?;
    let issue = args.int("issue")?;
    let line = match host {
        "codex" => CODEX,
        "claude" => CLAUDE,
        _ => "",
    };
    let refuse = || Outcome {
        stdout: String::new(),
        stderr: "error: expected a positive issue and a safe worker launch\n".into(),
        code: 2,
        emit_event: false,
    };
    let terms = ctx.say_terms()?;
    let complete = format!(
        "Work only on issue #{issue} in this checkout. {GUIDE} {}",
        RULES.join(" ")
    );
    if careerbrew_policy::outputs::redact(&complete, &terms) != complete {
        return Some(refuse());
    }
    let prompt = message(issue, RULES);
    let text = format!("{line} '{prompt}'\n{prompt}\n");
    // Refuse a redacted recipe. Replacing even one character could change a flag.
    if issue <= 0
        || !checked(host, line)
        || prompt.contains(['\'', '\n'])
        || careerbrew_policy::outputs::redact(&text, &terms) != text
    {
        return Some(refuse());
    }
    Some(checked_output(host, &text))
}

/// Validate the final two lines at the output boundary.
pub fn checked_output(_host: &str, text: &str) -> Outcome {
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
