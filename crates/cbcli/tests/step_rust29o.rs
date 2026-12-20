//! rust-29o: `day run` natively, the text form and `--json` with its
//! `start_of_day`, in the plain day start home: parity against the Python
//! CLI in synthetic homes, with no Python behind the native binary
//! (`CAREERBREW_NATIVE_PYTHON=/nonexistent/python`). Cases: a plain and a
//! sealed home, work steps with an order, a corporate machine, a
//! `/work` argument, today's rows, a question record, handled items, a
//! saved day start (with a failed sign-in probe too), and a second
//! checkout an agent sees only as its label.
mod common;

use common::*;

/// The synthetic files one case writes into its home.
type Files = &'static [(&'static str, &'static str)];

const NOW: &str = "2026-11-20T09:00:00";
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");
const FORMS: [&[&str]; 2] = [&["day", "run", "--json"], &["day", "run"]];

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
fn run_home(id: &'static str, files: Files) -> Home {
    use std::os::unix::fs::PermissionsExt;
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    fake_tools(
        &mut h,
        &[("git", GIT), ("uv", "exit 0"), ("bash", "exit 0")],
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

/// Runs Python commands once each and keeps the result as the state every
/// later run restores.
fn after(h: &Home, commands: &[&[&str]]) {
    for args in commands {
        restore(h);
        let done = python(h, args)
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap();
        assert!(done.status.success(), "{args:?}: {done:?}");
        let _ = std::fs::remove_file(h.data.join("logs/events.jsonl"));
        let live = h.home.parent().unwrap();
        let snap = live.with_file_name("snap");
        std::fs::remove_dir_all(&snap).unwrap();
        copy_tree(live, &snap);
    }
}

const NO_STEPS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const STEPS: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nwork_steps:\n- step: /synth-browse\n  uses: [browser:shared]\n- /synth-plain\n- step: /synth-scoped\n  scope: [src]\n  after: [/synth-plain]\n",
);
const PROBE_FAILS: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nwork_signin_probe: sh -c 'exit 3'\nwork_steps:\n- step: /synth-browse\n  uses: [browser:shared]\n- /synth-plain\n",
);
const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\n");

/// The plan before any day start: plain and sealed homes, ordered steps
/// and a corporate machine.
#[test]
fn day_run_prints_the_plan_natively() {
    strict(NOW);
    let cases: [(&'static str, Files); 4] = [
        ("rust29o-plain", &[PLAIN, NO_STEPS]),
        ("rust29o-sealed", &[NO_STEPS]),
        ("rust29o-steps", &[PLAIN, STEPS]),
        ("rust29o-corporate", &[PLAIN, NO_STEPS, CORPORATE]),
    ];
    for (id, files) in cases {
        let h = run_home(id, files);
        for args in FORMS {
            assert_same(&h, args, true, id);
        }
    }
}

/// The `/work` argument picks a track, or is refused on a corporate
/// machine; a pass-through word keeps the machine's tracks.
#[test]
fn day_run_reads_the_work_argument_natively() {
    strict(NOW);
    let cases: [(&'static str, Files, &str); 5] = [
        ("rust29o-arg-learn", &[PLAIN, NO_STEPS], " Learn: rust "),
        (
            "rust29o-arg-refused",
            &[PLAIN, NO_STEPS, CORPORATE],
            "indie",
        ),
        ("rust29o-arg-review", &[PLAIN, NO_STEPS], "review"),
        ("rust29o-arg-plan", &[PLAIN, NO_STEPS], " Plan: roadmap "),
        (
            "rust29o-arg-plan-refused",
            &[PLAIN, NO_STEPS, CORPORATE],
            "plan",
        ),
    ];
    for (id, files, argument) in cases {
        let mut h = run_home(id, files);
        with_env(&mut h, "CAREERBREW_WORK_ARGS", argument);
        for args in FORMS {
            assert_same(&h, args, true, id);
        }
    }
}

/// Today's rows: running, blocked with an ask, failed with a class; an
/// open question record; checkouts and PRs a step handled.
#[test]
fn day_run_shows_todays_rows_natively() {
    strict(NOW);
    let cases: [(&'static str, &[&[&str]]); 3] = [
        (
            "rust29o-rows",
            &[
                &["day", "update", "/synth-plain", "--status", "running"],
                &[
                    "day",
                    "update",
                    "/synth-browse",
                    "--status",
                    "blocked",
                    "--needs-you",
                    "synthetic ask",
                ],
                &[
                    "day",
                    "update",
                    "/synth-scoped",
                    "--status",
                    "failed",
                    "--error-class",
                    "tool",
                ],
            ],
        ),
        (
            "rust29o-question",
            &[&[
                "day",
                "question",
                "add",
                "/synth-plain",
                "synthetic question?",
                "--option",
                "a",
                "--option",
                "b",
                "--pick",
                "a",
                "--recheck",
                "true",
            ]],
        ),
        (
            "rust29o-handled",
            &[&[
                "day",
                "update",
                "/synth-plain",
                "--handled",
                "checkout:/nonexistent-synthetic",
                "--handled",
                "pr:synth-owner/synth-repo#3",
            ]],
        ),
    ];
    for (id, commands) in cases {
        let h = run_home(id, &[PLAIN, STEPS]);
        after(&h, commands);
        for args in FORMS {
            assert_same(&h, args, true, id);
        }
    }
}

/// After a day start: the saved start record, and a failed sign-in probe
/// that moves the sign-in steps last and opens its question.
#[test]
fn day_run_reads_the_saved_day_start_natively() {
    strict(NOW);
    let cases: [(&'static str, Files); 2] = [
        ("rust29o-started", &[PLAIN, STEPS]),
        ("rust29o-probe-failed", &[PLAIN, PROBE_FAILS]),
    ];
    for (id, files) in cases {
        let h = run_home(id, files);
        after(&h, &[&["day", "start", "--json"]]);
        for args in FORMS {
            assert_same(&h, args, true, id);
        }
    }
}

const CHECKOUT_STEP: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nwork_steps:\n- step: /synth-notes\n  uses: [checkout:~/synth-other, checkout:/nonexistent-synthetic]\n",
);
const CHECKOUT_SETTING: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nwork_checkouts: [careerbrew, ~/synth-other]\n",
);

/// A second checkout: a step's `checkout:` uses or the `work_checkouts`
/// setting, a duplicate remote, before and after a day start; the agent
/// sees each one as its label.
#[test]
fn day_run_labels_every_checkout_natively() {
    strict(NOW);
    let cases: [(&'static str, Files, &str); 2] = [
        (
            "rust29o-checkout-step",
            &[PLAIN, CHECKOUT_STEP],
            "https://github.com/synth-owner/synth-notes.git",
        ),
        (
            "rust29o-checkout-setting",
            &[PLAIN, CHECKOUT_SETTING],
            "https://github.com/Synth-Owner/careerbrew/",
        ),
    ];
    for (id, files, url) in cases {
        let mut h = run_home(id, files);
        // The live home and the copy every run restores.
        let snap = h.home.parent().unwrap().with_file_name("snap");
        for at in [h.home.join("synth-other"), snap.join("home/synth-other")] {
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("README.md"), "synthetic\n").unwrap();
        }
        let other = std::fs::canonicalize(h.home.join("synth-other")).unwrap();
        with_env(&mut h, "FAKE_OTHER", &other.display().to_string());
        with_env(&mut h, "FAKE_OTHER_URL", url);
        for args in FORMS {
            assert_same(&h, args, true, id);
        }
        after(&h, &[&["day", "start", "--json"]]);
        for args in FORMS {
            assert_same(&h, args, true, id);
        }
    }
}

/// What still goes to Python: a terminal or redaction run is not served
/// here, nor a PM-update promise or a relative checkout.
#[test]
fn day_run_still_refuses_the_rest() {
    strict(NOW);
    let args = ["day", "run", "--json"];
    let h = run_home(
        "rust29o-refuse-pm",
        &[
            PLAIN,
            NO_STEPS,
            (
                "work/projects.yaml",
                "projects:\n  synth-gamma:\n    title: Synthetic gamma\n    promise:\n      text: synthetic\n      source: pm-update\n",
            ),
        ],
    );
    assert_refused(&h, &args, "pm promise");
    let h = run_home(
        "rust29o-refuse-relative",
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nwork_steps:\n- step: /synth-notes\n  uses: [checkout:synth-relative]\n",
            ),
        ],
    );
    assert_refused(&h, &args, "relative checkout");
}

