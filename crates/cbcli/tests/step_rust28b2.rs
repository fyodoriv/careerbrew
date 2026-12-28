//! rust-28b2 native handlers: parity with the Python CLI in synthetic homes
//! for the five commands that read git or machine state. A fake `git` first
//! on `PATH` (`common::fake_tools`) gives the Python, console and native
//! runs the same fixed output, so their results compare byte for byte.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
pub mod seed;
use seed::prepare_setup;
#[path = "common/terminal.rs"]
mod terminal;
use terminal::{assert_same_tty, observe_tty};

use common::*;

/// The route keys these cases cover ("learn.replay.measure", "peer.status",
/// "day.run", "indie.run", "work.collect"), as `parity.rs` checks.
const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    let h = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    if id.starts_with("rust28b2-day-") || id.starts_with("rust28-dayrun-") {
        day_tools(h)
    } else {
        h
    }
}

/// Python listed `commands/work.md` for both sides (#739). It now belongs to
/// the work side only, so the indie sources in a recorded peer answer drop it.
fn assert_same(h: &Home, args: &[&str], must_serve: bool, label: &str) -> bool {
    if !args.starts_with(&["peer", "status"]) {
        return oracle::assert_same(h, args, must_serve, label);
    }
    let mut case = oracle::replay_case(h, args, label);
    // A profile hides terms, so the recorded text has two spellings. The
    // space after the skill keeps the work side's `-day` path.
    let recorded = case["python"]
        .to_string()
        .replace(
            "commands/work.md skills/careerbrew-indie ",
            "skills/careerbrew-indie ",
        )
        .replace(
            "commands/[REDACTED].md skills/careerbrew-[REDACTED] ",
            "skills/careerbrew-[REDACTED] ",
        );
    case["python"] = serde_json::from_str(&recorded).unwrap();
    oracle::compare(&case, &observe(h, args, &Side::Native), must_serve, label)
}

/// A fake git whose `log` prints `log` and whose `rev-parse` prints a commit
/// id when `known` (else exits 1, as `--verify --quiet` does).
fn git(log: &str, known: bool) -> String {
    let rev = if known {
        "echo 1111111111111111111111111111111111111111"
    } else {
        "exit 1"
    };
    format!("case \"$3\" in\nlog) printf '{log}' ;;\nrev-parse) {rev} ;;\n*) exit 1 ;;\nesac")
}

#[test]
fn replay_measure_with_no_squash_merged_pr() {
    strict(NOW);
    let mut h = home("rust28b2-replay", &[ZONE, PLAIN]);
    fake_tools(
        &mut h,
        &[(
            "git",
            &git("aaaa\\tchore: tidy\\nbbbb\\tfix: typo\\n", true),
        )],
    );
    let repo = h.home.display().to_string();
    let args = ["learn", "replay", "measure", "--repo", &repo];
    assert_same(&h, &args, true, "replay text");
    let args = [
        "learn", "replay", "measure", "--repo", &repo, "--json", "--limit", "3",
    ];
    assert_same(&h, &args, true, "replay json");
    let tilde = ["learn", "replay", "measure", "--repo", "~"];
    assert_same(&h, &tilde, true, "replay home folder");
    let other = ["learn", "replay", "measure", "--repo", "~nobody-here"];
    let got = common::observe(&h, &other, &common::Side::Native);
    assert_eq!(got.code, Some(2), "another user's folder");
    assert!(got.stdout.is_empty() && got.events.is_empty());
    let mut h = home("rust28b2-replay-empty", &[ZONE, PLAIN]);
    let repo = h.home.display().to_string();
    let empty = ["learn", "replay", "measure", "--repo", &repo];
    fake_tools(&mut h, &[("git", &git("", true))]);
    assert_same(&h, &empty, true, "replay empty log");
}

/// A fake git for real squash-merged PRs: five small ones, one too big and
/// one with no PR number. `clone` makes the folder; `checkout -q --detach X`
/// records X in `.at` for the fake test runner.
const PR_GIT: &str = r#"if [ "$1" = clone ]; then /bin/mkdir -p "$6"; exit 0; fi
case "$3" in
log) printf 'cccc\tfeat: a (#7)\ndddd\tfix: b (#6)\neeee\tchore: c (#5)\nffff\tfeat: d (#4)\ngggg\tfeat: e  (#3)\nhhhh\tfeat: big (#2)\niiii\tdocs: no pr\n' ;;
rev-parse) echo "parent-of-${4%^}" ;;
checkout) if [ "$4" = -q ]; then printf '%s' "$6" > "$2/.at"; fi ;;
show)
  case "$4:$6$7" in
  --numstat:cccc) printf '3\t1\ttests/test_a.py\n2\t0\tsrc/a.py\n' ;;
  --name-status:*cccc) printf 'A\ttests/test_a.py\nM\tsrc/a.py\n' ;;
  --numstat:dddd) printf '1\t1\tREADME.md\n4\t0\ttests/test_b.py\n' ;;
  --numstat:eeee) printf '5\t5\tsrc/c.py\n-\t-\tdocs/c.png\n' ;;
  --numstat:ffff) printf '1\t0\ttests/unit/test_d.py\n1\t0\tsrc/d.py\n1\t0\ttests/conftest.py\n' ;;
  --numstat:gggg) printf '1\t0\te_test.py\n1\t0\tsrc/e.py\n' ;;
  --numstat:hhhh) printf '400\t200\ttests/test_h.py\n' ;;
  esac ;;
*) exit 1 ;;
esac"#;

/// A fake `python -m pytest`: passes on PR `cccc` and on `gggg`'s parent,
/// else fails with trailing spaces after its last line.
const PR_PYTHON: &str = r#"at=$(cat .at)
if [ "$at" = cccc ] || [ "$at" = parent-of-gggg ]; then echo '1 passed'; exit 0; fi
printf 'FAILED tests/x.py::test_x\n1 failed in 0.01s  \n'; exit 1"#;

#[test]
fn replay_measure_runs_real_prs() {
    strict(NOW);
    let mut h = home("rust28b2-replay-prs", &[ZONE, PLAIN]);
    fake_tools(&mut h, &[("git", PR_GIT), ("py", PR_PYTHON)]);
    let repo = h.home.display().to_string();
    let py = h._dir.path().join("fake-bin/py").display().to_string();
    let args = [
        "learn", "replay", "measure", "--repo", &repo, "--python", &py,
    ];
    assert_same(&h, &args, true, "replay prs text");
    let args = [
        "learn", "replay", "measure", "--repo", &repo, "--python", &py, "--json",
    ];
    assert_same(&h, &args, true, "replay prs json");
    let args = [
        "learn", "replay", "measure", "--repo", &repo, "--python", &py, "--limit", "1",
    ];
    assert_same(&h, &args, true, "replay prs limit");
}

#[test]
fn replay_measure_selects_an_interpreter_before_cloning() {
    strict(NOW);
    let mut h = home("rust28b2-replay-native-only", &[ZONE, PLAIN]);
    let checkout = h._dir.path().join("native-only");
    std::fs::create_dir(&checkout).unwrap();
    with_env(&mut h, "CAREERBREW_NATIVE_REPO", checkout.to_str().unwrap());
    let interpreter = format!(
        r#"if [ "$*" = "-m pytest --version" ]; then exit 0; fi
{}"#,
        PR_PYTHON.replace("$(cat .at)", "$(/bin/cat .at)")
    );
    fake_tools(&mut h, &[("git", PR_GIT), ("explicit", &interpreter)]);
    let bin = h._dir.path().join("fake-bin");
    h.path = bin.to_str().unwrap().to_owned();
    let repo = h.home.display().to_string();
    let args = ["learn", "replay", "measure", "--repo", &repo, "--json"];
    let got = observe(&h, &args, &Side::Native);
    assert_eq!(got.code, Some(2), "{got:?}");
    assert!(got.stdout.contains("pass --python PATH"), "{got:?}");

    let runnable = |args: &[&str]| {
        let got = observe(&h, args, &Side::Native);
        assert_eq!(got.code, Some(0), "{got:?}");
        let result: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
        assert_eq!(result["prs"], 5, "{result}");
        result["runnable"].as_u64().unwrap()
    };
    let explicit = bin.join("explicit");
    // Strict replay rejects execution by interpreter name, even for a stub.
    // Nextest covers the two default names, and both runs cover the override.
    let venv = checkout.join(".venv/bin");
    std::fs::create_dir_all(&venv).unwrap();
    let test_default_names = std::env::var_os("CB_REPLAY_USED").is_none();
    if test_default_names {
        std::os::unix::fs::symlink(&explicit, bin.join("python3")).unwrap();
        assert_eq!(runnable(&args), 1);
    }
    std::os::unix::fs::symlink("/usr/bin/true", venv.join("python")).unwrap();
    if test_default_names {
        assert_eq!(runnable(&args), 0);
    }
    let args = [args.as_slice(), &["--python", explicit.to_str().unwrap()]].concat();
    assert_eq!(runnable(&args), 1);
}

const INDIE_LESSONS: &str = "# Lessons\n\n- [L-indie-1] keep sessions short\n- [L-work-1] adopted: prove each step\n- [L-work-2] Trial: one change at a time\nPeer source reviewed at: 1111111\n";
const WORK_LESSONS: &str = "- [L-work-1] prove each step\n- [L-work-2] one change at a time\n- [L-work-3] check twice\n- [L-indie-1] declined: not for work\n  Peer source reviewed at: 2222222  \n";

