//! `day start` cases from `step_rust28b.rs` that still compare with live
//! Python (#2247). Python and the binary must read one checkout here: the
//! recorder runs them from two, so these answers cannot be recorded yet.
// The helpers are a copy of that suite's; these two tests use only some.
#![allow(dead_code)]
// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! rust-28b native handlers: parity with the Python CLI in synthetic homes
//! for "day.start" (the `--fix --update-only` refusal and the
//! `--update-only` refresh with a fake git, uv and bash, and the plain day
//! start in a plan home, rust-28k) and "machine.new-user" (no company plugin
//! installed). Every other form that runs git, a refresh or a plugin install
//! must refuse, so Python runs it.
mod common;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

/// A fake git for careerbrew's own checkout. Every `-C <dir>` is skipped;
/// `FAKE_MODE` picks the state (`behind`, `current`, `dirty` (the upstream
/// misses the edit), `conflict` (git refuses the merge), `detached`),
/// and `merge` leaves `$HOME/.fake-merged`, so the next HEAD and count read
/// the fast-forwarded checkout. Any other git call fails.
const START_GIT: &str = r#"merged="$HOME/.fake-merged"
while [ "$1" = -C ]; do shift 2; done
case "$*" in
"rev-parse --show-toplevel") echo "$FAKE_TOP" ;;
"rev-parse --short=12 HEAD") if [ -f "$merged" ]; then echo 222222222222; else echo 111111111111; fi ;;
"symbolic-ref --quiet --short HEAD") if [ "$FAKE_MODE" = detached ]; then exit 1; fi; echo main ;;
"rev-parse --abbrev-ref --symbolic-full-name @{u}") echo origin/main ;;
"status --porcelain --untracked-files=no") if [ "$FAKE_MODE" = dirty ] || [ "$FAKE_MODE" = conflict ]; then echo ' M notes.md'; fi ;;
"status --porcelain=v2 --branch --untracked-files=no") oid=1111111111111111111111111111111111111111; if [ -f "$merged" ]; then oid=2222222222222222222222222222222222222222; fi; printf '# branch.oid %s\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +0 -0\n' "$oid"; if [ "$FAKE_MODE" = dirty ] || [ "$FAKE_MODE" = conflict ]; then echo "1 .M N... 100644 100644 100644 $oid $oid notes.md"; fi ;;
"fetch --quiet --no-tags") exit 0 ;;
"rev-list --left-right --count HEAD...@{u}") if [ -f "$merged" ] || [ "$FAKE_MODE" = current ]; then printf '0\t0\n'; else printf '0\t2\n'; fi ;;
"merge --ff-only --quiet @{u}") if [ "$FAKE_MODE" = conflict ]; then exit 1; fi; : > "$merged" ;;
"diff --name-only 111111111111 222222222222") printf 'commands/work.md\nscripts/tool.sh\nskills/careerbrew-work-day/SKILL.md\n' ;;
*) exit 1 ;;
esac"#;

/// A home whose git, uv, bash and (when `agentbrew`) agentbrew are fakes,
/// with a ready launcher in `CAREERBREW_BIN_DIR`.
fn start_home(
    id: &'static str,
    files: &'static [(&'static str, &'static str)],
    mode: &str,
    uv_code: &str,
    agentbrew: bool,
) -> Home {
    let mut h = home(id, files);
    fake_start_tools(&mut h, mode, uv_code, agentbrew);
    h
}