/// Issue #1167: `day run` triggers `dotfiles maintenance work-session`
/// without waiting on a personal machine, refuses on a corporate machine,
/// and never retries a failed receipt before seven days have elapsed.
#[test]
fn day_run_triggers_weekly_maintenance_like_python() {
    strict(NOW);
    let calls_of = |h: &Home| h._dir.path().join("dotfiles-calls");
    let calls_text = |h: &Home| std::fs::read_to_string(calls_of(h)).unwrap_or_default();
    let with_dotfiles = |h: &mut Home| {
        let body = format!(
            "printf '%s\\n' \"$*\" >> '{}'\nsleep 2\n",
            calls_of(h).display()
        );
        fake_tools(
            h,
            &[
                ("git", GIT),
                ("uv", "exit 0"),
                ("bash", "exit 0"),
                ("dotfiles", &body),
            ],
        );
    };

    // Personal machine: both forms match Python and spawn the slow entry point without waiting.
    let mut h = run_home("rust29o-maint-personal", &[PLAIN, NO_STEPS]);
    with_dotfiles(&mut h);
    for args in FORMS {
        assert_same(&h, args, true, "personal maintenance");
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while calls_text(&h).lines().count() < 6 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // Three sides (Python, native, console script) times two forms (`--json` and text).
    assert_eq!(
        calls_text(&h).lines().collect::<Vec<_>>(),
        ["maintenance work-session"; 6]
    );

    // Corporate machine: no call at all.
    let mut h = run_home("rust29o-maint-corporate", &[PLAIN, NO_STEPS, CORPORATE]);
    with_dotfiles(&mut h);
    for args in FORMS {
        assert_same(&h, args, true, "corporate maintenance refused");
    }
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(
        calls_text(&h),
        "",
        "a corporate machine never calls dotfiles maintenance"
    );

    // A failed receipt inside seven days names the explicit retry and spawns nothing.
    let mut h = run_home("rust29o-maint-failed", &[PLAIN, NO_STEPS]);
    with_dotfiles(&mut h);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let receipt = format!(
        "{{\"attempted\": {now}, \"successful\": 0, \"next_eligible\": {}, \"status\": \"failed\"}}",
        now + 604800
    );
    let snap = h.home.parent().unwrap().with_file_name("snap");
    for home in [h.home.clone(), snap.join("home")] {
        let dir = home.join(".local/state/dotfiles/maintenance");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("receipt.json"), &receipt).unwrap();
    }
    for args in FORMS {
        assert_same(&h, args, true, "failed receipt waits for explicit retry");
    }
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(
        calls_text(&h),
        "",
        "a failed pass is not retried on session start"
    );
}