fn peer_home(id: &'static str, indie: &str, work: &str, known: bool) -> Home {
    let mut h = home(id, &[ZONE, PLAIN]);
    let root = h._dir.path().join("peer-root");
    for (skill, text) in [("careerbrew-indie", indie), ("careerbrew-work-day", work)] {
        let dir = root.join("skills").join(skill);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("LESSONS.md"), text).unwrap();
    }
    fake_tools(&mut h, &[("git", &git("abc1234\\ndef5678\\n", known))]);
    let root = root.display().to_string();
    with_env(&mut h, "CAREERBREW_PEER_ROOT", &root);
    h
}

#[test]
fn peer_status_with_known_markers() {
    strict(NOW);
    let h = peer_home("rust28b2-peer", INDIE_LESSONS, WORK_LESSONS, true);
    assert_same(&h, &["peer", "status"], true, "peer text");
    add_data(&h, "profile.yaml", "sensitive: [work, indie, sides]\n");
    assert_same(&h, &["peer", "status"], true, "peer text with profile");
    assert_same(&h, &["peer", "status", "--json"], true, "peer json");
    assert_same(&h, &["peer", "status", "--for", "work"], true, "peer work");
    assert_same(
        &h,
        &["peer", "status", "--for", "indie", "--json"],
        true,
        "peer indie json",
    );
    assert_same(
        &h,
        &["peer", "status", "--for", "indie"],
        true,
        "peer indie",
    );
}

/// A fake git for the usual run: `rev-parse` knows a marker when `known`,
/// the peer log prints two commits, and a bet's `--first-parent` log prints
/// outcome and upkeep commits.
fn usual_git(known: bool) -> String {
    let rev = if known {
        "echo 1111111111111111111111111111111111111111"
    } else {
        "exit 1"
    };
    format!(
        "case \"$3\" in\nrev-parse) {rev} ;;\nlog) case \"$4\" in\n--first-parent) printf '%s\\t%s\\n' 2026-11-19T10:00:00+00:00 'feat: ship it' 2026-11-18T08:00:00+00:00 'docs: notes' 2026-11-17T08:00:00+00:00 'fix(core)!: bug' ;;\n*) printf 'abc1234\\ndef5678\\n' ;;\nesac ;;\n*) exit 1 ;;\nesac"
    )
}

/// Writes a data file into the home and its snapshot (each run restores
/// the snapshot).
fn add_data(h: &Home, rel: &str, text: &str) {
    let snap = h.home.parent().unwrap().with_file_name("snap");
    for root in [h.data.clone(), snap.join("data")] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// An open trial, a work-day history and one live indie bet with logged days.
fn add_records(h: &Home) {
    let snap = h.home.parent().unwrap().with_file_name("snap");
    for root in [h.home.clone(), snap.join("home")] {
        std::fs::create_dir_all(root.join("bet-repo")).unwrap();
    }
    add_data(
        h,
        "peer/experiments.jsonl",
        "{\"id\": \"x-work-1\", \"side\": \"work\", \"change\": \"check twice before each step\", \"metric\": \"step_fail_rate\", \"lesson\": \"L-indie-1\", \"started\": \"2026-11-15T09:00:00+00:00\", \"baseline\": 0.2, \"closed\": \"\", \"value\": null, \"verdict\": \"\"}\n",
    );
    add_data(
        h,
        "day/work-history.json",
        "{\"days\": {\"2026-11-19\": {\"build\": {\"status\": \"done\", \"seconds\": 120}, \"lint\": {\"status\": \"failed\", \"seconds\": 30}}, \"2026-11-18\": {\"build\": {\"status\": \"done\", \"seconds\": 181}, \"lint\": {\"status\": \"blocked\"}}, \"2026-10-01\": {\"build\": {\"status\": \"failed\"}}}}\n",
    );
    let bet = h.home.join("bet-repo").display().to_string();
    add_data(
        h,
        "indie/bets.yaml",
        &format!("bets:\n  demo:\n    state: active\n    path: {bet}\n  gone:\n    state: killed\n    path: /nonexistent\n"),
    );
    add_data(
        h,
        "indie/days.jsonl",
        "{\"id\": \"2026-11-19:demo\", \"day\": \"2026-11-19\", \"bet\": \"demo\", \"hours\": 2.5, \"asks\": 1, \"session\": \"\"}\n{\"id\": \"2026-11-18:demo\", \"day\": \"2026-11-18\", \"bet\": \"demo\", \"hours\": 1}\n",
    );
}

const FORMS: &[&[&str]] = &[
    &["peer", "status"],
    &["peer", "status", "--json"],
    &["peer", "status", "--for", "work", "--json"],
    &["peer", "status", "--for", "indie"],
];

#[test]
fn peer_status_with_an_unknown_or_missing_marker() {
    strict(NOW);
    let mut h = peer_home("rust28b2-peer-unknown", INDIE_LESSONS, WORK_LESSONS, false);
    fake_tools(&mut h, &[("git", &usual_git(false))]);
    for args in FORMS {
        assert_same(&h, args, true, "peer unknown marker");
    }
    let mut h = peer_home(
        "rust28b2-peer-nomark",
        "- [L-indie-1] a rule\n",
        WORK_LESSONS,
        true,
    );
    fake_tools(&mut h, &[("git", &usual_git(true))]);
    for args in FORMS {
        assert_same(&h, args, true, "peer no marker");
    }
}

#[test]
fn peer_status_with_a_trial_history_and_bets() {
    strict(NOW);
    for known in [true, false] {
        let mut h = peer_home("rust28b2-peer-records", INDIE_LESSONS, WORK_LESSONS, known);
        fake_tools(&mut h, &[("git", &usual_git(known))]);
        add_records(&h);
        for args in FORMS {
            assert_same(&h, args, true, "peer records");
        }
    }
}

#[test]
fn peer_status_reads_this_checkouts_lessons() {
    strict(NOW);
    let mut h = home("rust28b2-peer-repo", &[ZONE, PLAIN]);
    fake_tools(&mut h, &[("git", &usual_git(false))]);
    for args in FORMS {
        assert_same(&h, args, true, "peer repo root");
    }
}

#[test]
fn peer_status_refuses_a_record_python_raises_on() {
    strict(NOW);
    let mut h = peer_home("rust28b2-peer-bad", INDIE_LESSONS, WORK_LESSONS, true);
    fake_tools(&mut h, &[("git", &usual_git(true))]);
    add_data(
        &h,
        "indie/bets.yaml",
        "bets:\n  demo:\n    path: /nonexistent\n",
    );
    let got = common::observe(&h, &["peer", "status"], &common::Side::Native);
    assert_eq!(got.code, Some(2), "peer bet with no state");
    assert!(got.stdout.is_empty() && got.events.is_empty());
}

#[test]
fn day_run_with_a_work_steps_setting_that_is_no_list() {
    strict(NOW);
    for (id, files) in [
        (
            "rust28b2-day-int",
            &[
                ("settings.yaml", "timezone: Etc/UTC\nwork_steps: 5\n"),
                PLAIN,
            ][..],
        ),
        (
            "rust28b2-day-str",
            &[
                ("settings.yaml", "timezone: Etc/UTC\nwork_steps: standup\n"),
                PLAIN,
            ][..],
        ),
        (
            "rust28b2-day-map",
            &[
                ("settings.yaml", "timezone: Etc/UTC\nwork_steps:\n  a: 1\n"),
                PLAIN,
            ][..],
        ),
    ] {
        let h = home(id, files);
        assert_same(&h, &["day", "run"], true, "day.run");
        assert_same(&h, &["day", "run", "--json"], true, "day.run json");
    }
    let h = home(
        "rust28b2-day-list",
        &[
            (
                "settings.yaml",
                "timezone: Etc/UTC\nwork_steps: [standup]\n",
            ),
            PLAIN,
        ],
    );
    // rust-28: a list may now be served by the usual plan run; either way
    // the output must match Python.
    assert_same(&h, &["day", "run"], false, "day.run list");
    // rust-29o: the default plan's JSON is served natively now.
    let h = home("rust28b2-day-none", &[ZONE, PLAIN]);
    assert_same(&h, &["day", "run", "--json"], true, "day.run default");
}

/// rust-28: the usual `day run` (text) in a plan home: careerbrew's own
/// step with its checkout commit, settings steps that are not installed
/// here, an overdue running row, a handled item and an open question.
#[test]
fn day_run_usual_plan() {
    strict(NOW);
    let fresh = home("rust28-dayrun-fresh", &[ZONE, PLAIN]);
    assert_same(&fresh, &["day", "run"], true, "day.run fresh");
    let steps = home(
        "rust28-dayrun-steps",
        &[
            (
                "settings.yaml",
                "timezone: Etc/UTC\nwork_steps:\n- /synth-review\n- step: /synth-ship\n  after: /synth-review\n  timeout: 5\n",
            ),
            PLAIN,
        ],
    );
    assert_same(&steps, &["day", "run"], true, "day.run steps");
    let running = home(
        "rust28-dayrun-running",
        &[
            ZONE,
            PLAIN,
            (
                "day/work-2026-11-20.json",
                "{\"day\": \"2026-11-20\", \"handled\": {\"checkout:/synth/repo\": \"/careerbrew\"}, \"rows\": [{\"at\": \"2026-11-20T01:00:00+00:00\", \"attempt\": 1, \"ended\": \"\", \"error_class\": \"\", \"link\": \"\", \"needs_you\": \"\", \"next\": \"\", \"retry\": false, \"seconds\": null, \"started\": \"2026-11-20T01:00:00+00:00\", \"status\": \"running\", \"step\": \"/careerbrew\", \"summary\": \"\", \"timed_out\": false, \"verify\": \"\"}]}",
            ),
        ],
    );
    assert_same(&running, &["day", "run"], true, "day.run running");
    let asked = prepare_setup(&Setup {
        id: "rust28-dayrun-asked",
        cli: &[&[
            "day",
            "question",
            "add",
            "/careerbrew",
            "pick a reviewer",
            "--option",
            "synth-a",
            "--option",
            "synth-b",
            "--recheck",
            "https://example.com/questions/pick-a-reviewer",
        ]],
        files: &[ZONE, PLAIN],
    });
    let asked = day_tools(asked);
    assert_same(&asked, &["day", "run"], true, "day.run asked");
    // A plugin lock goes to Python (its steps and folders need labels).
    let plugin = home(
        "rust28-dayrun-plugin",
        &[ZONE, PLAIN, ("plugins.lock.json", "{}")],
    );
    assert_refused(&plugin, &["day", "run"], "day.run plugin");
}

const INDIE_SETTINGS: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nindie_roots: /nonexistent-synthetic-a, ,/nonexistent-synthetic-b\nwork_session_cap: many\n",
);