fn fake_start_tools(h: &mut Home, mode: &str, uv_code: &str, agentbrew: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mut tools = vec![
        ("git", START_GIT.to_owned()),
        ("uv", format!("exit {uv_code}")),
        ("bash", "exit 0".to_owned()),
    ];
    if agentbrew {
        tools.push(("agentbrew", "exit 0".to_owned()));
    }
    let tools: Vec<(&str, &str)> = tools.iter().map(|(n, b)| (*n, b.as_str())).collect();
    fake_tools(h, &tools);
    let bin = h._dir.path().join("launcher-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let launcher = bin.join("careerbrew");
    std::fs::write(
        &launcher,
        "#!/bin/sh\n# careerbrew launcher, written by scripts/install-launcher.sh\n",
    )
    .unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
    let top = repo().display().to_string();
    with_env(h, "FAKE_TOP", &top);
    with_env(h, "FAKE_MODE", mode);
    with_env(h, "CAREERBREW_BIN_DIR", &bin.display().to_string());
}

/// Makes `~/.claude` in the home every run restores, so a primary agent
/// shows and the agent commands repair applies.
fn with_claude_folder(h: &Home) {
    std::fs::create_dir_all(h.home.join(".claude")).unwrap();
    let snap = h
        .home
        .parent()
        .unwrap()
        .with_file_name("snap")
        .join("home/.claude");
    std::fs::create_dir_all(snap).unwrap();
}

/// The native program in `h`, without the restore `observe` does, so two
/// runs can share the home.
fn spawn_update(h: &Home) -> std::process::Child {
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, h);
    cmd.args(["day", "start", "--update-only", "--force", "--json"])
        .current_dir(h._dir.path())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

/// rust-28k: the plain `day start` in a plan home, served by Rust alone
/// (`CAREERBREW_NATIVE_PYTHON` names a missing file, so a hand-over could
/// not hide a native mismatch). The fake git above stands in for
/// careerbrew's own checkout; `bash` is a fake too.
fn plain_home(
    id: &'static str,
    files: &'static [(&'static str, &'static str)],
    mode: &str,
) -> Home {
    let mut h = start_home(id, files, mode, "0", false);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

const PLAIN_FORMS: [&[&str]; 2] = [&["day", "start", "--json"], &["day", "start"]];

const START_PM_FILES: &[(&str, &str)] = &[
    ZONE,
    PLAIN,
    (
        "day/pm-sent-2026-11-19.md",
        "Tomorrow\n- Review the synthetic milestone\n",
    ),
];

/// Runs the Python day start once in the home and keeps the result as the
/// state every later run restores, so the next case is a same-day rerun.
fn after_one_start(h: &Home) {
    restore(h);
    let done = python(h, &["day", "start", "--json"])
        .env("CAREERBREW_NATIVE", "off")
        .output()
        .unwrap();
    assert!(done.status.success(), "first day start: {done:?}");
    let _ = std::fs::remove_file(h.data.join("logs/events.jsonl"));
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
}

/// Writes one file under the home in the live copy and in the copy every
/// run restores.
fn home_file(h: &Home, rel: &str, text: &str) -> std::path::PathBuf {
    let live = h.home.join(rel);
    let snap = h
        .home
        .parent()
        .unwrap()
        .with_file_name("snap")
        .join("home")
        .join(rel);
    for path in [&live, &snap] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    live
}

const PROJECTS: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  synth-alpha:\n    title: Synthetic alpha\n    status: active\n  synth-beta:\n    title: Synthetic beta\n    promise:\n      text: send the synthetic draft\n      source: agent\n",
);
const MACHINE: (&str, &str) = ("machine.yaml", "role: personal\n");
/// Yesterday's handoff: an item with no recheck, a question that is no
/// longer open, a link, a command that says done (exit 1) and one that
/// says still open.
const HANDOFF: (&str, &str) = (
    "day/handoff-2026-11-19.json",
    r#"{"day": "2026-11-19", "items": [{"id": "h-note", "section": "notes", "value": "synthetic note"}, {"id": "h-gone", "section": "questions", "question": "q-synthetic-gone", "value": "synthetic question"}, {"id": "h-link", "section": "prs", "value": "synthetic link", "recheck": "https://example.com/synthetic/1"}, {"id": "h-done", "section": "prs", "value": "synthetic done", "recheck": "sh -c 'exit 1'"}, {"id": "h-open", "section": "prs", "value": "synthetic open", "recheck": "true"}]}"#,
);
/// An older handoff the morning check must skip for the newest one.
const OLD_HANDOFF: (&str, &str) = (
    "day/handoff-2026-11-17.json",
    r#"{"day": "2026-11-17", "items": [{"id": "h-old", "section": "notes", "value": "synthetic old"}]}"#,
);

/// A primary agent folder: agentbrew's commands report decides the
/// installed-command row, and the reported `/work` copy adds its missing
/// `~/` paths.
#[test]
fn day_start_with_a_primary_agent_runs_natively() {
    strict(NOW);
    let source = std::fs::canonicalize(repo().join("commands/work.md")).unwrap();
    // No agentbrew on PATH: no report.
    let h = plain_home("rust28k-agent-none", &[ZONE, PLAIN], "current");
    with_claude_folder(&h);
    for args in PLAIN_FORMS {
        assert_same(&h, args, true, "agent, no agentbrew");
    }
    for (id, status, ready) in [
        ("rust28k-agent-ready", "ready", "true"),
        ("rust28k-agent-stale", "stale", "false"),
    ] {
        let mut h = plain_home(id, &[ZONE, PLAIN], "current");
        with_claude_folder(&h);
        let target = home_file(
            &h,
            ".claude/commands/work.md",
            "Run ~/synthetic-missing/tool.sh first, then ~/.claude.\n",
        );
        let report = format!(
            r#"{{"version": 1, "commands": [{{"sourcePath": "{}", "targets": [{{"agent": "claude-code", "ready": {ready}, "status": "{status}", "path": "{}"}}]}}]}}"#,
            source.display(),
            target.display()
        );
        let body = format!("printf '%s\\n' '{report}'");
        fake_tools(&mut h, &[("agentbrew", body.as_str())]);
        for args in PLAIN_FORMS {
            assert_same(&h, args, true, id);
        }
    }
    // agentbrew that fails: no report.
    let mut h = plain_home("rust28k-agent-fails", &[ZONE, PLAIN], "current");
    with_claude_folder(&h);
    fake_tools(
        &mut h,
        &[("agentbrew", "echo synthetic failure 1>&2; exit 3")],
    );
    for args in PLAIN_FORMS {
        assert_same(&h, args, true, "agent, agentbrew fails");
    }
}

/// A fake `launchctl`: the launchd PATH, an empty variable and the GitHub
/// token from `SYNTH_LAUNCHD_TOKEN`; any other variable fails.
const LAUNCHCTL: &str = r#"case "$2" in
PATH) echo /usr/bin:/bin ;;
SYNTH_EMPTY) echo ;;
GITHUB_TOKEN) echo "$SYNTH_LAUNCHD_TOKEN" ;;
*) exit 1 ;;
esac"#;

