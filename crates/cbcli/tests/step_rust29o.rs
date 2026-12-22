//! rust-29o: `day run` natively, the text form and `--json` with its
//! `start_of_day`, in the plain day start home: parity against the Python
//! CLI in synthetic homes, with no Python behind the native binary
//! (`CAREERBREW_NATIVE_PYTHON=/nonexistent/python`). Cases: a plain and a
//! sealed home, work steps with an order, a corporate machine, a
//! `/work` argument, today's rows, a question record, handled items, a
//! saved day start (with a failed sign-in probe too), and a second
//! checkout an agent sees only as its label.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
pub mod seed;
use oracle::{assert_same, prepare_setup};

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
    // Native workday steps resolve workflows from their build checkout.
    // Each side must validate its own sources before we normalize the paths.
    let built = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    h.aliases.push((built.display().to_string(), "<repo>"));
    if built != repo() {
        // The pinned console supplies its own root. Restore the native
        // build root so public_about can validate the compiled step paths.
        let launcher = h._dir.path().join("day-run");
        std::fs::write(
            &launcher,
            r#"#!/bin/sh
export CAREERBREW_NATIVE_REPO="$BUILD_ROOT"
exec "$DAY_BIN" "$@"
"#,
        )
        .unwrap();
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
        with_env(&mut h, "BUILD_ROOT", built.to_str().unwrap());
        with_env(&mut h, "DAY_BIN", BIN);
        h.console_bin = launcher;
    }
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

/// Runs setup commands once each and keeps the result as the state every
/// later run restores.
fn after(h: &Home, commands: &[&[&str]]) {
    restore(h);
    let build = || {
        for args in commands {
            let done = oracle::setup_command(h, args).output().unwrap();
            assert!(done.status.success(), "{args:?}: {done:?}");
        }
    };
    if commands[0].starts_with(&["day", "start"]) {
        build();
    } else {
        seed::seed(h, serde_json::json!(commands), build);
    }
    seed::snapshot(h);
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
    let cases: [(&'static str, Files, &str); 8] = [
        ("rust29o-arg-learn", &[PLAIN, NO_STEPS], " Learn: rust "),
        (
            "rust29o-arg-refused",
            &[PLAIN, NO_STEPS, CORPORATE],
            "indie",
        ),
        (
            "rust29o-unicode",
            &[PLAIN, NO_STEPS],
            "\u{3000}Learn:\u{a0}café 🦀\u{1f}",
        ),
        (
            "rust29o-multiline",
            &[PLAIN, NO_STEPS],
            "\nPLAN!\nétape 1\nétape 2\r\n",
        ),
        (
            "rust29o-refused-unicode",
            &[PLAIN, NO_STEPS, CORPORATE],
            "\u{1c}Study\u{1d}日本語",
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

/// #333, #395 and #437. Check what the agent receives, including the
/// instructions shared with the command, the skill and the behavior evals.
#[test]
fn day_run_session_instructions() {
    strict(NOW);
    let h = run_home("rust29o-session", &[PLAIN, NO_STEPS]);
    let result = observe(&h, FORMS[0], &Side::Native);
    assert_eq!(result.code, Some(0));
    let plan: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let sessions = plan["sessions"].as_str().unwrap();
    for phrase in [
        "full scope",
        "one at a time, in order",
        "shipped and verified",
        "foreseeable approvals",
        "each scope item",
    ] {
        assert!(sessions.contains(phrase), "sessions missing {phrase}");
    }
    let skill =
        std::fs::read_to_string(repo().join("skills/careerbrew-work-day/SKILL.md")).unwrap();
    let command = std::fs::read_to_string(repo().join("commands/work.md")).unwrap();
    let stop = "careerbrew day loop stop --id <id>";
    assert_eq!(skill.matches(stop).count(), 1);
    assert!(!skill.contains("careerbrew day loop stop <id>"));
    assert!(plan["end_of_day"]
        .as_array()
        .unwrap()
        .iter()
        .any(|step| step.as_str().unwrap().contains(stop)));

    for (source, text) in [
        ("sessions", sessions),
        ("skill", &skill),
        ("command", &command),
    ] {
        let lower = text.to_lowercase();
        for phrase in [
            "ranked next steps",
            "approve or pick",
            "watch each external wait",
            "unwatched",
            "existing work-day loop",
            "after each subtask",
            "goal status",
            "next goal step",
        ] {
            assert!(lower.contains(phrase), "{source} missing {phrase}");
        }
    }
    for phrase in ["skip quiet projects", "batched ask", "handoff"] {
        assert!(
            sessions.to_lowercase().contains(phrase),
            "sessions missing {phrase}"
        );
    }
}

#[test]
fn project_session_evals_cover_each_instruction() {
    let source =
        std::fs::read_to_string(repo().join("evals/cases/026-project-sessions.yaml")).unwrap();
    let cases: Vec<_> = source
        .split("\n---\n")
        .map(|doc| {
            let value = careerbrew_vault::json_yaml::yaml_read(doc).unwrap();
            careerbrew_setup::value::from_canon(&value)
        })
        .collect();
    for id in [
        "work-day-project-session-next-steps",
        "work-day-project-session-keeps-watching",
        "work-day-project-session-return-to-goal",
    ] {
        let case = cases
            .iter()
            .find(|case| case["id"] == id)
            .unwrap_or_else(|| panic!("missing {id}"));
        assert_eq!(case["skill"], "careerbrew-work-day", "{id}");
        assert!(!case["input"].as_str().unwrap().is_empty(), "{id}");
        assert!(!case["expect"].as_array().unwrap().is_empty(), "{id}");
    }
}