#[test]
fn indie_run_with_no_repos_and_a_word_for_the_session_cap() {
    strict(NOW);
    let h = home("rust28b2-indie", &[INDIE_SETTINGS, PLAIN]);
    assert_same(&h, &["indie", "run"], true, "indie.run");
    assert_same(&h, &["indie", "run", "--json"], true, "indie.run json");
    let h = home(
        "rust28b2-indie-cap",
        &[
            (
                "settings.yaml",
                "timezone: Etc/UTC\nindie_roots: /nonexistent-synthetic-a\n",
            ),
            PLAIN,
        ],
    );
    assert_same(
        &h,
        &["indie", "run", "--json"],
        true,
        "indie.run default cap",
    );
}

/// An income goal that is no number above 0 gets Python's sentence (#2424).
#[test]
fn an_income_goal_that_is_not_above_zero_is_refused() {
    strict(NOW);
    let h = home("rust28b2-goal-refused", &[INDIE_SETTINGS, PLAIN]);
    for monthly in [
        "--monthly=-5",
        "--monthly=-inf",
        "--monthly=inf",
        "--monthly=nan",
    ] {
        let args = ["indie", "goal", "--yes", monthly];
        assert!(assert_same(&h, &args, true, monthly), "{monthly}");
        assert_eq!(oracle::control(&h, &args).code, Some(2), "{monthly}");
    }
}

/// `indie` is personal-only (#849): on a corporate machine both sides refuse
/// with exit 2 and the same text, and no side writes `indie/`.
#[test]
fn indie_run_refuses_on_a_corporate_machine() {
    strict(NOW);
    let h = home(
        "rust28b2-indie-corporate",
        &[INDIE_SETTINGS, PLAIN, ("machine.yaml", "role: corporate\n")],
    );
    for args in [&["indie", "run"][..], &["indie", "run", "--json"]] {
        assert!(
            assert_same(&h, args, true, "indie.run corporate"),
            "{args:?}"
        );
        assert_eq!(oracle::control(&h, args).code, Some(2), "{args:?}");
        for side in [Side::Native, Side::Python, Side::Console] {
            if !oracle::recording() && !matches!(side, Side::Native) {
                continue;
            }
            let seen = observe(&h, args, &side);
            assert!(
                !seen.files.iter().any(|file| file.starts_with("indie")),
                "{args:?}: wrote {:?}",
                seen.files
            );
            assert!(!h.data.join("indie").exists(), "{args:?}: made indie/");
        }
    }
}

/// A fake git for the indie day: each repo's origin is its folder name, and
/// every `--first-parent` log prints two outcomes and one upkeep commit.
const INDIE_GIT: &str = "case \"$3\" in\nremote) echo \"https://example.com/${2##*/}.git\" ;;\nlog) printf '%s\\t%s\\n' 2026-11-19T10:00:00+00:00 'feat: ship it' 2026-11-18T08:00:00+00:00 'docs: notes' 2026-11-17T08:00:00+00:00 'fix(core)!: bug' ;;\n*) exit 1 ;;\nesac";

const FULL: &str =
    "kind: product\n    hypothesis: h\n    metric: m\n    success: 10\n    pivot: 1\n    measure: echo 1\n";

/// Repos under `~/apps` (one two levels down), each a bet in every state.
fn indie_home(id: &'static str, settings: &'static str) -> Home {
    let files: &'static [(&'static str, &'static str)] =
        Box::leak(Box::new([("settings.yaml", settings), PLAIN]));
    let mut h = home(id, files);
    fake_tools(&mut h, &[("git", INDIE_GIT)]);
    let snap = h.home.parent().unwrap().with_file_name("snap");
    let repos = [
        "alpha",
        "beta",
        "gamma",
        "tools",
        "tools2",
        "heldb",
        "paused",
        "group/delta",
    ];
    for root in [h.home.clone(), snap.join("home")] {
        for repo in repos {
            std::fs::create_dir_all(root.join("apps").join(repo).join(".git")).unwrap();
        }
        std::fs::create_dir_all(root.join("apps/.hidden/.git")).unwrap();
        std::fs::write(
            root.join("apps/alpha/TASKS.md"),
            "# Tasks\n\n## P0\n\n- [ ] blocked one\n  - **ID**: a-1\n  - **Blocked by**: a-0\n\n## P1\n\n- [ ] open one\n  - **ID**: a-2\n- [ ] tagged one\n  - **ID**: a-3\n  - **Bet**: alpha\n",
        )
        .unwrap();
        std::fs::write(root.join("apps/tools/TASKS.md"), "- [ ] no id\n").unwrap();
    }
    let apps = h.home.join("apps").display().to_string();
    let bet = |name: &str, state: &str, extra: &str| {
        format!(
            "  {}:\n    state: {state}\n    path: {apps}/{name}\n    {extra}",
            name.rsplit('/').next().unwrap()
        )
    };
    let mut bets = String::from("bets:\n");
    bets.push_str(&bet("alpha", "active", FULL));
    bets.push_str(&bet(
        "beta",
        "active",
        "kind: product\n    hypothesis: h\n    metric: m\n    success: 1\n    pivot: 0\n",
    ));
    bets.push_str(&bet("gamma", "proposed", "kind: ''\n"));
    bets.push_str(&bet("tools", "active", &FULL.replace("product", "enabler")));
    bets.push_str(&bet(
        "tools2",
        "active",
        &FULL.replace("product", "enabler"),
    ));
    bets.push_str(&bet("heldb", "active", FULL));
    bets.push_str(&bet("paused", "paused", FULL));
    bets.push_str(&bet("group/delta", "active", "kind: audience\n"));
    bets.push_str("  gone:\n    state: active\n    path: /nonexistent-synthetic-gone\n");
    add_data(&h, "indie/bets.yaml", &bets);
    add_data(
        &h,
        "indie/days.jsonl",
        "{\"id\": \"2026-11-18:alpha\", \"day\": \"2026-11-18\", \"bet\": \"alpha\", \"hours\": 2, \"asks\": 0, \"session\": \"\"}\n{\"id\": \"2026-11-19:alpha\", \"day\": \"2026-11-19\", \"bet\": \"alpha\", \"hours\": 1.25, \"asks\": 1, \"session\": \"\"}\n{\"id\": \"2026-11-19:paused\", \"day\": \"2026-11-19\", \"bet\": \"paused\", \"hours\": 3, \"asks\": 0, \"session\": \"\"}\n",
    );
    add_data(
        &h,
        "indie/measures.jsonl",
        "{\"bet\": \"heldb\", \"at\": \"2026-11-18T09:00:00+00:00\", \"value\": 0, \"status\": \"PIVOT\"}\n{\"bet\": \"heldb\", \"at\": \"2026-11-19T09:00:00+00:00\", \"value\": 0, \"status\": \"PIVOT\"}\n{\"bet\": \"alpha\", \"at\": \"2026-11-19T09:00:00+00:00\", \"value\": 12, \"status\": \"KEEP\"}\n",
    );
    h
}

#[test]
fn indie_run_ranks_every_bet_and_writes_the_page() {
    strict(NOW);
    let h = indie_home(
        "rust28b2-indie-day",
        "timezone: Etc/UTC\nindie_roots: ~/apps, /nonexistent-synthetic-a\n",
    );
    assert_same(&h, &["indie", "run"], true, "indie day page");
    add_data(&h, "sensitive-terms.txt", "page\nindie\n");
    assert_same(&h, &["indie", "run"], true, "indie summary with terms");
    assert_same(&h, &["indie", "run", "--json"], true, "indie day json");
    let h = indie_home(
        "rust28b2-indie-text",
        "timezone: Etc/UTC\nindie_roots: ~/apps\nrun_pages: false\nwork_session_cap: 2\n",
    );
    add_data(&h, "indie/goal.yaml", "monthly: 5000\nby: '2027-12-31'\n");
    add_data(
        &h,
        "indie/income.jsonl",
        "{\"month\": \"2026-10\", \"amount\": 120.5, \"bet\": \"\"}\n",
    );
    assert_same(&h, &["indie", "run"], true, "indie day text");
}