const MCP_FAILING: &str = r#"{"mcpServers": {"a-empty": {"url": "https://example.com/${SYNTH_EMPTY}/mcp"}, "b-closed": {"url": "http://localhost:9/mcp"}, "c-missing": {"command": "synthetic-missing-tool"}, "d-github": {"url": "https://api.githubcopilot.com/mcp/", "headers": {"Authorization": "Bearer ${GITHUB_TOKEN}"}}, "e-abs": {"command": "/bin/sh"}, "f-off": {"enabled": false, "command": "synthetic-off"}}}"#;

const CODEX: &str = "# synthetic\nmodel = \"synthetic\"\n\n[mcp_servers.docs]\ncommand = \"sh\"\nargs = [\"-c\", \"true\"]\n\n[mcp_servers.loopback]\nurl = \"http://127.0.0.1:9/mcp\"\nenabled = true\n";

const TEAM_PLUGIN: &[(&str, &str)] = &[
    PLAIN,
    (
        "plugins.lock.json",
        r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
    ),
    (
        "plugins/sample/careerbrew-plugin.yaml",
        "name: sample\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults:\n  work_days: [0]\n  work_end: '16:00'\n  work_wrap_minutes: 25\n",
    ),
    (
        "plugins/sample/teams.yaml",
        "sample-team:\n  work_days: [2]\n  work_end: '18:00'\n  work_wrap_minutes: 40\n",
    ),
];

