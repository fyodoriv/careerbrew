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

#[test]
fn day_start_refuses_fix_with_update_only() {
    strict(NOW);
    let h = home("rust28b-day-start", &[ZONE, PLAIN]);
    let args = ["day", "start", "--fix", "--update-only"];
    assert_same(&h, &args, true, "day.start fix update-only");
    let args = ["day", "start", "--update-only", "--fix", "--json"];
    assert_same(&h, &args, true, "day.start json");
    // The plain day start runs git: its cases use a fake git
    // (`day_start_plain_runs_natively`).
}

/// A fake git for careerbrew's own checkout. Every `-C <dir>` is skipped;
/// `FAKE_MODE` picks the state (`behind`, `current`, `dirty`, `detached`),
/// and `merge` leaves `$HOME/.fake-merged`, so the next HEAD and count read
/// the fast-forwarded checkout. Any other git call fails.
const START_GIT: &str = r#"merged="$HOME/.fake-merged"
while [ "$1" = -C ]; do shift 2; done
case "$*" in
"rev-parse --show-toplevel") echo "$FAKE_TOP" ;;
"rev-parse --short=12 HEAD") if [ -f "$merged" ]; then echo 222222222222; else echo 111111111111; fi ;;
"symbolic-ref --quiet --short HEAD") if [ "$FAKE_MODE" = detached ]; then exit 1; fi; echo main ;;
"rev-parse --abbrev-ref --symbolic-full-name @{u}") echo origin/main ;;
"status --porcelain --untracked-files=no") if [ "$FAKE_MODE" = dirty ]; then echo ' M notes.md'; fi ;;
"fetch --quiet --no-tags") exit 0 ;;
"rev-list --left-right --count HEAD...@{u}") if [ -f "$merged" ] || [ "$FAKE_MODE" = current ]; then printf '0\t0\n'; else printf '0\t2\n'; fi ;;
"merge --ff-only --quiet @{u}") : > "$merged" ;;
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
    use std::os::unix::fs::PermissionsExt;
    let mut h = home(id, files);
    let mut tools = vec![
        ("git", START_GIT.to_owned()),
        ("uv", format!("exit {uv_code}")),
        ("bash", "exit 0".to_owned()),
    ];
    if agentbrew {
        tools.push(("agentbrew", "exit 0".to_owned()));
    }
    let tools: Vec<(&str, &str)> = tools.iter().map(|(n, b)| (*n, b.as_str())).collect();
    fake_tools(&mut h, &tools);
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
    with_env(&mut h, "FAKE_TOP", &top);
    with_env(&mut h, "FAKE_MODE", mode);
    with_env(&mut h, "CAREERBREW_BIN_DIR", &bin.display().to_string());
    h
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

#[test]
fn day_start_update_only_runs_natively() {
    strict(NOW);
    let forms: [&[&str]; 2] = [
        &["day", "start", "--update-only", "--json"],
        &["day", "start", "--update-only"],
    ];
    for (id, files, mode, uv) in [
        ("rust28b-update-behind", &[ZONE, PLAIN][..], "behind", "0"),
        ("rust28b-update-sealed", &[ZONE][..], "behind", "0"),
        ("rust28b-update-current", &[ZONE, PLAIN][..], "current", "0"),
        ("rust28b-update-dirty", &[ZONE, PLAIN][..], "dirty", "0"),
        (
            "rust28b-update-detached",
            &[ZONE, PLAIN][..],
            "detached",
            "0",
        ),
        ("rust28b-update-uv-fails", &[ZONE, PLAIN][..], "behind", "1"),
        (
            "rust28b-update-no-self",
            &[
                PLAIN,
                ("settings.yaml", "timezone: Etc/UTC\nwork_checkouts: []\n"),
            ][..],
            "current",
            "0",
        ),
    ] {
        let h = start_home(id, files, mode, uv, false);
        for args in forms {
            assert_same(&h, args, true, id);
        }
    }
    // A primary agent folder: agentbrew missing, then present.
    for (id, agentbrew) in [
        ("rust28b-update-no-agentbrew", false),
        ("rust28b-update-agentbrew", true),
    ] {
        let h = start_home(id, &[ZONE, PLAIN], "behind", "0", agentbrew);
        with_claude_folder(&h);
        for args in forms {
            assert_same(&h, args, true, id);
        }
    }
}

#[test]
fn day_start_update_only_refuses_other_checkouts() {
    strict(NOW);
    let args = ["day", "start", "--update-only", "--json"];
    for (id, files) in [
        (
            "rust28b-update-plugin",
            &[ZONE, PLAIN, ("plugins.lock.json", "{\"plugins\": {}}")][..],
        ),
        (
            "rust28b-update-steps",
            &[
                PLAIN,
                (
                    "settings.yaml",
                    "timezone: Etc/UTC\nwork_steps: [standup]\n",
                ),
            ][..],
        ),
        (
            "rust28b-update-checkouts",
            &[
                PLAIN,
                (
                    "settings.yaml",
                    "timezone: Etc/UTC\nwork_checkouts: [~/notes]\n",
                ),
            ][..],
        ),
    ] {
        let h = start_home(id, files, "current", "0", false);
        assert_refused(&h, &args, id);
    }
}