#[test]
fn work_collect_with_a_source_that_has_no_kind() {
    strict(NOW);
    let h = home(
        "rust28b2-collect",
        &[
            ZONE,
            PLAIN,
            (
                "work/sources.yaml",
                "sources:\n- path: /nonexistent-synthetic\n- kind: git\n",
            ),
        ],
    );
    assert_same(&h, &["work", "collect"], true, "work.collect");
    // A `git` source in a folder that does not exist: the system `git`
    // fails, and both sides record its error (rust-28, #505).
    let mut h = home(
        "rust28b2-collect-git",
        &[
            ZONE,
            PLAIN,
            (
                "work/sources.yaml",
                "sources:\n- kind: git\n  path: /nonexistent-synthetic\n",
            ),
        ],
    );
    no_python(&mut h);
    assert_same(&h, &["work", "collect"], true, "work.collect git");
    // No source at all: run pages on, nothing new (rust-28, #452).
    let h = home("rust28b2-collect-none", &[ZONE, PLAIN]);
    assert_same(&h, &["work", "collect"], true, "work.collect none");
}

/// Settings for the usual `work collect`: run pages off.
const COLLECT: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
const GH_SOURCE: (&str, &str) = (
    "work/sources.yaml",
    "sources:\n- kind: gh\n  author: \"@me\"\n  limit: 5\n",
);

/// A fake `gh` that prints `json` for any arguments (and exits `code`).
fn gh(json: &str, code: i32) -> String {
    format!("printf '%s' '{json}'\nexit {code}")
}

const PRS: &str = r#"[{"number": 7, "title": "fix(api): Design review of latency", "url": "https://example.test/synth/repo/pull/7", "createdAt": "2026-11-18T10:00:00Z", "closedAt": null, "state": "merged", "repository": {"nameWithOwner": "synth/repo"}, "isDraft": false}, {"number": 8, "title": "café notes on an incident", "url": "u8", "createdAt": "2026-11-19T10:00:00Z", "state": "open", "repository": {}, "isDraft": true}]"#;