fn team_day_home(settings: &str, held: bool) -> Home {
    let h = start_home("team-day-plan", TEAM_PLUGIN, "current", "0", false);
    let root = h._dir.path().join("snap/data");
    std::fs::write(root.join("settings.yaml"), settings).unwrap();
    if held {
        std::fs::create_dir_all(root.join("day")).unwrap();
        std::fs::write(
            root.join("day/work-2026-11-20.json"),
            r#"{"day":"2026-11-20","rows":[],"handled":{},"wrap_control":{"hold":true}}"#,
        )
        .unwrap();
    }
    h
}

/// Wait until the command holds the first lock and is blocked on the feed.
fn while_plan_waits_for_feed(
    home: &Home,
    args: &[&str],
    side: &Side,
    while_waiting: impl FnOnce() -> std::io::Result<()>,
) -> Observed {
    use std::time::{Duration, Instant};

    restore(home);
    let feed = careerbrew_vault::lock::acquire_exact(&home.data.join("work/feed/.lock")).unwrap();
    let sent = home.data.join("day/.pm-sent-2026-11-18.lock");
    std::thread::scope(move |scope| {
        let command = scope.spawn(|| observe_current(home, args, side));
        let deadline = Instant::now() + Duration::from_secs(12);
        let mut waiting = false;
        while !command.is_finished() && Instant::now() < deadline {
            if std::fs::File::open(&sent)
                .is_ok_and(|file| matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
            {
                waiting = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let edited = while_waiting();
        drop(feed);
        let output = command.join().unwrap();
        assert!(
            waiting,
            "{args:?} completed or failed to take the sent lock: {output:?}"
        );
        edited.unwrap();
        output
    })
}

/// Stays live (run 51973943309): recorded from the pinned tree, Python names
/// `plugin:demo` in `day run --json` where the binary names files of its own
/// checkout.
#[test]
fn local_plugin_with_team_settings_matches_python_day_plans() {
    strict(NOW);
    let fixtures: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/day_plugin.json")).unwrap();
    let case = fixtures["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "start")
        .unwrap();
    let home = start_home("local-plugin-team-day", &[PLAIN], "current", "0", false);
    let root = home._dir.path().join("snap/data");
    let source = home._dir.path().join("source");
    std::fs::create_dir_all(&source).unwrap();
    for (name, contents) in case["files"].as_object().unwrap() {
        let path = if let Some(rel) = name.strip_prefix("../src/") {
            source.join(rel)
        } else {
            root.join(name)
        };
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let contents = contents
            .as_str()
            .unwrap()
            .replace("<base>/src", source.to_str().unwrap());
        std::fs::write(path, contents).unwrap();
    }
    let manifest = root.join("plugins/demo/careerbrew-plugin.yaml");
    let mut plugin: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    plugin["team_settings"] = serde_json::json!("teams.yaml");
    plugin["settings_defaults"] = serde_json::json!({"feed_ask_overdue_hours": 5});
    std::fs::write(manifest, plugin.to_string()).unwrap();
    std::fs::write(
        root.join("plugins/demo/teams.yaml"),
        "sample-team: {work_days: [2]}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("settings.yaml"),
        "timezone: Etc/UTC\nwork_checkouts: []\nrun_pages: false\nselected_team: sample-team\n",
    )
    .unwrap();

    for args in [
        &["day", "start"][..],
        &["day", "start", "--json"],
        &["day", "run"],
        &["day", "run", "--json"],
        &["day", "check", "--json"],
        &["day", "render"],
        &["day", "update", "/demo-notes", "--status", "running"],
    ] {
        assert_same(&home, args, true, "local plugin with team settings");
        assert!(
            home.data.join("day/.pm-sent-2026-11-18.lock").is_file(),
            "{args:?}"
        );
    }
}

/// The sealed update record holds the checkout path, so its size differs
/// between the recorder's Python tree and the built one.
#[test]
fn a_sealed_update_only_start_matches_python() {
    strict(NOW);
    let h = start_home("rust28b-update-sealed", &[ZONE], "behind", "0", false);
    for args in [
        &["day", "start", "--update-only", "--json"][..],
        &["day", "start", "--update-only"],
    ] {
        assert_same(&h, args, true, "rust28b-update-sealed");
    }
}
