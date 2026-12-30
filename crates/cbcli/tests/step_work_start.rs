//! Synthetic app-server contracts for work.start (#3454).
mod common;
use std::time::Instant;

#[test]
fn neither_checkout_needs_a_parent() {
    let skill = include_str!("../../../skills/careerbrew-work-plan/SKILL.md");
    let commands: Vec<_> = skill
        .lines()
        .filter(|line| line.starts_with("orca worktree create "))
        .collect();
    assert_eq!(commands.len(), 2);
    for command in commands {
        assert!(command.split_whitespace().any(|arg| arg == "--no-parent"));
    }
}

const SERVER: &str = r#"
echo called > "$HOME/marker"
echo private-canary >&2
test "$*" = app-server || exit 1
case "$CASE" in
  early) exit 1 ;;
  silent) /bin/sleep 30 & wait ;;
  lines) while :; do echo '{}'; done ;;
  long) while :; do printf '%1024s' x; done ;;
  closed) exec 0<&-; echo '{"id":1,"result":{}}'; /bin/sleep 30; exit ;;
esac
read -r init || exit 1
echo "$init" | jq -e '. == {"id":1,"method":"initialize","params":{"clientInfo":{"name":"careerbrew","title":null,"version":"0"},"capabilities":{"experimentalApi":true}}}' >/dev/null || exit 1
echo '{"id":2,"result":{"data":[]}}'
echo '{"id":1,"result":{}}'
read -r ready && read -r list || exit 1
echo "$ready" | jq -e '. == {"method":"initialized"}' >/dev/null || exit 1
echo "$list" | jq -e '. == {"id":2,"method":"hooks/list","params":{"cwds":[env.PWD]}}' >/dev/null || exit 1
echo '{"method":"notice"}'
echo "$CASE"
"#;

fn launch(host: &str, case: &str) -> std::process::Output {
    common::strict("2026-11-20T09:00:00");
    let mut home = common::prepare_setup(&common::Setup {
        id: "worker-hooks",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    let mut cmd =
        common::native_command(&home, &["work", "start", "--host", host, "--issue", "42"]);
    if case != "missing" {
        common::fake_tools(&mut home, &[("codex", SERVER)]);
        cmd.env("PATH", &home.path).env("CASE", case);
    }
    let start = Instant::now();
    let out = cmd.output().unwrap();
    assert!(start.elapsed().as_secs_f64() < 6.0, "{case}");
    if host == "claude" {
        assert!(!home.home.join("marker").exists());
    }
    out
}

const CLEAR: &str = r#"{"id":2,"result":{"data":[{"hooks":[{"enabled":true,"trustStatus":"trusted","eventName":"a"},{"enabled":true,"trustStatus":"managed","eventName":"b"},{"enabled":false,"trustStatus":"untrusted","eventName":"c"}]}]}}"#;

#[test]
fn pending_hooks_stop_launch() {
    let out = launch(
        "codex",
        r#"{"id":2,"result":{"data":[{"hooks":[{"enabled":false,"trustStatus":"modified","eventName":"a"}]},{"hooks":[{"enabled":true,"trustStatus":"untrusted","eventName":"b","command":"private-canary"}]}]}}"#,
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let msg = String::from_utf8(out.stderr).unwrap();
    assert_eq!(msg.lines().count(), 1);
    assert!(msg.contains("1 hook") && msg.contains("/hooks") && !msg.contains("private-canary"));
    println!("exit 2, stdout empty, stderr {msg}");
    let both = launch(
        "codex",
        r#"{"id":2,"result":{"data":[{"hooks":[{"enabled":true,"trustStatus":"modified","eventName":"a"}]},{"hooks":[{"enabled":true,"trustStatus":"untrusted","eventName":"b"}]}]}}"#,
    );
    assert_eq!(both.status.code(), Some(2));
    assert!(String::from_utf8(both.stderr).unwrap().contains("2 hooks"));
}

#[test]
fn approved_or_disabled() {
    for host in ["codex", "claude"] {
        let out = launch(host, CLEAR);
        assert!(out.status.success() && out.stderr.is_empty());
        assert_eq!(String::from_utf8(out.stdout).unwrap().lines().count(), 2);
    }
}

#[test]
fn unavailable_server_preserves_recipe() {
    let reference = launch("codex", CLEAR);
    for case in [
        "missing",
        "early",
        "closed",
        "long",
        "lines",
        "silent",
        r#"{"id":2,"result":{}}"#,
    ] {
        let out = launch("codex", case);
        assert!(out.status.success(), "{case}");
        assert_eq!(out.stdout, reference.stdout);
        assert_eq!(
            out.stderr, b"Codex hook approval state is unknown.\n",
            "{case}"
        );
    }
}