/// rust-28: the usual `work collect` with `gh` sources: new pull requests
/// appended to the evidence file, the same event rows, and the evidence line.
#[test]
fn work_collect_usual_gh_run() {
    strict(NOW);
    let mut h = home("rust28b2-collect-gh", &[COLLECT, PLAIN, GH_SOURCE]);
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    assert_same(&h, &["work", "collect"], true, "work.collect gh");

    // A stored row with the same version fields stays; one row is new.
    let mut h = home(
        "rust28b2-collect-gh-stored",
        &[
            COLLECT,
            PLAIN,
            GH_SOURCE,
            (
                "work/evidence.jsonl",
                "{\"draft\": false, \"id\": \"pr:synth/repo#7\", \"kind\": \"pr\", \"state\": \"merged\", \"title\": \"fix(api): Design review of latency\"}\n{\"id\": \"note:x\", \"kind\": \"note\", \"title\": \"a note\"}\n",
            ),
        ],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    assert_same(&h, &["work", "collect"], true, "work.collect stored");

    // Two sources that find the same pull requests add each one once.
    let mut h = home(
        "rust28b2-collect-gh-twice",
        &[
            (
                "settings.yaml",
                "timezone: Etc/UTC\nrun_pages: false\nproject_memory_sync: false\n",
            ),
            PLAIN,
            (
                "work/sources.yaml",
                "sources:\n- kind: gh\n- kind: gh\n  limit: \"3\"\n",
            ),
        ],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    assert_same(&h, &["work", "collect"], true, "work.collect twice");

    // `gh` finds nothing.
    let mut h = home("rust28b2-collect-gh-empty", &[COLLECT, PLAIN, GH_SOURCE]);
    fake_tools(&mut h, &[("gh", &gh("[]", 0))]);
    assert_same(&h, &["work", "collect"], true, "work.collect empty");
}

/// rust-28 (#452): the rest of the usual `work collect`: a failing `gh`
/// (its error line, the source error event and exit 1), a stored row a
/// newer copy replaces, run pages on (the default), and a source with a
/// `host`.
#[test]
fn work_collect_gh_failures_pages_and_hosts() {
    strict(NOW);
    let mut h = home("rust28b2-collect-gh-fail", &[COLLECT, PLAIN, GH_SOURCE]);
    fake_tools(&mut h, &[("gh", &gh("", 1))]);
    assert_same(&h, &["work", "collect"], true, "work.collect gh fails");
    let mut h = home(
        "rust28b2-collect-gh-replace",
        &[
            COLLECT,
            PLAIN,
            GH_SOURCE,
            (
                "work/evidence.jsonl",
                "{\"draft\": false, \"id\": \"pr:synth/repo#7\", \"kind\": \"pr\", \"state\": \"open\", \"title\": \"fix(api): Design review of latency\"}\n",
            ),
        ],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    assert_same(&h, &["work", "collect"], true, "work.collect replace");
    let mut h = home("rust28b2-collect-gh-pages", &[ZONE, PLAIN, GH_SOURCE]);
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    assert_same(&h, &["work", "collect"], true, "work.collect pages");
    let mut h = home(
        "rust28b2-collect-gh-host",
        &[
            COLLECT,
            PLAIN,
            (
                "work/sources.yaml",
                "sources:\n- kind: gh\n  host: github.example.com\n",
            ),
        ],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    assert_same(&h, &["work", "collect"], true, "work.collect host");
}

/// A `gh` that prints `text` on stderr and exits 1.
fn gh_error(text: &str) -> String {
    format!("printf '%s\\n' '{text}' >&2\nexit 1")
}

/// rust-28 (#452): a failing `gh` with an error text, with run pages off
/// and on; one source fails and one works; and a `gh` that is not on
/// `PATH` at all.
#[test]
fn work_collect_records_each_failing_source() {
    strict(NOW);
    let error = "HTTP 401: Bad credentials (https://api.example.test/graphql)";
    let mut h = home("rust28m-collect-fail-text", &[COLLECT, PLAIN, GH_SOURCE]);
    fake_tools(&mut h, &[("gh", &gh_error(error))]);
    assert_same(&h, &["work", "collect"], true, "fail text, pages off");
    let mut h = home("rust28m-collect-fail-page", &[ZONE, PLAIN, GH_SOURCE]);
    fake_tools(&mut h, &[("gh", &gh_error(error))]);
    assert_same(&h, &["work", "collect"], true, "fail text, pages on");

    // The first source's `gh` fails (`--limit 1`), the second one works.
    let body = format!(
        "case \"$6\" in\n1) printf '%s\\n' 'rate limited' >&2; exit 1 ;;\n*) printf '%s' '{prs}' ;;\nesac",
        prs = PRS
    );
    let mut h = home(
        "rust28m-collect-one-fails",
        &[
            ZONE,
            PLAIN,
            (
                "work/sources.yaml",
                "sources:\n- kind: gh\n  limit: 1\n- kind: other\n- kind: gh\n  author: synth-user\n",
            ),
        ],
    );
    fake_tools(&mut h, &[("gh", &body)]);
    assert_same(&h, &["work", "collect"], true, "one source fails");

    // No `gh` on `PATH`: Python records the `FileNotFoundError` text.
    let mut h = home("rust28m-collect-no-gh", &[ZONE, PLAIN, GH_SOURCE]);
    let empty = h._dir.path().join("empty-bin");
    std::fs::create_dir_all(&empty).unwrap();
    h.path = empty.display().to_string();
    assert_same(&h, &["work", "collect"], true, "no gh");
}

/// rust-28 (#452): a sealed home (its evidence file is one Fernet token,
/// rewritten with the new rows), and a home whose example profile and
/// terms list give `privacy.redact` no term.
#[test]
fn work_collect_in_a_sealed_home_and_with_an_example_profile() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "rust28m-collect-sealed",
        cli: &[&["work", "note", "seed note"]],
        files: &[ZONE, GH_SOURCE],
    });
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    assert_same(&h, &["work", "collect"], true, "sealed home");

    let mut h = home(
        "rust28m-collect-profile",
        &[
            ZONE,
            PLAIN,
            GH_SOURCE,
            (
                "profile.yaml",
                "name: Your Name\nemployer: Your Employer\nsensitive: []\n",
            ),
            ("sensitive-terms.txt", "# one term per line\nab\n"),
        ],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    assert_same(&h, &["work", "collect"], true, "example profile");

    // A real term in the list: every printed line is redacted with it.
    let mut h = home(
        "rust28m-collect-term",
        &[
            ZONE,
            PLAIN,
            GH_SOURCE,
            ("sensitive-terms.txt", "synthcodename\n"),
        ],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    assert_same(&h, &["work", "collect"], true, "a sensitive term");
}

/// rust-28 (#452): the native side runs the whole usual `work collect`
/// itself; it never hands a part of it to Python.
#[test]
fn work_collect_never_needs_python() {
    strict(NOW);
    let mut h = home("rust28m-collect-no-python", &[ZONE, PLAIN, GH_SOURCE]);
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    h.env.push((
        "CAREERBREW_NATIVE_PYTHON".to_owned(),
        "/nonexistent/python".to_owned(),
    ));
    assert_same(&h, &["work", "collect"], true, "no python");
    let mut h = home(
        "rust28m-collect-no-python-fail",
        &[COLLECT, PLAIN, GH_SOURCE],
    );
    fake_tools(&mut h, &[("gh", &gh_error("synthetic failure"))]);
    h.env.push((
        "CAREERBREW_NATIVE_PYTHON".to_owned(),
        "/nonexistent/python".to_owned(),
    ));
    assert_same(&h, &["work", "collect"], true, "no python, gh fails");
}

/// The native side may not hand any part of these runs to Python.
fn no_python(h: &mut Home) {
    with_env(h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
}

/// rust-28 (#505): a real name in `profile.yaml` and a term in the list.
/// Every printed line, source error and summary field is redacted with
/// them, as Python's `say`, `collect` and `report._clean` do; the page
/// itself is not.
#[test]
fn work_collect_redacts_every_line_with_the_profile_terms() {
    strict(NOW);
    const PROFILE: (&str, &str) = (
        "profile.yaml",
        "name: Synth Person\nemployer: Synthcorp Labs\nsensitive: [synthcodename]\n",
    );
    let error = "token for Synth Person at Synthcorp Labs expired (synthcodename)";
    let homes = [
        home(
            "rust28m-collect-name-off",
            &[COLLECT, PLAIN, GH_SOURCE, PROFILE],
        ),
        home(
            "rust28m-collect-name-on",
            &[ZONE, PLAIN, GH_SOURCE, PROFILE],
        ),
    ];
    for mut h in homes {
        fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
        no_python(&mut h);
        assert_same(&h, &["work", "collect"], true, "real name, gh works");
        fake_tools(&mut h, &[("gh", &gh_error(error))]);
        assert_same(&h, &["work", "collect"], true, "real name in gh's error");
    }
}

/// A fake `git`: `rev-parse` names one commit (and fails for a folder named
/// `other-repo`, with a term in its error); `log` prints `git-log.txt`.
const FAKE_GIT: &str = "case \"$3\" in\nrev-parse) case \"$2\" in */other-repo) echo 'fatal: not a git repository (synthcodename)' >&2; exit 128 ;; esac; echo 2222222222222222222222222222222222222222 ;;\nlog) cat \"$(dirname \"$0\")/git-log.txt\" ;;\n*) exit 1 ;;\nesac";

/// Three commits by two authors, with `--numstat` lines (a binary file
/// counts as a file with no lines).
const GIT_LOG: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\u{1f}2026-11-19T10:00:00+00:00\u{1f}me@example.test\u{1f}fix(api): latency incident\n3\t1\tsrc/a.py\n-\t-\tdocs/b.png\n\nbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\u{1f}2026-11-18T09:00:00-05:00\u{1f}other@example.test\u{1f}docs: notes\n10\t2\tREADME.md\n\ncccccccccccccccccccccccccccccccccccccccc\u{1f}2026-11-17T08:00:00+00:00\u{1f}me@example.test\u{1f}feat: design rfc\n1\t0\tx.txt\n12\t4\ty.txt";

/// A `git` source under `~` with one author, a `gh` source, a `git`
/// source with no author list, and one whose `git` fails.
const GIT_SOURCES: (&str, &str) = (
    "work/sources.yaml",
    "sources:\n- kind: git\n  path: ~/synth-repo\n  authors: [me@example.test]\n- kind: gh\n- kind: git\n  path: /nonexistent-synthetic/all-repo\n- kind: git\n  path: /nonexistent-synthetic/other-repo\n  authors: []\n",
);

fn git_home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    let mut h = home(id, files);
    fake_tools(&mut h, &[("git", FAKE_GIT), ("gh", &gh(PRS, 0))]);
    std::fs::write(h._dir.path().join("fake-bin/git-log.txt"), GIT_LOG).unwrap();
    // The tilde source expands to this test's temporary HOME. Only its
    // exact expected cache key gets an alias. A wrong key still fails.
    use careerbrew_vault::canon::Canon;
    let key = careerbrew_vault::helpers::digest(&[
        Canon::Str("git-evidence".into()),
        Canon::Str(h.home.join("synth-repo").display().to_string()),
        Canon::Str("2".repeat(40)),
        Canon::List(vec![Canon::Str("me@example.test".into())]),
    ])
    .unwrap();
    h.aliases.push((key, "<home-cache>"));
    no_python(&mut h);
    h
}

/// One run, and the `store.cached` entries it left: each file's name and
/// its text from `"value"` on (the `at` before it is the wall clock).
fn observe_cache(h: &Home, args: &[&str], side: &Side) -> (Observed, Vec<String>) {
    let mut seen = observe(h, args, side);
    let mut cache = Vec::new();
    if let Ok(entries) = std::fs::read_dir(h.data.join("cache")) {
        for entry in entries {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let at = text.find("\"value\"").expect("a cache entry has a value");
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            cache.push(format!("{} {}", portable(name, &h.aliases), &text[at..]));
        }
    }
    cache.sort();
    seen.files.retain(|line| !line.starts_with("cache/"));
    (seen, cache)
}

/// `assert_same` for a run that writes a new cache entry.
fn assert_same_cached(h: &Home, args: &[&str], label: &str) {
    let expected = oracle::answer(&format!("cache/{label}"), oracle::start(h, args), || {
        let (want, cache) = observe_cache(h, args, &Side::Python);
        assert!(!cache.is_empty(), "{label}: Python cached nothing");
        let (console, actual) = observe_cache(h, args, &Side::Console);
        assert_eq!(console, want);
        assert_eq!(cache, actual);
        serde_json::json!([oracle::result(&want), cache])
    });
    let (direct, cache) = observe_cache(h, args, &Side::Native);
    assert_ne!(direct.code, Some(64), "{label}: refused natively");
    assert_eq!(
        serde_json::json!([oracle::result(&direct), cache]),
        expected
    );
}

/// rust-28 (#505): `git` sources run natively, as `collect_git` does:
/// `rev-parse`, the log with `--numstat`, the author filter, the
/// `store.cached` entry (written on a miss, read on a hit), the tags, and
/// a failing `git` recorded (and redacted) as a source error.
#[test]
fn work_collect_reads_git_sources() {
    strict(NOW);
    const TERMS: (&str, &str) = ("sensitive-terms.txt", "synthcodename\n");
    let h = git_home(
        "rust28m-collect-git-off",
        &[COLLECT, PLAIN, GIT_SOURCES, TERMS],
    );
    assert_same_cached(&h, &["work", "collect"], "git, pages off");
    let h = git_home("rust28m-collect-git-on", &[ZONE, PLAIN, GIT_SOURCES, TERMS]);
    assert_same_cached(&h, &["work", "collect"], "git, pages on");

    // A cache hit: the entry a first Python run wrote is read back, and
    // `git log` is not run again (it now fails).
    let mut h = git_home(
        "rust28m-collect-git-hit",
        &[ZONE, PLAIN, GIT_SOURCES, TERMS],
    );
    let first = oracle::setup_command(&h, &["work", "collect"])
        .env("CAREERBREW_NATIVE", "off")
        .output()
        .unwrap();
    assert_eq!(first.status.code(), Some(1), "{first:?}");
    for entry in std::fs::read_dir(h.data.join("cache")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        // This cache has no TTL. Keep the hit identical across recordings.
        let mut entry: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(entry["at"].is_number());
        entry["at"] = serde_json::json!(0.0);
        add_data(&h, &format!("cache/{name}"), &entry.to_string());
    }
    let fail_log = FAKE_GIT.replace("log) cat", "log) exit 3; cat");
    fake_tools(&mut h, &[("git", &fail_log)]);
    assert_same(&h, &["work", "collect"], true, "git cache hit");

    // `git` itself is missing: Python records the `FileNotFoundError`.
    let mut h = git_home(
        "rust28m-collect-git-missing",
        &[COLLECT, PLAIN, GIT_SOURCES, TERMS],
    );
    let only_gh = h._dir.path().join("only-gh");
    std::fs::create_dir_all(&only_gh).unwrap();
    std::fs::copy(h._dir.path().join("fake-bin/gh"), only_gh.join("gh")).unwrap();
    h.path = only_gh.display().to_string();
    assert_same(&h, &["work", "collect"], true, "no git");
}

/// The summary and page of one earlier run in `out/reports`.
fn add_page(h: &Home, id: &str, run: &str, seq: u32, at: &str) {
    add_data(
        h,
        &format!("out/reports/{id}.json"),
        &format!("{{\"at\": \"{at}\", \"run\": \"{run}\", \"seq\": {seq}}}"),
    );
    add_data(
        h,
        &format!("out/reports/{id}.html"),
        "<p>an earlier run</p>\n",
    );
}

/// rust-28 (#505): the run-page store: 21 earlier `work collect` pages,
/// a newer page of another run (whose `seq` the new page follows), and a
/// page with this second's base id (so the new id takes its `seq`). The
/// three oldest `work collect` pages are pruned on both sides.
#[test]
fn work_collect_writes_into_a_full_page_store() {
    strict(NOW);
    let mut h = home("rust28m-collect-store", &[ZONE, PLAIN, GH_SOURCE]);
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    for n in 1..=21u32 {
        add_page(
            &h,
            &format!("work-collect-20261101-0900{n:02}"),
            "work-collect",
            n,
            &format!("2026-11-01T09:00:{n:02}+00:00"),
        );
    }
    add_page(
        &h,
        "day-plan-20261102-090000",
        "day-plan",
        50,
        "2026-11-02T09:00:00+00:00",
    );
    add_page(
        &h,
        "work-collect-20261120-090000",
        "work-collect",
        22,
        "2026-11-20T09:00:00+00:00",
    );
    assert!(assert_same(&h, &["work", "collect"], true, "page store"));
    let seen = observe(&h, &["work", "collect"], &Side::Native);
    let pages = seen
        .files
        .iter()
        .filter(|line| line.starts_with("out/reports/work-collect-") && line.contains(".json "))
        .count();
    assert_eq!(pages, 20, "{:?}", seen.files);
    assert!(
        seen.stdout
            .contains("out/reports/work-collect-20261120-090000-51.html"),
        "{}",
        seen.stdout
    );
}

/// rust-28 (#505): `work collect` on a terminal with a projects file. The
/// project memory plan is built and written as `memory_sync.sync_out`
/// does it (rust-28p): no project with a notes file, a `MEMORY.md` index,
/// and a note whose folder cannot be made are all served natively.
#[test]
fn work_collect_on_a_terminal_with_projects() {
    strict(NOW);
    let mut h = home(
        "rust28m-collect-tty",
        &[
            ZONE,
            PLAIN,
            GH_SOURCE,
            (
                "work/projects.yaml",
                "projects:\n  synth:\n    sources:\n    - kind: repo\n      ref: synth/repo\n",
            ),
        ],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    assert_same_tty(&h, &["work", "collect"], "terminal, no notes file");

    let mut h = home(
        "rust28m-collect-tty-index",
        &[
            COLLECT,
            PLAIN,
            GH_SOURCE,
            (
                "work/projects.yaml",
                "projects:\n  synth:\n    memory: /nonexistent-synthetic/MEMORY.md\n    sources:\n    - kind: repo\n      ref: synth/repo\n",
            ),
        ],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    assert_same_tty(&h, &["work", "collect"], "terminal, an index file");

    let mut h = home(
        "rust28m-collect-tty-note",
        &[
            ZONE,
            PLAIN,
            GH_SOURCE,
            (
                "work/projects.yaml",
                "projects:\n  synth:\n    memory: /nonexistent-synthetic/notes.md\n    sources:\n    - kind: repo\n      ref: synth/repo\n",
            ),
        ],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    // The note's folder cannot be made: both sides count one error and
    // keep the file's record in `work/memory-sync.json` (rust-28p).
    assert_same_tty(&h, &["work", "collect"], "terminal, a note it cannot write");

    // A `~user/` notes path: one clear error with the next step, no file
    // for it, and the sources are still saved (#3023). Python expanded a real
    // account's path and raised `RuntimeError` for an unknown one.
    let mut h = home(
        "rust28p-collect-tty-user",
        &[
            ZONE,
            PLAIN,
            GH_SOURCE,
            (
                "work/projects.yaml",
                "projects:\n  synth:\n    memory: ~synth-user/notes.md\n    sources:\n    - kind: repo\n      ref: synth/repo\n",
            ),
        ],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    let got = common::native_terminal(&h, &["work", "collect"]);
    assert_eq!(got.code, Some(1), "{got:?}");
    let said = format!("{got:?}");
    assert_eq!(said.matches("error: project synth:").count(), 1, "{said}");
    assert!(
        said.contains("careerbrew work project memory synth"),
        "{said}"
    );
    assert!(h.data.join("work/evidence.jsonl").exists());
    assert!(!h.data.join("~synth-user").exists());
}

/// A projects file whose project keeps its notes in the data folder.
const NOTES_PROJECT: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  synth:\n    memory: notes/synth.md\n    sources:\n    - kind: repo\n      ref: synth/repo\n",
);

/// rust-28p (#452): the note writer of `memory_sync.sync_out` runs
/// natively on a terminal: a new notes file (run pages on and off) and a
/// second run that writes nothing new. An owner edit not read yet is imported
/// natively (#3023).
#[test]
fn work_collect_writes_project_notes_on_a_terminal() {
    strict(NOW);
    let mut h = home(
        "rust28p-collect-notes-on",
        &[ZONE, PLAIN, GH_SOURCE, NOTES_PROJECT],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    assert_same_tty(&h, &["work", "collect"], "terminal, a new notes file");

    let mut h = home(
        "rust28p-collect-notes-off",
        &[COLLECT, PLAIN, GH_SOURCE, NOTES_PROJECT],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    assert_same_tty(&h, &["work", "collect"], "terminal, pages off");

    // A second run: the first (Python) run's notes and state are kept, and
    // both sides find nothing new to write.
    let mut h = home(
        "rust28p-collect-notes-again",
        &[ZONE, PLAIN, GH_SOURCE, NOTES_PROJECT],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    let first = common::native_terminal(&h, &["work", "collect"]);
    assert_eq!(first.code, Some(0), "{first:?}");
    for rel in [
        "notes/synth.md",
        "work/memory-sync.json",
        "work/evidence.jsonl",
    ] {
        if let Ok(text) = std::fs::read_to_string(h.data.join(rel)) {
            add_data(&h, rel, &text);
        }
    }
    assert_same_tty(&h, &["work", "collect"], "terminal, a second run");
}

/// An owner edit careerbrew has not read yet goes into the projects file first,
/// then the new notes are added after it (#3023). The answer is Python's
/// recorded one. Intentional difference: the native writer orders the keys of
/// the projects file another way, so that file is compared as data.
#[test]
fn work_collect_imports_an_unread_note_edit() {
    strict(NOW);
    const OWNER: &str = "# Synth\n\nstatus: on hold\ntrackers: PROJ-7\nchannels: #synth-eng\n- design: https://example.test/synth/design\n";
    const ARGS: [&str; 2] = ["work", "collect"];
    let mut h = home(
        "rust28p-collect-notes-owner",
        &[ZONE, PLAIN, GH_SOURCE, NOTES_PROJECT],
    );
    add_data(&h, "notes/synth.md", OWNER);
    let calls = h.home.join("gh-calls");
    let tool = format!("printf 'call\\n' >> '{}'\n{}", calls.display(), gh(PRS, 0));
    fake_tools(&mut h, &[("gh", &tool)]);
    no_python(&mut h);
    let read = |rel: &str| std::fs::read_to_string(h.data.join(rel)).unwrap();
    let projects = || careerbrew_setup::value::yaml_read(&read("work/projects.yaml")).unwrap();
    // What a run showed and left: the projects file as data, the note file as text.
    let left = |seen: &Observed| {
        let mut value = oracle::result(seen);
        value["files"]
            .as_array_mut()
            .unwrap()
            .retain(|line| !line.as_str().unwrap().starts_with("work/projects.yaml "));
        value["projects"] = projects();
        value["notes"] = read("notes/synth.md").into();
        value
    };

    let key = oracle::next_case();
    let python = oracle::answer(&key, oracle::start(&h, &ARGS), || {
        left(&observe_tty(&h, &ARGS, &Side::Python))
    });
    let mut got = common::native_terminal(&h, &ARGS);
    // Intentional difference #101: Python printed no line for each source.
    got.stdout = common::without_source_counts(&got.stdout);
    assert_eq!(left(&got), python, "an unread note edit");

    assert_eq!(got.code, Some(0), "{got:?}");
    assert_eq!(std::fs::read_to_string(&calls).unwrap(), "call\n");
    let (data, notes) = (projects(), read("notes/synth.md"));
    assert!(notes.starts_with(OWNER), "{notes}");
    assert!(notes.contains("Design review of latency"), "{notes}");
    let entry = |kind: &str, reference: &str| serde_json::json!({"kind": kind, "ref": reference, "checked_at": null, "status": ""});
    assert_eq!(
        data["projects"],
        serde_json::json!({"synth": {"memory": "notes/synth.md", "sources": [
            {"kind": "repo", "ref": "synth/repo"},
            entry("tracker", "PROJ-7"),
            entry("chat", "#synth-eng"),
            entry("url", "https://example.test/synth/design"),
            {"kind": "memory", "ref": "notes/synth.md",
             "checked_at": "2026-11-20T09:00:00+00:00", "status": "on hold"},
        ]}})
    );

    // The next sync, on what the first one left: nothing is imported or written twice.
    let second = common::terminal_current(&h, &ARGS);
    assert_eq!(second.code, Some(0), "{second:?}");
    assert_eq!(std::fs::read_to_string(&calls).unwrap(), "call\ncall\n");
    assert_eq!(projects(), data);
    assert_eq!(read("notes/synth.md"), notes);
}

/// Work feed rows: two marked as evidence (one a PagerDuty page), one
/// personal, and one that is not evidence.
const FEED: (&str, &str) = (
    "work/feed/events.jsonl",
    "{\"id\": \"feed:pd-1\", \"source\": \"pagerduty\", \"title\": \"Resolved incident: latency\", \"at\": \"2026-11-19T10:00:00+00:00\", \"evidence\": true, \"tags\": [\"oncall\", \"oncall\"]}\n{\"id\": \"feed:sl-1\", \"source\": \"slack\", \"title\": \"design review notes\", \"at\": \"2026-11-19T11:00:00+00:00\", \"evidence\": true, \"url\": \"https://example.test/synth/1\", \"origin\": \"synth-plugin\"}\n{\"id\": \"feed:sl-2\", \"source\": \"slack\", \"title\": \"lunch plans\", \"at\": \"2026-11-19T12:00:00+00:00\", \"evidence\": true, \"personal\": true}\n{\"id\": \"feed:sl-3\", \"source\": \"slack\", \"title\": \"a question\", \"at\": \"2026-11-19T13:00:00+00:00\", \"evidence\": false}\n",
);

/// rust-28p (#452): the work feed's evidence rows (`feed.evidence_items`)
/// are added natively, with their tags, kind and origin; personal rows stay
/// out. A stored row is not added again.
#[test]
fn work_collect_adds_the_feed_evidence() {
    strict(NOW);
    let mut h = home("rust28p-collect-feed", &[COLLECT, PLAIN, GH_SOURCE, FEED]);
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    assert_same(&h, &["work", "collect"], true, "feed evidence");

    let mut h = home("rust28p-collect-feed-only", &[ZONE, PLAIN, FEED]);
    no_python(&mut h);
    assert_same(&h, &["work", "collect"], true, "feed evidence, no source");

    let mut h = home(
        "rust28p-collect-feed-stored",
        &[
            COLLECT,
            PLAIN,
            FEED,
            (
                "work/evidence.jsonl",
                "{\"id\": \"feed:pd-1\", \"kind\": \"pagerduty\", \"title\": \"Resolved incident: latency\"}\n",
            ),
        ],
    );
    no_python(&mut h);
    assert_same(&h, &["work", "collect"], true, "feed evidence, stored");

    // On a terminal with a notes project, the feed's rows reach the notes.
    let mut h = home(
        "rust28p-collect-feed-notes",
        &[ZONE, PLAIN, GH_SOURCE, FEED, NOTES_PROJECT],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    assert_same_tty(&h, &["work", "collect"], "feed evidence, notes");
}

/// rust-28p (#452): a `command` source with no plugin to run it, in
/// `sources.yaml` and in `connectors.yaml`, records Python's error line;
/// a kind no collector knows is skipped. A real connector still goes to
/// Python.
#[test]
fn work_collect_reads_command_sources_and_connectors() {
    strict(NOW);
    let mut h = home(
        "rust28p-collect-command",
        &[
            COLLECT,
            PLAIN,
            (
                "work/sources.yaml",
                "sources:\n- kind: command\n  run: synth-tool\n- kind: gh\n",
            ),
        ],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    assert_same(&h, &["work", "collect"], true, "command source");

    let mut h = home(
        "rust28p-collect-connectors",
        &[
            ZONE,
            PLAIN,
            GH_SOURCE,
            (
                "work/connectors.yaml",
                "connectors:\n- kind: command\n  run: synth-tool\n- kind: unknown-synth\n",
            ),
        ],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    assert_same(&h, &["work", "collect"], true, "connectors file");

    // A connector source runs natively since rust-29b (`step_rust29b.rs`):
    // a Jira source with no token is Python's `KeyError`.
    let h = home(
        "rust28p-collect-jira",
        &[
            COLLECT,
            PLAIN,
            (
                "work/connectors.yaml",
                "connectors:\n- kind: jira\n  base_url: https://jira.example.test\n",
            ),
        ],
    );
    assert_same(&h, &["work", "collect"], true, "a connector source");
}

/// rust-28p (#452): odd `gh` answers handled as Python handles them: line
/// ends translated, a missing field (`KeyError`), a number that is a bool
/// or a string, a `gh` killed by a signal, and stored rows with one id
/// twice.
#[test]
fn work_collect_handles_odd_gh_answers() {
    strict(NOW);
    let cases: [(&str, String); 5] = [
        (
            "crlf",
            "printf '[{\"number\": 3, \"title\": \"fix: a\", \"url\": \"u\", \"createdAt\": \"2026-11-19T10:00:00Z\"}]\\r\\n'"
                .to_owned(),
        ),
        (
            "no number",
            gh(
                r#"[{"title": "fix: a", "url": "u", "createdAt": "2026-11-19T10:00:00Z"}]"#,
                0,
            ),
        ),
        (
            "no url",
            gh(
                r#"[{"number": 4, "title": "fix: a", "createdAt": "2026-11-19T10:00:00Z"}]"#,
                0,
            ),
        ),
        (
            "odd numbers",
            gh(
                r#"[{"number": true, "title": "a", "url": "u", "createdAt": "x"}, {"number": "9", "title": "b", "url": null, "createdAt": 5, "state": null}]"#,
                0,
            ),
        ),
        ("killed", "printf 'x\\r\\n' >&2; kill -9 $$".to_owned()),
    ];
    for (label, body) in cases {
        let mut h = home("rust28p-collect-odd-gh", &[COLLECT, PLAIN, GH_SOURCE]);
        fake_tools(&mut h, &[("gh", &body)]);
        no_python(&mut h);
        assert_same(&h, &["work", "collect"], true, label);
    }

    let mut h = home(
        "rust28p-collect-dup-ids",
        &[
            ZONE,
            PLAIN,
            GH_SOURCE,
            (
                "work/evidence.jsonl",
                "{\"id\": \"note:x\", \"kind\": \"note\", \"title\": \"a\"}\n{\"id\": \"note:x\", \"kind\": \"note\", \"title\": \"b\"}\n",
            ),
        ],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    no_python(&mut h);
    assert_same(&h, &["work", "collect"], true, "stored duplicate ids");
}

/// rust-28p (#452): a `git` log whose header has too few fields (Python's
/// `ValueError` text), and one with a form feed that `splitlines` breaks
/// on.
#[test]
fn work_collect_handles_odd_git_logs() {
    strict(NOW);
    const SOURCES: (&str, &str) = (
        "work/sources.yaml",
        "sources:\n- kind: git\n  path: /nonexistent-synthetic/repo\n",
    );
    for (label, log, cached) in [
        (
            "short header",
            "aaaa\u{1f}2026-11-19T10:00:00+00:00\u{1f}me@example.test\n",
            false,
        ),
        (
            "line breaks",
            "aaaa\u{1f}2026-11-19T10:00:00+00:00\u{1f}me@example.test\u{1f}fix: one\u{0c}two\n1\t1\ta.txt\n",
            true,
        ),
    ] {
        let mut h = home("rust28p-collect-odd-git", &[COLLECT, PLAIN, SOURCES]);
        fake_tools(&mut h, &[("git", FAKE_GIT)]);
        std::fs::write(h._dir.path().join("fake-bin/git-log.txt"), log).unwrap();
        no_python(&mut h);
        if cached {
            assert_same_cached(&h, &["work", "collect"], label);
        } else {
            assert_same(&h, &["work", "collect"], true, label);
        }
    }
}

#[test]
fn work_collect_checks_the_page_store_before_running_a_source() {
    use std::fs;
    strict(NOW);
    for case in ["unicode", "tie", "overflow", "off", "late"] {
        let mut h = if case == "off" {
            home("collect-no-pages", &[COLLECT, PLAIN, GH_SOURCE])
        } else {
            home("collect-report", &[ZONE, PLAIN, GH_SOURCE])
        };
        no_python(&mut h);
        let mut prs: Vec<serde_json::Value> = serde_json::from_str(PRS).unwrap();
        prs.push(serde_json::json!({"number":9, "title":"synthetic", "url":"u9","createdAt":"2026-11-19T10:00:00Z"}));
        let source = format!(
            "echo call >> \"$HOME/calls\"\n{}",
            gh(&serde_json::to_string(&prs).unwrap(), 0)
        );
        fake_tools(&mut h, &[("gh", &source)]);
        let reports = h.data.join("out/reports");
        match case {
            "tie" => {
                for n in [1, 2] {
                    add_page(
                        &h,
                        &format!("work-collect-20261101-09000{n}"),
                        "work-collect",
                        1,
                        NOW,
                    );
                }
            }
            "overflow" => add_data(
                &h,
                "out/reports/work-collect-20261101-090001.json",
                r#"{"seq":9223372036854775807}"#,
            ),
            "late" => fs::create_dir_all(reports.join("latest.html")).unwrap(),
            _ => add_data(&h, "out/reports/café.json", "{}"),
        }
        let mut before = Vec::new();
        walk(&h.data, &h.data, &mut before);
        before.sort();
        let got = observe_current(&h, &["work", "collect"], &Side::Native);
        let calls = h.home.join("calls");
        if !matches!(case, "late" | "off") {
            assert_eq!(got.code, Some(64), "{case}");
            assert!(!calls.exists());
            assert_eq!(got.files, before);
            assert!(got.events.is_empty() && got.stdout.is_empty());
            continue;
        }
        assert_eq!(fs::read_to_string(calls).unwrap(), "call\n");
        let events = fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
        let rows: Vec<serde_json::Value> = events
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let collected: Vec<_> = rows
            .iter()
            .filter(|r| r["event"] == "work.collect")
            .collect();
        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0]["new"], 3);
        assert_eq!(
            fs::read_to_string(h.data.join("work/evidence.jsonl"))
                .unwrap()
                .lines()
                .count(),
            3
        );
        if case == "late" {
            assert_eq!(got.code, Some(1));
            assert_eq!(rows.iter().filter(|r| r["event"] == "cli.error").count(), 1);
            let summary =
                fs::read_to_string(reports.join("work-collect-20261120-090000.json")).unwrap();
            assert!(summary.contains("evidence: 3 new, 3 total"));
        } else {
            assert_eq!(got.code, Some(0));
            assert!(got.stdout.contains("evidence: 3 new, 3 total"));
        }
    }
}

const SYNTH_LOCK: (&str, &str) = (
    "plugins.lock.json",
    "{\"plugins\": {\"synth\": {\"name\": \"synth\", \"origin\": \"plugin:synth\", \"exec_allowed\": true, \"tree_sha256\": \"0\"}}}",
);
const SYNTH_MANIFEST: (&str, &str) = (
    "plugins/synth/careerbrew-plugin.yaml",
    "name: synth\nversion: 0.1.0\ndescription: Synthetic.\nprovides:\n  evidence_sources: evidence.yaml\n",
);

/// #2162: a new row whose `personal` is `0` is not personal. With project
/// notes on, the run must not stop after the plugin command ran.
#[test]
fn work_collect_keeps_a_command_row_with_personal_zero() {
    strict(NOW);
    let mut h = home(
        "rust28b2-collect-personal-zero",
        &[
            COLLECT,
            PLAIN,
            NOTES_PROJECT,
            SYNTH_LOCK,
            SYNTH_MANIFEST,
            (
                "plugins/synth/evidence.yaml",
                "sources:\n- kind: command\n  run: /bin/cat rows.jsonl\n",
            ),
            (
                "plugins/synth/rows.jsonl",
                "{\"id\": \"a\", \"title\": \"Synthetic design review\", \"repo\": \"synth/repo\", \"at\": \"2026-11-19T10:00:00+00:00\", \"personal\": 0}\n",
            ),
        ],
    );
    no_python(&mut h);
    assert_same_tty(&h, &["work", "collect"], "terminal, personal is 0");
}

/// #2189: a plugin command row with a date alone, or a time with no zone, is
/// stored with project notes on. The run must not stop after the command ran.
#[test]
fn work_collect_keeps_a_command_row_with_a_time_and_no_zone() {
    strict(NOW);
    let mut h = home(
        "rust28b2-collect-no-zone",
        &[
            COLLECT,
            PLAIN,
            NOTES_PROJECT,
            SYNTH_LOCK,
            SYNTH_MANIFEST,
            (
                "plugins/synth/evidence.yaml",
                "sources:\n- kind: command\n  run: /bin/cat rows.jsonl\n",
            ),
            (
                "plugins/synth/rows.jsonl",
                "{\"id\": \"a\", \"title\": \"Synthetic day item\", \"repo\": \"synth/repo\", \"at\": \"2026-11-19\"}\n{\"id\": \"b\", \"title\": \"Synthetic naive item\", \"repo\": \"synth/repo\", \"at\": \"2026-11-19T10:00:00\"}\n",
            ),
        ],
    );
    no_python(&mut h);
    let got = common::native_terminal(&h, &["work", "collect"]);
    assert_eq!(got.code, Some(0), "{got:?}");
    let stored = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap();
    let rows: Vec<(String, String)> = stored
        .lines()
        .map(|line| {
            let row: serde_json::Value = serde_json::from_str(line).unwrap();
            let text = |key: &str| row[key].as_str().unwrap().to_owned();
            (text("id"), text("at"))
        })
        .collect();
    let want = [
        ("synth:a", "2026-11-19"),
        ("synth:b", "2026-11-19T10:00:00"),
    ];
    assert_eq!(rows, want.map(|(id, at)| (id.to_owned(), at.to_owned())));
    let notes = std::fs::read_to_string(h.data.join("notes/synth.md")).unwrap();
    for title in ["Synthetic day item", "Synthetic naive item"] {
        assert!(notes.contains(title), "{notes}");
    }
}

#[test]
fn work_collect_keeps_a_command_row_with_a_numeric_url() {
    strict(NOW);
    let mut h = home(
        "rust28b2-collect-numeric-url",
        &[
            COLLECT,
            PLAIN,
            NOTES_PROJECT,
            SYNTH_LOCK,
            SYNTH_MANIFEST,
            (
                "plugins/synth/evidence.yaml",
                "sources:\n- kind: command\n  run: /bin/sh collect.sh\n",
            ),
            (
                "plugins/synth/collect.sh",
                "printf 'call\\n' >> calls\n/bin/cat rows.jsonl\n",
            ),
            (
                "plugins/synth/rows.jsonl",
                "{\"id\": \"a\", \"title\": \"Synthetic design review\", \"repo\": \"synth/repo\", \"at\": \"2026-11-19T10:00:00\", \"url\": 42}\n",
            ),
        ],
    );
    no_python(&mut h);
    let got = common::native_terminal(&h, &["work", "collect"]);
    let calls = std::fs::read_to_string(h.data.join("plugins/synth/calls")).unwrap();
    assert_eq!(calls, "call\n");
    assert_eq!(got.code, Some(0), "{got:?}");
    let stored = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap();
    let row: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(row["id"], "synth:a");
    assert_eq!(row["url"], 42);
    let notes = std::fs::read_to_string(h.data.join("notes/synth.md")).unwrap();
    assert!(
        notes.contains("2026-11-19 external: Synthetic design review <42>"),
        "{notes}"
    );

    add_data(&h, "notes/synth.md", "# Notes\n\nAn unread owner edit.\n");
    let again = common::native_terminal(&h, &["work", "collect"]);
    assert_eq!(again.code, Some(0), "{again:?}");
    let notes = std::fs::read_to_string(h.data.join("notes/synth.md")).unwrap();
    assert!(
        notes.starts_with("# Notes\n\nAn unread owner edit.\n"),
        "{notes}"
    );
}

/// #2162: plugin commands run last. A source listed after a command that
/// hands over does so before the command ran.
#[test]
fn work_collect_hands_over_before_any_plugin_command() {
    strict(NOW);
    let mut h = home(
        "rust28b2-collect-command-last",
        &[
            COLLECT,
            PLAIN,
            SYNTH_LOCK,
            SYNTH_MANIFEST,
            (
                "plugins/synth/evidence.yaml",
                "sources:\n- kind: command\n  run: /bin/cp rows.jsonl ran.txt\n- kind: gh\n  author: synth\n",
            ),
            ("plugins/synth/rows.jsonl", "{\"id\": \"a\"}\n"),
        ],
    );
    // A title that is no text is one Python raises on: the port hands over.
    fake_tools(
        &mut h,
        &[(
            "gh",
            &gh(
                r#"[{"number": 1, "title": 7, "url": "u", "createdAt": "2026-11-18T10:00:00Z"}]"#,
                0,
            ),
        )],
    );
    assert_refused(&h, &["work", "collect"], "a gh row after a command");
    assert!(!h.data.join("plugins/synth/ran.txt").exists());
}

/// `test_issue_73.py`: a collected row with a newer kind replaces the stored
/// evidence row. It is not a new row.
#[test]
fn work_collect_replaces_a_stored_row_that_has_a_newer_kind() {
    strict(NOW);
    let mut h = home(
        "rust28b2-collect-newer-kind",
        &[
            COLLECT,
            PLAIN,
            SYNTH_LOCK,
            SYNTH_MANIFEST,
            (
                "work/evidence.jsonl",
                "{\"id\": \"synth:a\", \"kind\": \"external\", \"title\": \"Synthetic export\", \"at\": \"2026-11-19T10:00:00+00:00\", \"tags\": [], \"origin\": \"plugin:synth\"}\n",
            ),
            (
                "plugins/synth/evidence.yaml",
                "sources:\n- kind: command\n  run: /bin/cat rows.jsonl\n",
            ),
            (
                "plugins/synth/rows.jsonl",
                "{\"id\": \"a\", \"kind\": \"pr\", \"title\": \"Synthetic export\", \"repo\": \"synth/repo\", \"at\": \"2026-11-19T10:00:00+00:00\"}\n",
            ),
        ],
    );
    no_python(&mut h);
    let got = common::native_terminal(&h, &["work", "collect"]);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert!(got.stdout.contains("evidence: 0 new, 1 total"), "{got:?}");
    let stored = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap();
    let rows: Vec<serde_json::Value> = stored
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 1, "{stored}");
    assert_eq!(rows[0]["kind"], "pr", "{stored}");
}

/// `test_issue_73.py`: a feed row with a corrected title replaces the stored
/// evidence row.
#[test]
fn work_collect_replaces_a_stored_row_that_the_feed_corrected() {
    strict(NOW);
    let mut h = home(
        "rust28b2-collect-feed-title",
        &[
            COLLECT,
            PLAIN,
            ("work/sources.yaml", "sources: []\n"),
            (
                "work/evidence.jsonl",
                "{\"id\": \"pagerduty:P1\", \"kind\": \"pagerduty\", \"title\": \"Resolved page\", \"at\": \"2026-11-19T10:00:00+00:00\", \"url\": \"\", \"tags\": [], \"origin\": \"user\"}\n",
            ),
            (
                "work/feed/events.jsonl",
                "{\"id\": \"pagerduty:P1\", \"source\": \"pagerduty\", \"kind\": \"pagerduty\", \"title\": \"Resolved page: checkout latency\", \"at\": \"2026-11-19T10:00:00+00:00\", \"url\": \"\", \"tags\": [], \"origin\": \"user\", \"evidence\": true, \"personal\": false}\n",
            ),
        ],
    );
    no_python(&mut h);
    let got = common::native_terminal(&h, &["work", "collect"]);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert!(got.stdout.contains("evidence: 0 new, 1 total"), "{got:?}");
    let stored = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap();
    assert_eq!(stored.lines().count(), 1, "{stored}");
    assert!(stored.contains("checkout latency"), "{stored}");
}