#[test]
fn machine_new_user_with_no_plugin() {
    strict(NOW);
    for (id, files) in [
        ("rust28b-new-user-plain", &[ZONE, PLAIN][..]),
        ("rust28b-new-user-sealed", &[ZONE][..]),
    ] {
        let h = home(id, files);
        assert_same(&h, &["machine", "new-user"], true, "machine.new-user");
        let args = [
            "machine",
            "new-user",
            "--email",
            "a@example.com",
            "--name",
            "Synthetic Person",
            "--repos",
            "/nonexistent-synthetic",
        ];
        assert_same(&h, &args, true, "machine.new-user args");
    }
}

#[test]
fn machine_new_user_refuses_a_plugin() {
    strict(NOW);
    let h = home("rust28b-new-user-install", &[ZONE, PLAIN]);
    let args = ["machine", "new-user", "--plugin", "/nonexistent-synthetic"];
    assert_refused(&h, &args, "machine.new-user plugin");
    let h = home(
        "rust28b-new-user-lock",
        &[ZONE, PLAIN, ("plugins.lock.json", "{\"plugins\": {}}")],
    );
    assert!(!assert_same(
        &h,
        &["machine", "new-user"],
        false,
        "machine.new-user lock"
    ));
}

/// `day start --fix` that changes nothing: the missing `--yes`, a missing,
/// malformed or strictly refused Claude config, and a config with no
/// GitHub connector. The config sits outside the restored home.
#[test]
fn day_start_fix_without_a_change_runs_natively() {
    strict(NOW);
    let cases: [(&'static str, Option<&str>); 9] = [
        ("rust28b-fix-none", None),
        (
            "rust28b-fix-plain",
            Some(
                r#"{"mcpServers": {"docs": {"url": "https://example.com/mcp", "headers": {"X-Team": "synthetic"}}, "off": {"enabled": false, "headers": 3}}}"#,
            ),
        ),
        ("rust28b-fix-empty", Some("{}")),
        ("rust28b-fix-broken", Some("{not json")),
        ("rust28b-fix-list", Some("[1, 2]")),
        ("rust28b-fix-map", Some(r#"{"mcpServers": []}"#)),
        ("rust28b-fix-entry", Some(r#"{"mcpServers": {"a": 1}}"#)),
        (
            "rust28b-fix-enabled",
            Some(r#"{"mcpServers": {"a": {"enabled": "yes"}}}"#),
        ),
        (
            "rust28b-fix-headers",
            Some(r#"{"mcpServers": {"a": {"http_headers": {"X": 1}}}}"#),
        ),
    ];
    let forms: [&[&str]; 4] = [
        &["day", "start", "--fix"],
        &["day", "start", "--fix", "--json"],
        &["day", "start", "--fix", "--yes"],
        &["day", "start", "--fix", "--yes", "--json"],
    ];
    for (id, body) in cases {
        let mut h = home(id, &[ZONE, PLAIN]);
        let config = h._dir.path().join("claude-config.json");
        if let Some(body) = body {
            std::fs::write(&config, body).unwrap();
        }
        let shown = config.display().to_string();
        with_env(&mut h, "CAREERBREW_CLAUDE_CONFIG", &shown);
        for args in forms {
            assert_same(&h, args, true, id);
        }
    }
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

#[test]
fn day_start_plain_runs_natively() {
    strict(NOW);
    for mode in ["behind", "current", "dirty", "detached"] {
        let h = plain_home("rust28k-start", &[ZONE, PLAIN], mode);
        for args in PLAIN_FORMS {
            assert_same(&h, args, true, mode);
        }
    }
    // A settings step that needs a signed-in browser, with no probe set.
    let h = plain_home(
        "rust28k-start-browser",
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nwork_steps:\n- step: /synth-browse\n  uses: [browser:shared]\n",
            ),
        ],
        "current",
    );
    for args in PLAIN_FORMS {
        assert_same(&h, args, true, "browser");
    }
    // The shell and the host's goal hook show in their rows.
    for (shell, goal) in [("/bin/zsh", "1"), ("/bin/bash", "false"), ("", "maybe")] {
        let mut h = plain_home("rust28k-start-env", &[ZONE, PLAIN], "current");
        with_env(&mut h, "SHELL", shell);
        with_env(&mut h, "CAREERBREW_GOAL_ACTIVE", goal);
        for args in PLAIN_FORMS {
            assert_same(&h, args, true, shell);
        }
    }
}

/// What the plain day start still hands to Python: a sealed folder, a step
/// that names another checkout, and a primary agent folder (agentbrew's
/// commands report).
#[test]
fn day_start_plain_refuses_other_homes() {
    strict(NOW);
    let args = ["day", "start", "--json"];
    let h = start_home("rust28k-refuse-sealed", &[ZONE], "current", "0", false);
    assert_refused(&h, &args, "sealed");
    let h = start_home(
        "rust28k-refuse-checkout",
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nwork_steps:\n- step: /synth-notes\n  uses: [checkout:/nonexistent-synthetic]\n",
            ),
        ],
        "current",
        "0",
        false,
    );
    assert_refused(&h, &args, "checkout");
    let h = start_home(
        "rust28k-refuse-agent",
        &[ZONE, PLAIN],
        "current",
        "0",
        false,
    );
    with_claude_folder(&h);
    assert_refused(&h, &args, "agent");
}
