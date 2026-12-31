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
    assert!(skill.contains(r#"recipe=$(cd "$folder" && careerbrew work start --host "$host""#));
}

const SERVER: &str = r#"
echo called > "$HOME/marker"
echo private-canary >&2
test "$*" = app-server || exit 1
case "$CASE" in
  early) exit 1 ;;
  silent) /bin/sleep 30 & echo "$$ $!" > "$HOME/pids"; wait ;;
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
printf '%s\n' "$list" | jq -c --argjson reply "$CASE" '
  .params.cwds[0] as $cwd | $reply |
  if .result.data then
    .result.data |= map(if .cwd == "request" then .cwd = $cwd else . end)
  else . end'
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
    #[cfg(target_os = "linux")]
    if case == "silent" {
        let pids = std::fs::read_to_string(home.home.join("pids")).unwrap();
        let (server, child) = pids.trim().split_once(' ').unwrap();
        assert!(!std::path::Path::new(&format!("/proc/{server}")).exists());
        // An orphan may still await reaping by the runner's init process.
        let status = format!("/proc/{child}/status");
        let until = Instant::now() + std::time::Duration::from_secs(1);
        while let Ok(text) = std::fs::read_to_string(&status) {
            if text.contains("State:\tZ") {
                break;
            }
            assert!(Instant::now() < until, "server child survived the timeout");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    out
}

const CLEAR: &str = r#"{"id":2,"result":{"data":[{"cwd":"request","errors":[],"hooks":[{"enabled":true,"trustStatus":"trusted","eventName":"a"},{"enabled":true,"trustStatus":"managed","eventName":"b"},{"enabled":false,"trustStatus":"untrusted","eventName":"c"}]}]}}"#;

#[test]
fn pending_hooks_stop_launch() {
    let out = launch(
        "codex",
        r#"{"id":2,"result":{"data":[{"cwd":"request","errors":[],"hooks":[{"enabled":false,"trustStatus":"modified","eventName":"a"},{"enabled":true,"trustStatus":"untrusted","eventName":"b","command":"private-canary"}]}]}}"#,
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let msg = String::from_utf8(out.stderr).unwrap();
    assert_eq!(msg.lines().count(), 1);
    assert_eq!(msg, "error: Open codex in a terminal, type /hooks, review and approve 1 hook there, then start again.\n");
    println!("exit 2, stdout empty, stderr {msg}");
    let both = launch(
        "codex",
        r#"{"id":2,"result":{"data":[{"cwd":"request","errors":[],"hooks":[{"enabled":true,"trustStatus":"modified","eventName":"a"},{"enabled":true,"trustStatus":"untrusted","eventName":"b"}]}]}}"#,
    );
    assert_eq!(both.status.code(), Some(2));
    assert!(String::from_utf8(both.stderr).unwrap().contains("2 hooks"));
}

#[test]
fn unfamiliar_status_needs_review() {
    let out = launch("codex", &CLEAR.replace("\"trusted\"", "\"new-status\""));
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8(out.stderr).unwrap().contains("1 hook"));
}

#[test]
fn incomplete_or_unrelated_inventory_is_unknown() {
    use serde_json::json;
    let reference = launch("codex", CLEAR);
    let entry = json!({"cwd":"request","errors":[],"hooks":[]});
    for data in [
        json!([]),
        json!([entry, entry]),
        json!([{"cwd":"other","errors":[],"hooks":[]}]),
        json!([{"cwd":"request","hooks":[]}]),
        json!([{"cwd":"request","errors":false,"hooks":[]}]),
        json!([{"cwd":"request","errors":["private-canary"],"hooks":[]}]),
        json!([{"cwd":"request","errors":[],"hooks":[{"enabled":true}]}]),
        json!([{"cwd":"request","errors":[],"hooks":[{"trustStatus":"trusted"}]}]),
    ] {
        let reply = json!({"id":2,"result":{"data":data}}).to_string();
        let out = launch("codex", &reply);
        assert!(out.status.success(), "{reply}");
        assert_eq!(out.stdout, reference.stdout);
        assert_eq!(
            out.stderr, b"Codex hook approval state is unknown.\n",
            "{reply}"
        );
    }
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
