//! rust-29o: `day run` natively, the text form and `--json` with its
//! `start_of_day`, in the plain day start home: parity against the Python
//! CLI in synthetic homes, with no Python behind the native binary
//! (`CAREERBREW_NATIVE_PYTHON=/nonexistent/python`). Cases: a plain and a
//! sealed home, work steps with an order, a corporate machine, a
//! `/work` argument, today's rows, a question record, handled items, a
//! saved day start (with a failed sign-in probe too), and a second
//! checkout an agent sees only as its label.
mod common;
#[path = "common/day_home.rs"]
mod day_home;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
pub mod seed;
#[path = "python_need/used.rs"]
mod used;
use oracle::{assert_same, prepare_setup};

use common::*;

/// The synthetic files one case writes into its home.
type Files = &'static [(&'static str, &'static str)];

const NOW: &str = "2026-11-20T09:00:00";
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");
const FORMS: [&[&str]; 2] = [&["day", "run", "--json"], &["day", "run"]];

/// A home with the fake git, uv and bash, a ready launcher and no Python
/// behind the native binary.
fn run_home(id: &'static str, files: Files) -> Home {
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    day_home::day_tools(&mut h);
    h
}

/// The used home (`python_need/used.rs`) with the same fake tools.
fn used_home(id: &'static str) -> Home {
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[&["init"]],
        files: &[],
    });
    used::fill(&h);
    day_home::day_tools(&mut h);
    h
}

/// A home in daily use (#1995): the start and the run read the records of
/// other features, count the session crons and name the job search.
#[test]
fn day_start_and_run_serve_the_used_home() {
    strict("2026-12-03T10:00:00");
    let h = used_home("rust29o-used");
    for args in [
        &["day", "start"][..],
        &["day", "start", "--json"],
        &["day", "run"],
        &["day", "run", "--json"],
    ] {
        assert_same(&h, args, true, "used");
    }
}

/// Writes one more file into a used home and keeps it in the snapshot.
fn put(h: &Home, rel: &str, text: &str) {
    restore(h);
    let keys = |create| careerbrew_vault::synthetic::key_for_data(&h.data, h.key.as_ref(), create);
    careerbrew_vault::store::Store::new(&h.data, true, &keys)
        .write_text(&h.data.join(rel), text)
        .unwrap();
    seed::snapshot(h);
}

/// With no search start set, a goal ahead or undated names the job search.
#[test]
fn day_start_finds_the_job_search_through_goals() {
    strict("2026-12-03T10:00:00");
    let h = used_home("rust29o-used-goals");
    put(
        &h,
        "jobs/search.json",
        r#"{"cap_hours_week": 8.0, "hours_per_week": 6.0}"#,
    );
    for args in [&["day", "start", "--json"][..], &["day", "run", "--json"]] {
        assert_same(&h, args, true, "goals");
    }
}

/// The project names of a home, in the order of the file.
fn project_names(h: &Home) -> Vec<String> {
    let keys = |create| careerbrew_vault::synthetic::key_for_data(&h.data, h.key.as_ref(), create);
    let text = careerbrew_vault::store::Store::new(&h.data, true, &keys)
        .read_text(&h.data.join("work/projects.yaml"), None, false)
        .unwrap()
        .unwrap();
    text.lines()
        .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
        .map(str::to_owned)
        .collect()
}

/// The start records the promises of yesterday's sent update. The projects
/// keep their order, so the inbox after it asks the same questions.
#[test]
fn day_start_reads_the_sent_update_of_the_day_before() {
    strict("2026-12-03T10:00:00");
    let h = used_home("rust29o-used-sent");
    put(
        &h,
        "day/pm-sent-2026-12-02.md",
        "Tomorrow:\n- I will send the sample report.\n",
    );
    let before = project_names(&h);
    assert_same(&h, &["day", "start"], true, "sent");
    restore(&h);
    let done = observe(&h, &["day", "start"], &Side::Native);
    assert_eq!(done.code, Some(0), "{done:?}");
    let after = project_names(&h);
    assert!(after.len() > before.len(), "{after:?}");
    assert_eq!(after[..before.len()], before[..]);
}

