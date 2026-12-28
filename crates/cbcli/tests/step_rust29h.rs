//! rust-29h: the rest of the plain `day start` natively, with parity against
//! the Python CLI in synthetic homes and no Python behind the native binary
//! (`CAREERBREW_NATIVE_PYTHON=/nonexistent/python`): the sign-in probe and
//! its question record, the handoff rechecks it runs (sign-in, review link,
//! a plugin's command), every checkout the day reads with its labels and
//! duplicate remotes, and the MCP URLs and Codex TOML forms (macOS only).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, prepare_setup};

use common::*;

/// The synthetic files one case writes into its home.
type Files = &'static [(&'static str, &'static str)];

const NOW: &str = "2026-11-20T09:00:00";
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");
const PLAIN_FORMS: [&[&str]; 2] = [&["day", "start", "--json"], &["day", "start"]];

/// A fake git: careerbrew's own checkout (`FAKE_TOP`, origin `FAKE_URL`),
/// and a second one at `FAKE_OTHER` (origin `FAKE_OTHER_URL`), told apart
/// by the `-C` folder. Both are current; any other git call fails.
const GIT: &str = r#"dir=""
while [ "$1" = -C ]; do dir="$2"; shift 2; done
top="$FAKE_TOP"; url="$FAKE_URL"
if [ -n "$FAKE_OTHER" ]; then
  case "$dir" in "$FAKE_OTHER"|"$FAKE_OTHER"/*) top="$FAKE_OTHER"; url="$FAKE_OTHER_URL" ;; esac
fi
case "$*" in
"rev-parse --show-toplevel") echo "$top" ;;
"config --get remote.origin.url") if [ -n "$url" ]; then echo "$url"; else exit 1; fi ;;
"rev-parse --short=12 HEAD") echo 111111111111 ;;
"symbolic-ref --quiet --short HEAD") echo main ;;
"rev-parse --abbrev-ref --symbolic-full-name @{u}") echo origin/main ;;
"status --porcelain --untracked-files=no") : ;;
"fetch --quiet --no-tags") exit 0 ;;
"rev-list --left-right --count HEAD...@{u}") printf '0\t0\n' ;;
*) exit 1 ;;
esac"#;

/// A home with the fake git, uv and bash, a ready launcher and no Python
/// behind the native binary.
fn start_home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    use std::os::unix::fs::PermissionsExt;
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    // Check preflight with the same synthetic PATH on both hosts.
    h.path = "/nonexistent".into();
    fake_tools(
        &mut h,
        &[
            ("git", GIT),
            ("uv", "exit 0"),
            ("bash", "exit 0"),
            ("true", "exit 0"),
            ("sed", "echo GNU"),
            ("sh", r#"exec /bin/sh "$@""#),
        ],
    );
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
    h.aliases.push((top.clone(), "<repo>"));
    // The recorder uses the pinned checkout for both workflow inventories.
    with_env(&mut h, "CAREERBREW_NATIVE_REPO", &top);
    with_env(&mut h, "FAKE_TOP", &top);
    with_env(
        &mut h,
        "FAKE_URL",
        "git@github.com:synth-owner/careerbrew.git",
    );
    with_env(&mut h, "CAREERBREW_BIN_DIR", &bin.display().to_string());
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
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

/// Runs day start once and keeps the result as the state every
/// later run restores, so the next case is a same-day rerun.
fn after_one_start(h: &Home) {
    restore(h);
    let done = oracle::setup_command(h, &["day", "start", "--json"])
        .output()
        .unwrap();
    assert!(done.status.success(), "first day start: {done:?}");
    let _ = std::fs::remove_file(h.data.join("logs/events.jsonl"));
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
}

const BROWSER_OK: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nwork_signin_probe: 'true'\nwork_steps:\n- step: /synth-browse\n  uses: [browser:shared]\n- /synth-plain\n",
);
const BROWSER_FAILS: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nwork_signin_probe: sh -c 'exit 3'\nwork_steps:\n- step: /synth-browse\n  uses: [browser:shared]\n- step: /synth-browse-two\n  uses: [browser:shared]\n",
);
const BROWSER_MISSING: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nwork_signin_probe: synthetic-missing-probe --check\nwork_steps:\n- step: /synth-browse\n  uses: [browser:shared]\n",
);
/// Signed in once `~/.synth-signed-in` exists.
const BROWSER_MARKER: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nwork_signin_probe: sh -c 'test -f \"$HOME/.synth-signed-in\"'\nwork_steps:\n- step: /synth-browse\n  uses: [browser:shared]\n- /synth-plain\n",
);

/// Intentional difference from Python: never try to run an empty argv.
#[test]
fn a_blank_probe_is_absent_for_browser_steps() {
    strict(NOW);
    let h = start_home("rust29h-blank-probe", &[PLAIN, HANDOFF, ("settings.yaml", "timezone: Etc/UTC\nwork_signin_probe: '   '\nwork_steps:\n- step: /synth-browse\n  uses: [browser:shared]\n")]);
    let out = observe(&h, PLAIN_FORMS[0], &Side::Native);
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    let record: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(record["signin"]["status"], "no probe");
    assert_eq!(
        record["handoff"]["items"][0]["why"],
        "no work_signin_probe set"
    );
}

/// The sign-in probe passes, fails with an exit code, or cannot start.
#[test]
fn day_start_runs_the_signin_probe_natively() {
    strict(NOW);
    let cases: [(&'static str, &'static [(&'static str, &'static str)]); 4] = [
        ("rust29h-probe-ok", &[PLAIN, BROWSER_OK]),
        ("rust29h-probe-fails", &[PLAIN, BROWSER_FAILS]),
        ("rust29h-probe-missing", &[PLAIN, BROWSER_MISSING]),
        ("rust29h-probe-sealed", &[BROWSER_FAILS]),
    ];
    for (id, files) in cases {
        let h = start_home(id, files);
        for args in PLAIN_FORMS {
            assert_same(&h, args, true, id);
        }
    }
}

/// A rerun after a failed probe: the saved start record moves the sign-in
/// steps last, the ask opens again, or it closes once signed in.
#[test]
fn day_start_reruns_after_a_failed_probe_natively() {
    strict(NOW);
    let h = start_home("rust29h-rerun-fails", &[PLAIN, BROWSER_MARKER]);
    after_one_start(&h);
    for args in PLAIN_FORMS {
        assert_same(&h, args, true, "still failing");
    }
    home_file(&h, ".synth-signed-in", "");
    for args in PLAIN_FORMS {
        assert_same(&h, args, true, "signed in since");
    }
}

/// Yesterday's handoff with a sign-in recheck, the open sign-in ask, a
/// review link (no GitHub connector here), a bad review link and a
/// plugin's command.
const HANDOFF: (&str, &str) = (
    "day/handoff-2026-11-19.json",
    r#"{"day": "2026-11-19", "items": [{"id": "h-signin", "section": "prs", "value": "synthetic sign-in", "recheck": "careerbrew:signin"}, {"id": "h-ask", "section": "questions", "question": "signin", "value": "synthetic ask"}, {"id": "h-review", "section": "prs", "value": "synthetic review", "recheck": "careerbrew:review-pr https://github.com/synth-owner/synth-repo/pull/7"}, {"id": "h-bad-review", "section": "prs", "value": "synthetic bad review", "recheck": "careerbrew:review-pr synthetic"}, {"id": "h-plugin", "section": "prs", "value": "synthetic plugin", "recheck": "true", "source": "plugin:synth-plugin"}, {"id": "h-open", "section": "prs", "value": "synthetic open", "recheck": "true"}]}"#,
);
const NO_PROBE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");

#[test]
fn day_start_rechecks_every_handoff_kind_natively() {
    strict(NOW);
    let cases: [(&'static str, &'static [(&'static str, &'static str)]); 3] = [
        ("rust29h-handoff-no-probe", &[PLAIN, NO_PROBE, HANDOFF]),
        ("rust29h-handoff-ok", &[PLAIN, BROWSER_OK, HANDOFF]),
        ("rust29h-handoff-fails", &[PLAIN, BROWSER_FAILS, HANDOFF]),
    ];
    for (id, files) in cases {
        let h = start_home(id, files);
        for args in PLAIN_FORMS {
            assert_same(&h, args, true, id);
        }
    }
    // The ask that yesterday's failed probe left open closes when the probe
    // passes today.
    let h = start_home("rust29h-handoff-marker", &[PLAIN, BROWSER_MARKER, HANDOFF]);
    after_one_start(&h);
    home_file(&h, ".synth-signed-in", "");
    for args in PLAIN_FORMS {
        assert_same(&h, args, true, "marker");
    }
}

#[test]
fn day_start_refuses_a_bad_quote_before_touching_the_handoff() {
    strict(NOW);
    let files = &[
        PLAIN,
        NO_PROBE,
        (
            "day/handoff-2026-11-19.json",
            r#"{"day":"2026-11-19","items":[{"id":"h-closed","section":"prs","value":"Synthetic closed review","recheck":"sh -c 'exit 1'"},{"id":"h-broken","section":"prs","value":"Synthetic broken recheck","recheck":"sh -c 'exit 1"}]}"#,
        ),
    ];
    let h = start_home("rust29h-handoff-bad-quote", files);
    assert_refused_unwritten(&h, PLAIN_FORMS[0], "an unclosed handoff recheck quote");
}

const CHECKOUT_STEP: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nwork_steps:\n- step: /synth-notes\n  uses: [checkout:~/synth-other, checkout:/nonexistent-synthetic]\n",
);
const CHECKOUT_SETTING: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nwork_checkouts: [careerbrew, ~/synth-other]\n",
);
const CHECKOUT_ONLY_OTHER: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nwork_checkouts: [~/synth-other]\nwork_steps:\n- step: /synth-notes\n  uses: [checkout:~/synth-other]\n",
);

/// A second checkout: a step's `checkout:` uses, the `work_checkouts`
/// setting (with careerbrew's own left out too), a duplicate remote, and
/// the labels an agent sees instead of the folder names.
#[test]
fn day_start_reads_every_checkout_natively() {
    strict(NOW);
    let cases: [(&'static str, Files, &str); 4] = [
        (
            "rust29h-checkout-step",
            &[PLAIN, CHECKOUT_STEP],
            "https://github.com/synth-owner/synth-notes.git",
        ),
        (
            "rust29h-checkout-setting",
            &[PLAIN, CHECKOUT_SETTING],
            "https://github.com/Synth-Owner/careerbrew/",
        ),
        ("rust29h-checkout-only", &[PLAIN, CHECKOUT_ONLY_OTHER], ""),
        (
            "rust29h-checkout-sealed",
            &[CHECKOUT_SETTING],
            "ssh://git@github.com/synth-owner/careerbrew.git",
        ),
    ];
    for (id, files, url) in cases {
        let mut h = start_home(id, files);
        home_file(&h, "synth-other/README.md", "synthetic\n");
        let other = std::fs::canonicalize(h.home.join("synth-other")).unwrap();
        with_env(&mut h, "FAKE_OTHER", &other.display().to_string());
        with_env(&mut h, "FAKE_OTHER_URL", url);
        for args in PLAIN_FORMS {
            assert_same(&h, args, true, id);
        }
    }
}

/// A fake `launchctl`: the launchd PATH and the GitHub token; with
/// `SYNTH_BAD_LAUNCHD` set, output that does not decode.
const LAUNCHCTL: &str = r#"if [ -n "$SYNTH_BAD_LAUNCHD" ]; then printf '\377\n'; exit 0; fi
case "$2" in
PATH) echo /usr/bin:/bin ;;
GITHUB_TOKEN) echo synthetic-launchd-token ;;
*) exit 1 ;;
esac"#;

const MCP_URLS: &str = r#"{"mcpServers": {"a-bracket": {"url": "http://[::1]:9/mcp"}, "b-userinfo": {"url": "https://synth@api.githubcopilot.com/mcp/", "headers": {"Authorization": "Bearer ${GITHUB_TOKEN}"}}, "c-port": {"url": "http://LOCALHOST:9/mcp"}, "d-future": {"url": "https://[v1.synth]/mcp"}}}"#;
const MCP_BAD_PORT: &str = r#"{"mcpServers": {"a-port": {"url": "http://localhost:99999/mcp"}}}"#;
const MCP_BAD_BRACKET: &str = r#"{"mcpServers": {"a-bracket": {"url": "http://[::1/mcp"}}}"#;
const MCP_PLAIN: &str = r#"{"mcpServers": {"shell": {"command": "sh"}}}"#;
const CODEX: &str = "# synthetic\nmodel = \"synthetic\"\n\n[mcp_servers.docs]\ncommand = \"sh\"\nargs = [\n  \"-c\",\n  \"true\",\n]\nenv = { SYNTH = \"1\" }\n\n[mcp_servers.\"loop back\"]\nurl = '''http://127.0.0.1:9/mcp'''\nenabled = true\n\n[[profiles]]\nname = \"synthetic\"\n";
const CODEX_BROKEN: &str = "[mcp_servers.docs\ncommand = \"sh\"\n";

/// The answers are recorded on macOS, the only system with MCP rows. On
/// another system the command must serve the same answer without those rows.
fn assert_without_mcp_rows(h: &Home, args: &[&str], label: &str) {
    let case = oracle::replay_case(h, args, label);
    let want = &case["python"];
    let strings =
        |v: &serde_json::Value| -> Vec<String> { serde_json::from_value(v.clone()).unwrap() };
    let text = want["stdout"].as_str().unwrap();
    let traps = |events: &[String]| -> usize {
        let events = events.concat();
        let tail = events.split("traps\": ").nth(1).unwrap();
        tail.split(';').next().unwrap().parse().unwrap()
    };
    let recorded_traps = traps(&strings(&want["events"]));
    let is_mcp = |check: &serde_json::Value| check.as_str().unwrap().starts_with("mcp ");
    let (stdout, dropped) = if args.contains(&"--json") {
        let mut answer: serde_json::Value = serde_json::from_str(text).unwrap();
        let rows = answer["preflight"].as_array_mut().unwrap();
        let before = rows.len();
        rows.retain(|row| !is_mcp(&row["check"]));
        let dropped = before - rows.len();
        (answer, dropped)
    } else {
        let (mcp, rest): (Vec<_>, Vec<_>) = text
            .split_inclusive('\n')
            .partition(|line| line.starts_with("  trap  mcp "));
        let count = |n: usize| format!("; {n} shell trap(s);");
        let rest = rest.concat();
        assert!(rest.contains(&count(recorded_traps)), "{label}: {rest}");
        let rest = rest.replace(&count(recorded_traps), &count(recorded_traps - mcp.len()));
        (rest.into(), mcp.len())
    };
    assert!(dropped > 0, "{label}: record the MCP rows on macOS");
    let direct = observe(h, args, &Side::Native);
    let served = if args.contains(&"--json") {
        serde_json::from_str(&direct.stdout).unwrap()
    } else {
        serde_json::Value::from(direct.stdout)
    };
    assert_eq!(direct.code, Some(0), "{label}");
    assert_eq!(served, stdout, "{label}: {args:?}");
    assert_eq!(
        traps(&direct.events),
        recorded_traps - dropped,
        "{label}: {args:?}"
    );
    // The day record holds the rows too, so only its size and hash differ.
    let names = |files: Vec<String>| -> Vec<String> {
        let name = |line: String| line.rsplitn(3, ' ').last().unwrap().to_string();
        files.into_iter().map(name).collect()
    };
    assert_eq!(
        names(direct.files),
        names(strings(&want["files"])),
        "{label}: {args:?}"
    );
}

/// The MCP rows (macOS only; elsewhere both sides print none): bracketed,
/// userinfo and port URLs, a URL or port `urlsplit` refuses, launchd
/// output that does not decode, and Codex TOML beyond plain tables.
#[test]
fn day_start_reads_wider_mcp_configs_natively() {
    strict(NOW);
    let cases: [(&'static str, Option<&str>, Option<&str>, bool); 6] = [
        ("rust29h-mcp-urls", Some(MCP_URLS), None, false),
        ("rust29h-mcp-bad-port", Some(MCP_BAD_PORT), None, false),
        (
            "rust29h-mcp-bad-bracket",
            Some(MCP_BAD_BRACKET),
            None,
            false,
        ),
        ("rust29h-mcp-bad-launchd", Some(MCP_PLAIN), None, true),
        ("rust29h-mcp-codex", None, Some(CODEX), false),
        ("rust29h-mcp-codex-broken", None, Some(CODEX_BROKEN), false),
    ];
    for (id, claude, codex, bad) in cases {
        let mut h = start_home(id, &[PLAIN, NO_PROBE]);
        fake_tools(
            &mut h,
            &[
                ("git", GIT),
                ("uv", "exit 0"),
                ("bash", "exit 0"),
                ("launchctl", LAUNCHCTL),
                ("gh", "echo synthetic-cli-token"),
            ],
        );
        if bad {
            with_env(&mut h, "SYNTH_BAD_LAUNCHD", "1");
        }
        // Both configs live outside the restored data snapshot.
        h.fixture = serde_json::to_string(&(&h.fixture, claude, codex)).unwrap();
        if let Some(body) = claude {
            let config = h._dir.path().join("claude-config.json");
            std::fs::write(&config, body).unwrap();
            with_env(
                &mut h,
                "CAREERBREW_CLAUDE_CONFIG",
                &config.display().to_string(),
            );
        }
        if let Some(body) = codex {
            let config = h._dir.path().join("codex-config.toml");
            std::fs::write(&config, body).unwrap();
            with_env(
                &mut h,
                "CAREERBREW_CODEX_CONFIG",
                &config.display().to_string(),
            );
        }
        for args in PLAIN_FORMS {
            if cfg!(target_os = "macos") {
                assert_same(&h, args, true, id);
            } else {
                assert_without_mcp_rows(&h, args, id);
            }
        }
    }
}

/// What still goes to Python: a PM-update promise, a checkout path pathlib
/// would normalize, a TOML date.
#[test]
fn day_start_still_refuses_the_rest() {
    strict(NOW);
    let args = ["day", "start", "--json"];
    let h = start_home(
        "rust29h-refuse-pm",
        &[
            PLAIN,
            NO_PROBE,
            (
                "work/projects.yaml",
                "projects:\n  synth-gamma:\n    title: Synthetic gamma\n    promise:\n      text: synthetic\n      source: pm-update\n",
            ),
        ],
    );
    assert_refused(&h, &args, "pm promise");
    let h = start_home(
        "rust29h-refuse-relative",
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nwork_steps:\n- step: /synth-notes\n  uses: [checkout:synth-relative]\n",
            ),
        ],
    );
    assert_refused(&h, &args, "relative checkout");
    if cfg!(target_os = "macos") {
        let mut h = start_home("rust29h-refuse-toml-date", &[PLAIN, NO_PROBE]);
        let config = h._dir.path().join("codex-config.toml");
        std::fs::write(
            &config,
            "[mcp_servers.docs]\ncommand = \"sh\"\nsince = 2026-11-20\n",
        )
        .unwrap();
        with_env(
            &mut h,
            "CAREERBREW_CODEX_CONFIG",
            &config.display().to_string(),
        );
        assert_refused(&h, &args, "toml date");
    }
}