/// An active goal hook beside a running session cron is a failed check.
#[test]
fn day_start_counts_the_cron_beside_an_active_goal_hook() {
    strict("2026-12-03T10:00:00");
    let mut h = used_home("rust29o-used-cron");
    with_env(&mut h, "CAREERBREW_GOAL_ACTIVE", "1");
    for args in [&["day", "start", "--json"][..], &["day", "run", "--json"]] {
        assert_same(&h, args, true, "cron");
    }
}

/// A goal hook that is off beside a running session cron passes the check.
#[test]
fn day_start_passes_the_cron_beside_a_goal_hook_that_is_off() {
    strict("2026-12-03T10:00:00");
    let mut h = used_home("rust29o-used-cron-off");
    with_env(&mut h, "CAREERBREW_GOAL_ACTIVE", "0");
    for args in [&["day", "start", "--json"][..], &["day", "run", "--json"]] {
        assert_same(&h, args, true, "cron off");
    }
}

/// Python reads more date forms than `YYYY-MM-DD` as a search start, so
/// `day run --json` leaves them to it.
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

#[test]
fn live_records_and_pm_edits_do_not_block_the_plan() {
    strict(NOW);
    let home = run_home(
        "daily-records",
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nlive_source_max_age_minutes: 10080\n",
            ),
            ("work/live/state.json", "{}"),
            ("day/pm-edits.jsonl", "{}\n"),
            ("metrics.jsonl", "{}\n"),
        ],
    );
    for args in [&["day", "run", "--json"][..], &["day", "start"]] {
        assert_same(&home, args, true, "daily records");
    }
}

#[test]
fn an_unavailable_growth_report_leaves_the_plan_intact() {
    strict(NOW);
    const GOAL: &str =
        "queue: [{id: grow1, title: Learn, kind: grow, topics: [testing], minutes_per_day: 30}]\n";
    let mut home = run_home(
        "growth-missing",
        &[
            PLAIN,
            NO_STEPS,
            CORPORATE,
            ("goals.yaml", GOAL),
            ("metrics.jsonl", "{}\n"),
        ],
    );
    with_env(
        &mut home,
        "CAREERBREW_NATIVE_BIN",
        "/nonexistent/growth-helper",
    );
    // The console harness replaces CAREERBREW_NATIVE_BIN with a working
    // launcher. Compare the two programs with the same missing path.
    let want = oracle::control(&home, FORMS[0]);
    let mut got = observe(&home, FORMS[0], &Side::Native);
    got.stdout = before_session_contract(&got.stdout);
    assert_eq!(got, want);
    assert_eq!(got.code, Some(0));
    assert!(got
        .stdout
        .contains("The growth report needs careerbrew-native"));
}

#[test]
fn a_dependency_loop_names_both_steps() {
    strict(NOW);
    const CYCLE: &str = "timezone: Etc/UTC\nwork_steps: [{step: /x, scope: a, after: /y}, {step: /y, scope: b, after: /x}]\n";
    let home = run_home("cycle", &[PLAIN, ("settings.yaml", CYCLE)]);
    let (got, _) = oracle::compare_live(&home, &["day", "run"], true, "dependency loop");
    assert_eq!(got.code, Some(2));
    assert!(got.stdout.contains("/x, /y wait for each other"));
}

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

/// A probe the shell cannot split sends the text `day run` to the older
/// path, which words a personal machine only.
#[test]
fn day_run_never_calls_another_role_personal() {
    strict(NOW);
    const BAD_PROBE: (&str, &str) = (
        "settings.yaml",
        "timezone: Etc/UTC\nwork_signin_probe: \"'\"\nwork_steps:\n- /synth-plain\n",
    );
    let cases: [(&'static str, Files); 2] = [
        ("rust29o-role-corporate", &[PLAIN, BAD_PROBE, CORPORATE]),
        (
            "rust29o-role-number",
            &[PLAIN, BAD_PROBE, ("machine.yaml", "role: 5\n")],
        ),
    ];
    for (id, files) in cases {
        let h = run_home(id, files);
        assert_refused(&h, &["day", "run"], id);
    }
    // The control: the same home with no role is served.
    let h = run_home("rust29o-role-none", &[PLAIN, BAD_PROBE]);
    assert_same(&h, &["day", "run"], true, "rust29o-role-none");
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

/// What still goes to Python: a PM-update promise or a relative checkout.
/// A terminal is served (`step_day_run_tty.rs`).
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

#[path = "common/dispatch.rs"]
mod dispatch;
