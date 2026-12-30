//! `careerbrew indie` regression cases (#2088), run on
//! the native program. Synthetic repos and numbers only.
mod common;

use std::path::PathBuf;
use std::process::Command;

use common::*;
use serde_json::{json, Value};

const NOW: &str = "2026-11-19T10:00:00+00:00";
const CANARY: &str = "zq-indie-canary-5";
const AMOUNT: &str = "43217";
/// A measure command that prints 5.
const FIVE: &str = "echo 5";

struct Indie {
    home: Home,
    apps: PathBuf,
}

impl Indie {
    /// Three repos two levels deep (`alpha`, `beta`, `tooling/gamma`) and a
    /// folder that is no repo. `alpha` has two outcomes this week and one
    /// last week's window, `gamma` one older outcome, `beta` upkeep only.
    fn new(id: &'static str) -> Indie {
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "run_pages: false\ntimezone: UTC\n"),
            ],
        });
        native_checkout(&mut home);
        with_env(&mut home, "CAREERBREW_NOW", NOW);
        let apps = home.home.join("apps");
        let indie = Indie { home, apps };
        indie.repo(
            "alpha",
            &[
                ("2026-11-03T10:00:00+00:00", "feat: early"),
                ("2026-11-18T15:00:00+00:00", "feat: one"),
                ("2026-11-18T16:00:00+00:00", "fix: two"),
                ("2026-11-18T17:00:00+00:00", "docs: not an outcome"),
            ],
        );
        indie.repo("beta", &[("2026-11-18T09:00:00+00:00", "chore: upkeep")]);
        indie.repo(
            "tooling/gamma",
            &[("2026-11-10T09:00:00+00:00", "perf: faster")],
        );
        std::fs::create_dir_all(indie.apps.join("notes")).unwrap();
        indie.ok(&["init"]);
        let root = indie.apps.to_str().unwrap().to_owned();
        indie.ok(&["config", "set", "indie_roots", &root]);
        indie
    }

    fn git(&self, path: &std::path::Path, args: &[&str], when: &str) {
        let done = Command::new("git")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.home.home)
            .env("GIT_AUTHOR_DATE", when)
            .env("GIT_COMMITTER_DATE", when)
            .arg("-C")
            .arg(path)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(done.status.success(), "{args:?}: {done:?}");
    }

    fn repo(&self, name: &str, commits: &[(&str, &str)]) {
        let path = self.apps.join(name);
        std::fs::create_dir_all(&path).unwrap();
        self.git(&path, &["init", "-q", "-b", "main"], NOW);
        let short = name.rsplit('/').next().unwrap();
        let tasks = format!(
            "# Tasks\n\n## P1\n\n- [ ] A blocked one\n  - **ID**: blocked-1\n  - **Blocked**: owner step\n\n- [ ] The first open one\n  - **ID**: open-{short}\n"
        );
        std::fs::write(path.join("TASKS.md"), tasks).unwrap();
        self.git(&path, &["add", "-f", "TASKS.md"], NOW);
        for (when, subject) in commits {
            self.git(
                &path,
                &["commit", "-q", "--allow-empty", "-m", subject],
                when,
            );
        }
    }

    fn run(&self, args: &[&str]) -> (i32, String) {
        let mut command = Command::new(BIN);
        command.args(args);
        base(&mut command, &self.home);
        let done = command.output().unwrap();
        let text = String::from_utf8([done.stdout, done.stderr].concat()).unwrap();
        (done.status.code().unwrap(), text)
    }

    fn ok(&self, args: &[&str]) -> String {
        let (code, text) = self.run(args);
        assert_eq!(code, 0, "{args:?}: {text}");
        text
    }

    /// A refusal: exit 2 and `want` in the message.
    fn refused(&self, args: &[&str], want: &str) -> String {
        let (code, text) = self.run(args);
        assert_eq!(code, 2, "{args:?}: {text}");
        assert!(text.contains(want), "{args:?}: {text}");
        text
    }

    fn json(&self, args: &[&str]) -> Value {
        let text = self.ok(args);
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{args:?}: {error}: {text}"))
    }

    fn scan(&self) -> Value {
        self.json(&["indie", "scan", "--json"])
    }

    fn plan(&self) -> Value {
        self.json(&["indie", "run", "--json"])
    }

    /// Fill in every field of a bet, with `measure` as its command.
    fn fill(&self, name: &str, kind: &str, measure: &str) {
        self.fill_with_pivot(name, kind, measure, "3");
    }
    fn fill_with_pivot(&self, name: &str, kind: &str, measure: &str, pivot: &str) {
        let hypothesis = format!("{CANARY} people pay for {name}");
        self.ok(&[
            "indie",
            "bet",
            name,
            "--kind",
            kind,
            "--hypothesis",
            &hypothesis,
            "--metric",
            "weekly users",
            "--success",
            "10",
            "--pivot",
            pivot,
            "--measure",
            measure,
            "--yes",
        ]);
    }

    fn activate(&self, name: &str) {
        self.fill(name, "product", FIVE);
        self.decide(name, "activate");
    }

    fn decide(&self, name: &str, decision: &str) {
        self.ok(&["indie", "decide", name, decision, "--yes"]);
    }

    /// Record a reading the owner typed.
    fn value(&self, name: &str, value: &str) -> String {
        self.ok(&["indie", "measure", name, "--value", value, "--yes"])
    }

    /// The readings of one bet, oldest first.
    fn readings(&self, name: &str) -> Vec<Value> {
        let path = self.home.data.join("indie/measures.jsonl");
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|row| row["bet"] == name && row["removed"] != true)
            .collect()
    }

    fn saved_bet(&self, name: &str) -> Value {
        let path = self.home.data.join("indie/bets.yaml");
        let text = std::fs::read_to_string(path).unwrap();
        let bets = careerbrew_setup::value::yaml_read(&text).unwrap();
        let bets = bets.get("bets").unwrap_or(&bets);
        bets.get(name).unwrap().clone()
    }

    fn state(&self, name: &str) -> String {
        self.saved_bet(name)["state"]
            .as_str()
            .unwrap_or("")
            .to_owned()
    }
}

/// Set the asks of one bet's logged days.
fn set_asks(indie: &Indie, name: &str, asks: u8) {
    let path = indie.home.data.join("indie/days.jsonl");
    let lines: String = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|line| {
            let mut row: Value = serde_json::from_str(line).unwrap();
            if row["bet"] == name {
                row["asks"] = asks.into();
            }
            format!("{row}\n")
        })
        .collect();
    std::fs::write(&path, lines).unwrap();
}

/// The plan's row for one bet.
fn row<'a>(plan: &'a Value, name: &str) -> &'a Value {
    plan["bets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["bet"] == name)
        .unwrap_or_else(|| panic!("no {name}: {plan}"))
}

fn slots(plan: &Value) -> Vec<&str> {
    let mut slots: Vec<&str> = plan["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    slots.sort_unstable();
    slots
}

/// Record one day's hours for a bet, as on `day`.
fn log_day(indie: &mut Indie, name: &str, hours: &str, day: &str) {
    indie.home.env.retain(|(key, _)| key != "CAREERBREW_NOW");
    with_env(
        &mut indie.home,
        "CAREERBREW_NOW",
        &format!("{day}T10:00:00+00:00"),
    );
    indie.ok(&["indie", "end", "--hours", &format!("{name}={hours}")]);
    indie.home.env.retain(|(key, _)| key != "CAREERBREW_NOW");
    with_env(&mut indie.home, "CAREERBREW_NOW", NOW);
}

#[test]
fn a_scan_finds_repos_two_levels_deep_and_proposes_each_once() {
    let indie = Indie::new("indie-scan");
    let first = indie.scan();
    assert_eq!(first["bets"], json!(["alpha", "beta", "gamma"]), "{first}");
    assert_eq!(first["added"], json!(["alpha", "beta", "gamma"]), "{first}");
    assert_eq!(indie.scan()["added"], json!([]));
    for name in ["alpha", "beta", "gamma"] {
        assert_eq!(indie.state(name), "proposed");
    }
}

#[test]
fn the_repo_setting_limits_the_bets() {
    let indie = Indie::new("indie-limit");
    indie.ok(&["config", "set", "indie_repos", "alpha, gamma"]);
    assert_eq!(indie.scan()["bets"], json!(["alpha", "gamma"]));
}

#[test]
fn a_bet_with_no_hypothesis_is_a_question_not_work() {
    let indie = Indie::new("indie-question");
    let plan = indie.plan();
    assert_eq!(plan["sessions"], json!([]), "{plan}");
    assert_eq!(plan["questions"], json!(["alpha", "beta", "gamma"]));
    for bet in plan["bets"].as_array().unwrap() {
        assert_eq!(bet["next"]["kind"], "question", "{plan}");
        assert_eq!(bet["slot"], false, "{plan}");
    }
    assert_eq!(
        plan["coverage"],
        json!({"repos": 3, "with_next_action": 3, "with_task": 0})
    );
}

#[test]
fn only_the_owner_activates_a_bet_and_only_with_every_field() {
    let indie = Indie::new("indie-activate");
    indie.scan();
    indie.refused(&["indie", "decide", "alpha", "activate"], "--yes");
    indie.refused(
        &["indie", "decide", "alpha", "activate", "--yes"],
        "lacks kind, hypothesis, metric, success, pivot, measure",
    );
    assert_eq!(indie.state("alpha"), "proposed");
    indie.activate("alpha");
    assert_eq!(indie.state("alpha"), "active");
    let projects = std::fs::read_to_string(indie.home.data.join("work/projects.yaml")).unwrap();
    assert!(projects.contains("alpha"), "{projects}");
}

#[test]
fn a_typed_number_needs_the_owners_yes() {
    let indie = Indie::new("indie-confirm");
    indie.scan();
    indie.activate("alpha");
    let before = indie.readings("alpha");
    for args in [
        &["indie", "goal", "--monthly", "2", "--json"][..],
        &[
            "indie", "income", "--month", "2026-10", "--amount", "0", "--json",
        ],
        &["indie", "measure", "alpha", "--value", "0", "--json"],
    ] {
        let said = indie.refused(args, "--yes");
        for word in ["percent", "KEEP", "WATCH", "PIVOT"] {
            assert!(!said.contains(word), "{args:?}: {said}");
        }
    }
    assert_eq!(indie.readings("alpha"), before);
    assert!(!indie.home.data.join("indie/goal.yaml").exists());
    assert!(!indie.home.data.join("indie/income.jsonl").exists());
}

#[test]
fn an_active_bet_gets_a_session_on_its_first_unblocked_task() {
    let indie = Indie::new("indie-session");
    indie.scan();
    indie.activate("alpha");
    let plan = indie.plan();
    assert_eq!(plan["sessions"], json!(["alpha"]), "{plan}");
    let top = &plan["bets"][0];
    assert_eq!(top["bet"], "alpha", "{plan}");
    assert_eq!(top["slot"], true, "{plan}");
    assert_eq!(top["next"]["kind"], "task", "{plan}");
    assert_eq!(top["next"]["id"], "open-alpha", "{plan}");
    assert_eq!(top["next"]["priority"], "P1", "{plan}");
}

#[test]
fn a_bet_prefers_its_own_first_open_task() {
    let indie = Indie::new("indie-own-task");
    indie.scan();
    indie.activate("alpha");
    let queue = indie.apps.join("alpha/TASKS.md");
    let text = "## P0\n- [ ] Project work\n  - **ID**: general\n\
         - [x] Finished\n  - **ID**: finished\n  - **Bet**: alpha\n\
         - [ ] Another bet\n  - **ID**: other\n  - **Bet**: alpha-two\n\
         - [ ] Waiting\n  - **ID**: waiting\n  - **Bet**: alpha\n  - **Blocked by**: owner\n\
         ## P1\n- [ ] First matching task\n  - **Bet**: alpha\n  - **ID**: sample\n\
         - [ ] Later matching task\n  - **ID**: later\n  - **Bet**: alpha\n";
    std::fs::write(&queue, text).unwrap();
    let plan = indie.plan();
    let next = &row(&plan, "alpha")["next"];
    assert_eq!(next["id"], "sample", "{next}");
    assert_eq!(next["priority"], "P1", "{next}");
    let other = text.replace("**Bet**: alpha\n", "**Bet**: beta\n");
    std::fs::write(&queue, other).unwrap();
    assert_eq!(row(&indie.plan(), "alpha")["next"]["id"], "general");
}

#[test]
fn a_github_issue_queue_prefers_the_bets_own_issue() {
    let mut indie = Indie::new("indie-issues");
    indie.scan();
    indie.activate("alpha");
    indie.ok(&["config", "set", "indie_red_first", "false"]);
    std::fs::write(
        indie.apps.join("alpha/Agentfile.yaml"),
        "task_backend: github-issues\nrepo: example/project\n",
    )
    .unwrap();
    let rows = json!([[
        {"number": 1, "body": "- **ID**: general", "labels": [{"name": "priority/P0"}]},
        {"number": 2, "body": "- **ID**: waiting\n- **Bet**: alpha", "labels": [{"name": "blocked"}]},
        {"number": 3, "body": "- **ID**: sample-task\n- **Bet**: alpha", "labels": [{"name": "priority/P1"}]},
    ]]);
    let rows_file = indie.home.home.join("issues.json");
    std::fs::write(&rows_file, rows.to_string()).unwrap();
    let gh = format!(
        "case \"$*\" in *'repos/example/project/issues?state=open&labels=tasks.md&per_page=100') cat '{}';; *) exit 1;; esac",
        rows_file.display()
    );
    fake_tools(&mut indie.home, &[("gh", &gh)]);
    let plan = indie.plan();
    assert_eq!(row(&plan, "alpha")["next"]["id"], "sample-task", "{plan}");
    let privacy = include_str!("../../../docs/privacy.md");
    assert!(privacy.lines().any(|line| {
        line.contains("`indie run`")
            && line.contains("github-issues")
            && line.contains("open issues")
            && line.contains("`indie_red_first` is off")
    }));
    // The same issues now name another bet.
    let other = rows.to_string().replace("**Bet**: alpha", "**Bet**: other");
    std::fs::write(&rows_file, other).unwrap();
    assert_eq!(row(&indie.plan(), "alpha")["next"]["id"], "general");
}

#[test]
fn the_plan_carries_the_attention_legend_and_no_name_colors() {
    let indie = Indie::new("indie-legend");
    indie.scan();
    indie.activate("alpha");
    let plan = indie.plan();
    assert!(plan.get("session_colors").is_none(), "{plan}");
    let said = plan["attention"].to_string();
    for emoji in ["🔴", "🟡", "🟢", "⚪"] {
        assert!(said.contains(emoji), "{said}");
    }
    assert!(plan["flow"].to_string().contains("re-title"), "{plan}");
    assert!(plan["contract"]
        .to_string()
        .contains("re-title it each time"));
}

#[test]
fn two_readings_under_the_pivot_line_hold_a_bet_until_the_owner_decides() {
    let indie = Indie::new("indie-held");
    indie.scan();
    indie.activate("alpha");
    indie.value("alpha", "1");
    assert_eq!(indie.plan()["sessions"], json!(["alpha"]));
    let said = indie.value("alpha", "2");
    assert!(said.contains("held until the owner decides"), "{said}");
    let plan = indie.plan();
    assert_eq!(plan["sessions"], json!([]), "{plan}");
    assert!(plan["questions"]
        .as_array()
        .unwrap()
        .contains(&json!("alpha")));
    assert_eq!(row(&plan, "alpha")["next"]["kind"], "decide", "{plan}");
    indie.decide("alpha", "persevere");
    assert_eq!(indie.plan()["sessions"], json!(["alpha"]));
    indie.value("alpha", "12");
    indie.value("alpha", "1");
    assert_eq!(indie.plan()["sessions"], json!(["alpha"]));
}

#[test]
fn readings_are_keep_watch_or_pivot_and_lower_is_better_flips_them() {
    let mut owner = Indie::new("indie-status-owner");
    with_env(&mut owner.home, "CAREERBREW_NATIVE_STDOUT_TTY", "1");
    owner.scan();
    owner.activate("alpha");
    let seen = |value: &str| {
        let said = owner.ok(&[
            "indie", "measure", "alpha", "--value", value, "--yes", "--json",
        ]);
        serde_json::from_str::<Value>(&said).unwrap()["status"].clone()
    };
    for (value, want) in [("12", "KEEP"), ("5", "WATCH"), ("2", "PIVOT")] {
        assert_eq!(seen(value), want);
    }
    owner.ok(&[
        "indie",
        "bet",
        "alpha",
        "--lower-is-better",
        "--success",
        "3",
        "--pivot",
        "10",
        "--yes",
    ]);
    for (value, want) in [("2", "KEEP"), ("5", "WATCH"), ("12", "PIVOT")] {
        assert_eq!(seen(value), want);
    }
}

#[test]
fn a_measure_command_with_shell_syntax_is_refused_before_it_is_saved() {
    let indie = Indie::new("indie-shell");
    indie.scan();
    indie.ok(&["indie", "bet", "alpha", "--measure", FIVE]);
    for (command, reason) in [
        ("~/bin/tool", "~"),
        ("tool&&next", "&&"),
        ("tool|next", "|"),
        ("tool;next", ";"),
        ("cd folder", "cd"),
    ] {
        let args = ["indie", "bet", "alpha", "--yes", "--measure", command];
        let said = indie.refused(&args, "no shell");
        assert!(said.contains(reason), "{command}: {said}");
        assert_eq!(indie.saved_bet("alpha")["measure"], FIVE, "{command}");
    }
    indie.ok(&["indie", "measure", "alpha"]);
    assert_eq!(indie.readings("alpha")[0]["value"], 5.0);
}

#[test]
fn quoted_and_escaped_words_reach_the_command_as_text() {
    let indie = Indie::new("indie-quoted");
    indie.scan();
    let command = r#"sh -c 'echo $#' sh '~/demo' "&&" \| ';' cd"#;
    indie.ok(&["indie", "bet", "alpha", "--measure", command]);
    indie.ok(&["indie", "measure", "alpha"]);
    assert_eq!(indie.readings("alpha")[0]["value"], 5.0);
}

#[test]
fn a_measure_command_runs_in_the_repo_and_must_print_a_number() {
    let indie = Indie::new("indie-repo-command");
    indie.scan();
    std::fs::write(indie.apps.join("alpha/value.txt"), "users\n7\n").unwrap();
    indie.ok(&["indie", "bet", "alpha", "--measure", "cat value.txt"]);
    indie.ok(&["indie", "measure", "alpha"]);
    assert_eq!(indie.readings("alpha")[0]["value"], 7.0);
    indie.ok(&["indie", "bet", "alpha", "--measure", "echo none", "--yes"]);
    indie.refused(&["indie", "measure", "alpha"], "must print a number");
    // Intentional Python difference (#769). A missing sample is not a broken command.
    indie.ok(&[
        "indie",
        "bet",
        "alpha",
        "--measure",
        "echo no data yet",
        "--yes",
    ]);
    indie.refused(&["indie", "measure", "alpha"], "no data yet");
    assert_eq!(indie.readings("alpha").len(), 1);
}

#[test]
fn a_failed_measure_command_records_no_reading() {
    let indie = Indie::new("indie-failed");
    indie.scan();
    indie.activate("alpha");
    let fails = "sh -c 'echo 0; exit 3'";
    indie.ok(&["indie", "bet", "alpha", "--measure", fails, "--yes"]);
    indie.refused(
        &["indie", "measure", "alpha"],
        "failed (exit 3): no reading recorded",
    );
    let readings = indie.readings("alpha");
    assert_eq!(readings.len(), 1, "{readings:?}");
    assert_eq!(readings[0]["baseline"], true, "{readings:?}");
    indie.refused(
        &["indie", "bet", "alpha", "--measure", "echo 'open", "--yes"],
        "unbalanced quote",
    );
}

#[test]
fn a_bet_is_activated_only_with_a_measure_command_that_runs() {
    let indie = Indie::new("indie-baseline");
    indie.scan();
    indie.ok(&[
        "indie",
        "bet",
        "alpha",
        "--kind",
        "product",
        "--hypothesis",
        "people pay",
        "--metric",
        "weekly users",
        "--success",
        "10",
        "--pivot",
        "3",
    ]);
    let activate = ["indie", "decide", "alpha", "activate", "--yes"];
    indie.refused(&activate, "lacks measure");
    assert_eq!(indie.state("alpha"), "proposed");
    assert!(indie.readings("alpha").is_empty());
    indie.ok(&["indie", "bet", "alpha", "--measure", "sh -c 'exit 4'"]);
    indie.refused(&activate, "baseline reading failed");
    assert_eq!(indie.state("alpha"), "proposed");
    assert!(indie.readings("alpha").is_empty());
    indie.ok(&["indie", "bet", "alpha", "--measure", "echo 1", "--yes"]);
    indie.ok(&activate);
    assert_eq!(indie.state("alpha"), "active");
    let readings = indie.readings("alpha");
    assert_eq!(readings.len(), 1, "{readings:?}");
    assert_eq!(readings[0]["value"], 1.0);
    assert_eq!(readings[0]["baseline"], true);
    // One low reading after the baseline: the baseline never counts.
    indie.value("alpha", "1");
    assert_eq!(indie.plan()["sessions"], json!(["alpha"]));
}

#[test]
fn an_active_bet_with_no_command_builds_the_measurement_first() {
    let indie = Indie::new("indie-build-measure");
    indie.scan();
    indie.activate("alpha");
    indie.ok(&["indie", "bet", "alpha", "--measure", "", "--yes"]);
    let plan = indie.plan();
    let alpha = row(&plan, "alpha");
    assert_eq!(alpha["slot"], true, "{plan}");
    assert_eq!(alpha["next"]["kind"], "measure", "{plan}");
    assert!(alpha["reason"]
        .as_str()
        .unwrap()
        .contains("measurement comes first"));
}

#[test]
fn an_active_bet_that_lost_a_field_gets_no_session() {
    let indie = Indie::new("indie-lost");
    indie.scan();
    indie.activate("alpha");
    indie.ok(&["indie", "bet", "alpha", "--metric", ""]);
    let plan = indie.plan();
    assert_eq!(plan["sessions"], json!([]), "{plan}");
    assert!(plan["questions"]
        .as_array()
        .unwrap()
        .contains(&json!("alpha")));
    let alpha = row(&plan, "alpha");
    assert_eq!(alpha["next"]["kind"], "question", "{plan}");
    assert!(alpha["reason"].as_str().unwrap().contains("lacks metric"));
}

#[test]
fn tool_bets_get_at_most_one_session_a_day() {
    let indie = Indie::new("indie-tools");
    indie.scan();
    for (name, kind) in [
        ("alpha", "enabler"),
        ("gamma", "enabler"),
        ("beta", "product"),
    ] {
        indie.fill(name, kind, FIVE);
        indie.decide(name, "activate");
    }
    let plan = indie.plan();
    assert_eq!(row(&plan, "beta")["slot"], true, "{plan}");
    let (with, without): (Vec<_>, Vec<_>) = ["alpha", "gamma"]
        .into_iter()
        .map(|name| row(&plan, name))
        .partition(|bet| bet["slot"] == true);
    assert_eq!((with.len(), without.len()), (1, 1), "{plan}");
    assert!(without[0]["reason"]
        .as_str()
        .unwrap()
        .contains("at most 1 tool bet a day"));
}

// Intentional differences from Python (#3369).
#[test]
fn a_keep_reading_cannot_release_a_hold() {
    let indie = Indie::new("held-after-keep");
    indie.scan();
    indie.fill_with_pivot("alpha", "product", FIVE, "5");
    indie.decide("alpha", "activate");
    indie.value("alpha", "1");
    indie.value("alpha", "2");
    let message = indie.value("alpha", "12");
    let plan = indie.plan();
    assert_eq!(row(&plan, "alpha")["next"]["kind"], "decide");
    assert_eq!(plan["sessions"], json!([]));
    assert!(message.contains("held until the owner decides"));
}

#[test]
fn inactive_project_leaves_the_slot_for_the_next_bet() {
    let indie = Indie::new("inactive-slot");
    indie.ok(&["config", "set", "work_session_cap", "1"]);
    indie.ok(&["config", "set", "indie_repos", "alpha, beta"]);
    for subject in ["feat: one", "fix: two"] {
        indie.git(
            &indie.apps.join("beta"),
            &["commit", "--allow-empty", "-m", subject],
            NOW,
        );
    }
    indie.scan();
    indie.activate("alpha");
    indie.activate("beta");
    assert_eq!(indie.plan()["sessions"], json!(["alpha"]));
    indie.ok(&[
        "work",
        "project",
        "deactivate",
        "alpha",
        "--reason",
        "On hold",
    ]);
    assert_eq!(indie.plan()["sessions"], json!(["beta"]));
}

#[test]
fn an_unmerged_feature_is_not_an_outcome() {
    let indie = Indie::new("remote-main");
    let path = indie.apps.join("beta");
    indie.git(
        &path,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
        NOW,
    );
    indie.git(&path, &["checkout", "-b", "feature"], NOW);
    indie.git(
        &path,
        &["commit", "--allow-empty", "-m", "feat: export"],
        "2026-11-18T12:00:00+00:00",
    );
    indie.scan();
    indie.activate("beta");
    assert!(row(&indie.plan(), "beta")["reason"]
        .as_str()
        .unwrap()
        .contains("(0 outcome(s)"));
}

#[test]
fn a_removed_checkout_does_not_reopen_a_kill_decision() {
    let indie = Indie::new("gone-killed");
    indie.ok(&["config", "set", "indie_repos", "alpha"]);
    indie.scan();
    indie.activate("alpha");
    indie.decide("alpha", "kill");
    std::fs::remove_dir_all(indie.apps.join("alpha")).unwrap();
    let plan = indie.plan();
    assert_eq!(plan["questions"], json!([]));
    assert_eq!(plan["sessions"], json!([]));
    assert_eq!(row(&plan, "alpha")["state"], "killed");
}

#[test]
fn paused_and_killed_bets_get_no_session() {
    let indie = Indie::new("indie-paused");
    indie.scan();
    indie.activate("alpha");
    indie.activate("beta");
    indie.decide("alpha", "pause");
    indie.decide("beta", "kill");
    let plan = indie.plan();
    assert_eq!(plan["sessions"], json!([]), "{plan}");
    assert!(!plan["questions"]
        .as_array()
        .unwrap()
        .contains(&json!("alpha")));
}

#[test]
fn sessions_move_toward_the_bet_whose_work_pays_back() {
    let mut indie = Indie::new("indie-rank");
    indie.scan();
    for name in ["alpha", "beta", "gamma"] {
        indie.activate(name);
    }
    indie.ok(&["config", "set", "work_session_cap", "2"]);
    let first = indie.plan();
    assert_eq!(slots(&first), ["alpha", "gamma"]);
    assert_eq!(row(&first, "alpha")["rank"], 1, "{first}");
    log_day(&mut indie, "alpha", "2", "2026-11-18");
    log_day(&mut indie, "beta", "2", "2026-11-18");
    let plan = indie.plan();
    assert_eq!(row(&plan, "gamma")["rank"], 1, "{plan}");
    assert_eq!(slots(&plan), ["alpha", "gamma"], "{plan}");
    let score = |name: &str| row(&plan, name)["score"].as_f64().unwrap();
    assert!(score("alpha") > score("beta"), "{plan}");
    log_day(&mut indie, "gamma", "2", "2026-11-18");
    let plan = indie.plan();
    assert_eq!(row(&plan, "alpha")["rank"], 1, "{plan}");
}

/// The ranking rule: with `y` outcomes per agent-hour since a bet's first
/// session, the score is `y / (y + 1) + 0.3 * sqrt(ln(all + 1) / mine)`.
#[test]
fn a_score_is_the_payback_plus_a_bonus_for_fewer_sessions() {
    let mut indie = Indie::new("indie-score");
    indie.scan();
    for name in ["alpha", "beta", "gamma"] {
        indie.activate(name);
    }
    let score = |plan: &Value, name: &str| row(plan, name)["score"].as_f64().unwrap();
    log_day(&mut indie, "alpha", "1", "2026-11-18");
    log_day(&mut indie, "beta", "2", "2026-11-18");
    // alpha: 2 outcomes in 1 hour, so y = 2 and y / (y + 1) = 2 / 3. beta: none.
    let plan = indie.plan();
    assert!(row(&plan, "gamma")["score"].is_null(), "{plan}");
    assert_eq!(score(&plan, "alpha"), 0.9811, "{plan}");
    assert_eq!(score(&plan, "beta"), 0.3144, "{plan}");
    log_day(&mut indie, "gamma", "2", "2026-11-18");
    log_day(&mut indie, "beta", "2", "2026-11-19");
    // Neither paid back: the bet with one session beats the one with two.
    let plan = indie.plan();
    assert_eq!(score(&plan, "beta"), 0.2691, "{plan}");
    assert_eq!(score(&plan, "gamma"), 0.3806, "{plan}");
    assert!(row(&plan, "gamma")["rank"].as_u64() < row(&plan, "beta")["rank"].as_u64());
}

/// Weekly outcomes and hours per outcome for three two-hour sessions per day.
fn simulate(seed: u32, ranked: bool) -> [(f64, f64); 8] {
    let mut rng = rand_mt::Mt::new_with_key([seed]);
    let yields = [0.1, 0.2, 0.3, 0.5, 0.7, 0.9, 1.2];
    let mut plays = [0usize; 7];
    let mut outcomes = [0.0; 7];
    let mut weeks = [0.0; 8];
    for day in 0..40 {
        let mut order = [0, 1, 2, 3, 4, 5, 6];
        if ranked {
            let score = |i: usize| {
                if plays[i] == 0 {
                    return f64::INFINITY;
                }
                careerbrew_cli::steps::rust28b2_indie::session_score(
                    outcomes[i],
                    2.0 * plays[i] as f64,
                    plays[i],
                    day * 3,
                )
            };
            order.sort_by(|&a, &b| score(b).total_cmp(&score(a)));
        } else {
            order.rotate_left(day * 3 % 7);
        }
        for &i in &order[..3] {
            plays[i] += 1;
            for _ in 0..8 {
                // Python Random.random uses the high 27 and 26 bits of successive words.
                let high = u64::from(rng.next_u32() >> 5);
                let low = u64::from(rng.next_u32() >> 6);
                let draw = ((high << 26) | low) as f64 / (1u64 << 53) as f64;
                if draw < yields[i] / 4.0 {
                    outcomes[i] += 1.0;
                    weeks[day / 5] += 1.0;
                }
            }
        }
    }
    let cost = |n: f64| careerbrew_career::py::round(30.0 / n.max(1.0), 3);
    weeks.map(|n| (n, cost(n)))
}

#[test]
fn ranking_beats_round_robin_over_eight_weeks() {
    assert_eq!(simulate(7, true), simulate(7, true));
    let periods = |weeks: [(f64, f64); 8]| {
        [0, 6].map(|i| (weeks[i].0 + weeks[i + 1].0, weeks[i].1 + weeks[i + 1].1))
    };
    let mut gains = Vec::new();
    let (mut early, mut late, mut baseline) = (0.0, 0.0, 0.0);
    let (mut first_cost, mut last_cost) = (0.0, 0.0);
    for seed in 100..300 {
        let [first, last] = periods(simulate(seed, true));
        let control = periods(simulate(seed, false))[1];
        early += first.0;
        late += last.0;
        baseline += control.0;
        first_cost += first.1;
        last_cost += last.1;
        gains.push(1.0 - last.1 / control.1);
    }
    gains.sort_by(f64::total_cmp);
    assert!(gains[0] > 0.0 && gains[20] >= 0.20, "{gains:?}");
    assert!(gains.iter().sum::<f64>() / 200.0 >= 0.30);
    assert!(last_cost < 0.85 * first_cost);
    assert!(late > 1.15 * early && late > 1.4 * baseline);
}

/// Every file under `root`.
fn tree(root: &std::path::Path) -> Vec<PathBuf> {
    let mut folders = vec![root.to_owned()];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files
}

/// The `agent_hours` and other numbers of each week of `indie review`.
fn weeks(review: &Value, key: &str) -> Vec<Value> {
    review["weeks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|week| week[key].clone())
        .collect()
}

#[test]
fn a_review_counts_outcomes_per_week_and_what_each_one_cost() {
    let mut indie = Indie::new("indie-review");
    indie.scan();
    log_day(&mut indie, "alpha", "3", "2026-11-18");
    set_asks(&indie, "alpha", 1);
    let review = indie.json(&["indie", "review", "--weeks", "4", "--json"]);
    assert_eq!(review["weeks"][3]["asks_per_outcome"], 0.5, "{review}");
    assert_eq!(
        weeks(&review, "week_ending"),
        ["2026-10-29", "2026-11-05", "2026-11-12", "2026-11-19"]
    );
    assert_eq!(weeks(&review, "outcomes"), [0, 1, 1, 2], "{review}");
    let last = &review["weeks"][3];
    assert_eq!(last["agent_hours"], 3.0, "{review}");
    assert_eq!(last["hours_per_outcome"], 1.5, "{review}");
    assert!(review["weeks"][1]["agent_hours"].is_null(), "{review}");
    assert!(review["weeks"][1]["hours_per_outcome"].is_null());
    assert_eq!(
        review["trend"]["outcomes"],
        json!({"earlier": 0.5, "recent": 1.5})
    );
    for (name, outcomes) in [("alpha", 3), ("beta", 0), ("gamma", 1)] {
        let bet = review["bets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|bet| bet["bet"] == name)
            .unwrap();
        assert_eq!(bet["outcomes"], outcomes, "{review}");
    }
}

#[test]
fn the_trend_is_total_cost_over_total_outcomes() {
    let mut indie = Indie::new("indie-trend");
    indie.scan();
    log_day(&mut indie, "alpha", "3", "2026-11-18");
    log_day(&mut indie, "gamma", "4", "2026-11-10");
    set_asks(&indie, "alpha", 1);
    set_asks(&indie, "gamma", 2);
    let review = indie.json(&["indie", "review", "--weeks", "4", "--json"]);
    let cost = &review["trend"]["hours_per_outcome"];
    assert!(cost["earlier"].is_null(), "{review}");
    assert_eq!(cost["recent"], 2.33, "{review}");
    assert_eq!(
        review["trend"]["asks_per_outcome"]["recent"], 1.0,
        "{review}"
    );
    assert_eq!(indie.plan()["coverage"]["with_task"], 0);
    indie.refused(
        &["indie", "goal", "--yes", "--monthly", "100", "--by", "soon"],
        "--by is a date",
    );
}

#[test]
fn agent_hours_come_from_the_owners_command_when_it_is_set() {
    let mut indie = Indie::new("indie-agent-time");
    indie.scan();
    let script = indie.home.home.join("agent-time.sh");
    let text = "if [ \"$1\" = alpha ]; then echo \"{\\\"toolMs\\\": $(($2 * 3600000 / 7))}\"; else echo '{\"toolMs\": 0}'; fi\n";
    std::fs::write(&script, text).unwrap();
    let command = format!("sh {} {{project}} {{days}}", script.display());
    indie.ok(&["config", "set", "indie_agent_time_command", &command]);
    log_day(&mut indie, "alpha", "3", "2026-11-18");
    set_asks(&indie, "alpha", 1);
    let review = indie.json(&["indie", "review", "--weeks", "4", "--json"]);
    let asks = &review["trend"]["asks_per_outcome"];
    assert_eq!(asks["recent"], 0.5, "{review}");
    assert!(asks["earlier"].is_null(), "{review}");
    assert_eq!(weeks(&review, "agent_hours"), [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(review["weeks"][3]["hours_per_outcome"], 0.5, "{review}");
    assert!(review["weeks"][2]["asks_per_outcome"].is_null(), "{review}");
}

#[test]
fn no_amount_and_no_hypothesis_leave_through_agent_output() {
    let indie = Indie::new("indie-private");
    indie.scan();
    indie.activate("alpha");
    indie.ok(&["config", "set", "run_pages", "true"]);
    let mut said = indie.ok(&[
        "indie",
        "goal",
        "--yes",
        "--monthly",
        AMOUNT,
        "--by",
        "2027-12-31",
    ]);
    said += &indie.ok(&[
        "indie", "income", "--yes", "--month", "2026-10", "--amount", "4321.7", "--bet", "alpha",
    ]);
    for args in [
        &["goal"][..],
        &["goal", "--json"],
        &["income", "--json"],
        &["bets", "--json"],
        &["bet", "alpha", "--json"],
        &["bet", "alpha"],
        &["run", "--json"],
        &["review", "--json"],
        &["run"],
        &["review"],
    ] {
        said += &indie.ok(&[&["indie"], args].concat());
    }
    assert!(said.contains("10.0% of the target"), "{said}");
    // Every kept page, so a later command cannot hide the indie day page.
    let pages: Vec<String> = tree(&indie.home.data.join("out/reports"))
        .into_iter()
        .filter(|path| path.extension().is_some_and(|kind| kind == "html"))
        .map(|path| std::fs::read_to_string(path).unwrap())
        .collect();
    assert!(pages.iter().any(|page| page.contains("Indie day")));
    for secret in [AMOUNT, "4321", CANARY] {
        assert!(!said.contains(secret), "{secret}: {said}");
        for page in &pages {
            assert!(!page.contains(secret), "{secret} is on a run page");
        }
    }
}

#[test]
fn the_owner_reads_a_hypothesis_in_their_own_terminal() {
    let mut indie = Indie::new("indie-owner");
    indie.scan();
    indie.activate("alpha");
    with_env(&mut indie.home, "CAREERBREW_NATIVE_STDOUT_TTY", "1");
    let said = indie.ok(&["indie", "bet", "alpha"]);
    assert!(said.contains(CANARY), "{said}");
}

#[test]
fn an_agent_never_sees_a_reading_or_a_line() {
    let indie = Indie::new("indie-agent");
    indie.scan();
    indie.activate("alpha");
    let mut said = indie.value("alpha", "4242");
    said += &indie.ok(&[
        "indie", "measure", "alpha", "--value", "4242", "--yes", "--json",
    ]);
    said += &indie.ok(&["indie", "bet", "alpha", "--json"]);
    assert!(!said.contains("4242") && !said.contains(CANARY), "{said}");
    assert!(said.contains("\"has_success\": true"), "{said}");
    assert!(!said.contains("\"success\""), "{said}");
}

#[test]
fn only_the_owner_changes_a_stored_command_or_line() {
    let indie = Indie::new("indie-change");
    indie.scan();
    indie.activate("alpha");
    let bets = indie.home.data.join("indie/bets.yaml");
    for (flag, value) in [
        ("--measure", "echo 9"),
        ("--measure", ""),
        ("--success", "11"),
        ("--pivot", "4"),
    ] {
        let before = std::fs::read_to_string(&bets).unwrap();
        let args = [
            "indie", "bet", "alpha", flag, value, "--kind", "sponsors", "--users", "5",
        ];
        indie.refused(&args, &format!("changing {flag} of bet alpha"));
        assert_eq!(std::fs::read_to_string(&bets).unwrap(), before);
        assert!(!indie.home.data.join("indie/facts.jsonl").exists());
        indie.ok(&["indie", "bet", "alpha", flag, value, "--yes"]);
        let saved = indie.saved_bet("alpha");
        let field = &saved[flag.trim_start_matches("--")];
        if flag == "--measure" {
            assert_eq!(field, value);
        } else {
            assert_eq!(field.as_f64(), Some(value.parse().unwrap()));
        }
    }
}

#[test]
fn a_wrong_count_is_named_and_nothing_is_saved() {
    let indie = Indie::new("indie-wrong-count");
    indie.scan();
    indie.activate("alpha");
    let before = std::fs::read_to_string(indie.home.data.join("indie/bets.yaml")).unwrap();
    for flag in ["--users", "--mrr"] {
        let arg = format!("{flag}=-1");
        let args = ["indie", "bet", "alpha", "--kind", "sponsors", &arg];
        let want = format!("argument {flag}: use 0 or a larger number");
        let said = indie.refused(&args, &want);
        assert!(!said.contains("damaged"), "{said}");
    }
    let after = std::fs::read_to_string(indie.home.data.join("indie/bets.yaml")).unwrap();
    assert_eq!(after, before);
    assert!(!indie.home.data.join("indie/facts.jsonl").exists());
}

#[test]
fn a_first_or_unchanged_command_and_line_need_no_yes() {
    let indie = Indie::new("indie-first");
    indie.scan();
    let first = [
        "indie",
        "bet",
        "alpha",
        "--measure",
        FIVE,
        "--success",
        "10",
        "--pivot",
        "3",
    ];
    indie.ok(&first);
    indie.ok(&first);
    indie.ok(&["indie", "measure", "alpha"]);
    assert_eq!(indie.readings("alpha")[0]["value"], 5.0);
}

#[test]
fn bad_input_is_refused_with_the_story() {
    let indie = Indie::new("indie-bad");
    indie.scan();
    for args in [
        &["indie", "bet", "nope"][..],
        &["indie", "income", "--yes", "--amount", "5"],
        &["indie", "end", "--hours", "alpha"],
    ] {
        indie.refused(args, "breaks US-112");
    }
    let negative = ["indie", "goal", "--yes", "--monthly", "-5"];
    indie.refused(
        &negative,
        "the monthly income target is a number above 0 (breaks US-112)",
    );
    assert!(!indie.home.data.join("indie/goal.yaml").exists());
}

/// The model id that `config/models.yaml` ships for a session alias.
fn shipped(alias: &str) -> String {
    let text = include_str!("../../../config/models.yaml");
    let models = careerbrew_setup::value::yaml_read(text).unwrap();
    models["session_models"][alias].as_str().unwrap().to_owned()
}

#[test]
fn a_session_starts_on_the_default_or_chosen_model_and_effort() {
    let indie = Indie::new("indie-model");
    let start = indie.plan()["session_start"].clone();
    assert_eq!(
        (&start["model"], &start["effort"]),
        (&json!("opus"), &json!("low")),
        "{start}"
    );
    assert_eq!(start["model_id"], shipped("opus"), "{start}");
    indie.ok(&["config", "set", "indie_session_model", "sonnet"]);
    indie.ok(&["config", "set", "indie_session_effort", "medium"]);
    let start = indie.plan()["session_start"].clone();
    assert_eq!(start["model"], "sonnet", "{start}");
    assert_eq!(start["effort"], "medium", "{start}");
    assert_eq!(start["model_id"], shipped("sonnet"), "{start}");
    let settings = indie.ok(&["config", "show"]);
    let effort = settings
        .lines()
        .find(|line| line.starts_with("indie_session_effort"))
        .unwrap();
    let words: Vec<&str> = effort.split_whitespace().take(3).collect();
    assert_eq!(words, ["indie_session_effort", "medium", "settings.yaml"]);
    assert!(start.get("warning").is_none(), "{start}");
    indie.ok(&["config", "set", "indie_session_model", "haiku"]);
    let start = indie.plan()["session_start"].clone();
    assert_eq!(start["model"], "haiku", "{start}");
    assert_eq!(start["model_id"], shipped("haiku"), "{start}");
    assert!(start.get("warning").is_none(), "{start}");
}

#[test]
fn a_bad_session_effort_or_model_is_refused_and_the_old_value_stays() {
    let indie = Indie::new("indie-bad-model");
    let settings = indie.home.data.join("settings.yaml");
    let before = std::fs::read(&settings).unwrap();
    let (code, said) = indie.run(&["config", "set", "indie_session_effort", "turbo"]);
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains("use one of low, medium, high, xhigh, max"),
        "{said}"
    );
    assert_eq!(std::fs::read(&settings).unwrap(), before);
    let (code, said) = indie.run(&["config", "set", "indie_session_model", "claude-opus-5-5"]);
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("use one of"), "{said}");
    assert_eq!(std::fs::read(&settings).unwrap(), before);
    let start = indie.plan()["session_start"].clone();
    assert!(start.get("warning").is_none(), "{start}");
    assert_eq!(start["model"], "opus", "{start}");
    assert_eq!(start["effort"], "low", "{start}");
}

#[test]
fn a_hand_edited_bad_model_or_effort_falls_back_with_a_warning() {
    let indie = Indie::new("indie-hand-edit");
    let settings = indie.home.data.join("settings.yaml");
    let base = std::fs::read_to_string(&settings).unwrap();
    let write = |extra: &str| std::fs::write(&settings, format!("{base}{extra}")).unwrap();
    write("indie_session_model: gone\nindie_session_effort: Low\n");
    let start = indie.plan()["session_start"].clone();
    assert_eq!(start["model_id"], shipped("opus"), "{start}");
    assert_eq!(start["model"], "opus", "{start}");
    assert_eq!(start["effort"], "low", "{start}");
    let warning = start["warning"].as_str().unwrap();
    assert!(warning.contains("indie_session_model 'gone'"), "{warning}");
    assert!(warning.contains("indie_session_effort 'Low'"), "{warning}");
    write("indie_session_model: sonnet\nindie_session_effort: turbo\n");
    let start = indie.plan()["session_start"].clone();
    assert_eq!(start["model"], "sonnet", "{start}");
    assert_eq!(start["model_id"], shipped("sonnet"), "{start}");
    assert_eq!(start["effort"], "low", "{start}");
    let warning = start["warning"].as_str().unwrap();
    assert!(
        warning.contains("indie_session_effort 'turbo'"),
        "{warning}"
    );
    assert!(!warning.contains("indie_session_model"), "{warning}");
}

#[test]
fn a_first_reading_day_refuses_early_and_plans_only_due_bets() {
    let mut indie = Indie::new("indie-first-reading");
    indie.scan();
    indie.ok(&["indie", "bet", "alpha", "--first-reading", "2026-11-20"]);
    indie.activate("alpha");
    indie.activate("beta");
    let early = ["indie", "measure", "alpha", "--value", "0", "--yes"];
    indie.refused(&early, "2026-11-20");
    let baseline = indie.readings("alpha");
    assert_eq!(baseline.len(), 1);
    assert_eq!(baseline[0]["baseline"], true);
    assert_eq!(indie.plan()["measure_bets"], json!(["beta"]));
    indie.home.env.retain(|(key, _)| key != "CAREERBREW_NOW");
    with_env(
        &mut indie.home,
        "CAREERBREW_NOW",
        "2026-11-20T12:00:00+00:00",
    );
    let due = indie.plan()["measure_bets"].clone();
    let mut due: Vec<&str> = due
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    due.sort_unstable();
    assert_eq!(due, ["alpha", "beta"]);
    indie.value("alpha", "0");
    let readings = indie.readings("alpha");
    assert_eq!(readings.len(), 2);
    assert_eq!(readings[0], baseline[0]);
    assert_eq!(readings[1]["status"], "PIVOT");
}

#[test]
fn removing_the_last_reading_keeps_other_bets_and_the_decision() {
    let indie = Indie::new("indie-undo");
    indie.scan();
    indie.activate("alpha");
    indie.activate("beta");
    indie.value("alpha", "0");
    indie.decide("alpha", "persevere");
    indie.value("beta", "7");
    let undo = ["indie", "measure", "alpha", "--remove-last"];
    indie.refused(&undo, "--yes");
    assert_eq!(indie.readings("alpha").len(), 2);
    let confirmed = ["indie", "measure", "alpha", "--remove-last", "--yes"];
    indie.ok(&confirmed);
    let left = indie.readings("alpha");
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0]["baseline"], true);
    assert_eq!(indie.readings("beta").last().unwrap()["value"], 7.0);
    indie.value("alpha", "0");
    indie.value("alpha", "0");
    let plan = indie.plan();
    assert_eq!(row(&plan, "alpha")["next"]["kind"], "decide", "{plan}");
    indie.ok(&confirmed);
    let plan = indie.plan();
    assert_ne!(row(&plan, "alpha")["next"]["kind"], "decide", "{plan}");
}

const SPONSORS: &str = env!("CARGO_BIN_EXE_careerbrew-sponsors-count");

/// GitHub's recorded answer with `count` active sponsors.
fn sponsors_reply(count: Value) -> String {
    json!({"data": {"viewer": {"sponsorshipsAsMaintainer": {"totalCount": count}}}}).to_string()
}

/// Point recorded GitHub answers at a folder; returns the GraphQL file.
fn github_fixture(indie: &mut Indie) -> PathBuf {
    let fixtures = indie.home.home.join("http");
    std::fs::create_dir_all(fixtures.join("api.github.com")).unwrap();
    let dir = fixtures.to_str().unwrap().to_owned();
    with_env(&mut indie.home, "CAREERBREW_HTTP_FIXTURES", &dir);
    fixtures.join("api.github.com/graphql.json")
}

/// Put a `gh` that runs `script` first on PATH.
fn fake_gh(indie: &mut Indie, script: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let tools = indie.home.home.join("gh-tools");
    std::fs::create_dir_all(&tools).unwrap();
    let gh = tools.join("gh");
    std::fs::write(&gh, script).unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = format!("{}:/usr/bin:/bin", tools.display());
    with_env(&mut indie.home, "PATH", &path);
    gh
}

fn sponsors(indie: &Indie) -> (i32, String, String) {
    let mut command = Command::new(SPONSORS);
    base(&mut command, &indie.home);
    let done = command.output().unwrap();
    (
        done.status.code().unwrap(),
        String::from_utf8(done.stdout).unwrap(),
        String::from_utf8(done.stderr).unwrap(),
    )
}

#[test]
fn a_sponsors_measure_records_a_zero_reading_and_reports_its_day() {
    let mut indie = Indie::new("indie-sponsors-zero");
    let reply = github_fixture(&mut indie);
    std::fs::write(&reply, sponsors_reply(json!(0))).unwrap();
    let bins = std::path::Path::new(SPONSORS).parent().unwrap();
    let path = format!("{}:/usr/bin:/bin", bins.display());
    with_env(&mut indie.home, "PATH", &path);
    indie.scan();
    let command = "careerbrew-sponsors-count";
    indie.ok(&["indie", "bet", "alpha", "--measure", command]);
    indie.ok(&["indie", "measure", "alpha"]);
    assert_eq!(indie.readings("alpha")[0]["value"].as_f64(), Some(0.0));
    let failed = json!({"errors": [{"message": CANARY}], "data": {"viewer": null}});
    std::fs::write(&reply, failed.to_string()).unwrap();
    let said = indie.refused(&["indie", "measure", "alpha"], "no reading recorded");
    assert!(!said.contains(CANARY), "{said}");
    let readings = indie.readings("alpha");
    assert_eq!(readings.len(), 1, "{readings:?}");
    let bets = indie.json(&["indie", "bets", "--json"]);
    let day = &readings[0]["at"].as_str().unwrap()[..10];
    assert_eq!(row(&bets, "alpha")["last_read_day"], day, "{bets}");
    assert!(row(&bets, "beta")["last_read_day"].is_null(), "{bets}");
}

#[test]
fn the_sponsors_helper_refuses_invalid_counts() {
    let mut indie = Indie::new("indie-sponsors-invalid");
    let reply = github_fixture(&mut indie);
    for count in [json!(null), json!(true), json!(-1), json!("2")] {
        std::fs::write(&reply, sponsors_reply(count.clone())).unwrap();
        let (code, out, _) = sponsors(&indie);
        assert_eq!((code, out.as_str()), (1, ""), "{count}");
    }
}

#[test]
fn the_sponsors_helper_asks_the_signed_in_account_for_the_count_only() {
    let mut indie = Indie::new("indie-sponsors-account");
    let script = r#"#!/bin/sh
[ "$*" = 'api --hostname github.com graphql -f query={ viewer { sponsorshipsAsMaintainer(first: 1, activeOnly: true, includePrivate: true) { totalCount } } }' ] || exit 1
[ -z "$GH_TOKEN$GITHUB_TOKEN" ] || exit 1
echo '{"data":{"viewer":{"sponsorshipsAsMaintainer":{"totalCount":17}}}}'
"#;
    let gh = fake_gh(&mut indie, script);
    with_env(&mut indie.home, "GH_TOKEN", CANARY);
    with_env(&mut indie.home, "GITHUB_TOKEN", CANARY);
    let (code, out, err) = sponsors(&indie);
    assert_eq!((code, out.as_str()), (0, "17\n"), "{err}");
    std::fs::write(&gh, format!("#!/bin/sh\necho {CANARY} >&2\nexit 1\n")).unwrap();
    let (code, out, err) = sponsors(&indie);
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(!err.contains(CANARY), "{err}");
}

#[test]
fn the_sponsors_helper_stops_before_github_on_a_corporate_machine() {
    let mut indie = Indie::new("indie-sponsors-corporate");
    let asked = indie.home.home.join("asked");
    let script = format!("#!/bin/sh\ntouch '{}'\nexit 1\n", asked.display());
    fake_gh(&mut indie, &script);
    std::fs::write(indie.home.data.join("machine.yaml"), "role: corporate\n").unwrap();
    let (code, out, err) = sponsors(&indie);
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(!asked.exists(), "GitHub was asked");
}

#[test]
fn red_first_prefers_my_open_failure_in_the_current_repo() {
    let mut indie = Indie::new("indie-red-first");
    let reply = github_fixture(&mut indie);
    let pr = json!({"number": 8, "state": "OPEN", "viewerDidAuthor": true,
        "repository": {"nameWithOwner": "example/alpha"},
        "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "FAILURE"}}}]}});
    let found = json!({"data": {"search": {"nodes": [pr]}}});
    std::fs::write(&reply, found.to_string()).unwrap();
    with_env(&mut indie.home, "CB_TEST_GITHUB", "synthetic");
    let repo = indie.apps.join("alpha");
    let remote = "git@github.com:example/alpha.git";
    indie.git(&repo, &["remote", "add", "origin", remote], NOW);
    indie.scan();
    indie.activate("alpha");
    let work = indie.home.data.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let connectors = "connectors:\n- {kind: github, token: 'env:CB_TEST_GITHUB'}\n";
    std::fs::write(work.join("connectors.yaml"), connectors).unwrap();
    assert_eq!(row(&indie.plan(), "alpha")["next"]["kind"], "task");
    indie.ok(&["config", "set", "indie_red_first", "true"]);
    let plan = indie.plan();
    let next = &row(&plan, "alpha")["next"];
    let want = json!({"kind": "red_pr", "number": 8, "do": "fix failing checks on PR #8"});
    assert_eq!(next, &want, "{plan}");
    let other = "https://github.com/example/other.git";
    indie.git(&repo, &["remote", "set-url", "origin", other], NOW);
    assert_eq!(row(&indie.plan(), "alpha")["next"]["id"], "open-alpha");
    indie.git(&repo, &["remote", "set-url", "origin", remote], NOW);
    indie.home.env.retain(|(key, _)| key != "CB_TEST_GITHUB");
    assert_eq!(row(&indie.plan(), "alpha")["next"]["id"], "open-alpha");
}

/// The only way out is a local proxy, which sees each connection to GitHub.
#[test]
fn red_first_sends_no_query_while_it_is_off() {
    let mut indie = Indie::new("indie-red-off");
    let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    proxy.set_nonblocking(true).unwrap();
    let address = format!("http://{}", proxy.local_addr().unwrap());
    with_env(&mut indie.home, "HTTPS_PROXY", &address);
    with_env(&mut indie.home, "CB_TEST_GITHUB", "synthetic");
    let repo = indie.apps.join("alpha");
    let remote = "git@github.com:example/alpha.git";
    indie.git(&repo, &["remote", "add", "origin", remote], NOW);
    indie.scan();
    indie.activate("alpha");
    let work = indie.home.data.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let connectors = "connectors:\n- {kind: github, token: 'env:CB_TEST_GITHUB'}\n";
    std::fs::write(work.join("connectors.yaml"), connectors).unwrap();
    let asked = || {
        let mut lines = Vec::new();
        while let Ok((stream, _)) = proxy.accept() {
            stream.set_nonblocking(false).unwrap();
            let mut line = String::new();
            let mut reader = std::io::BufReader::new(stream);
            std::io::BufRead::read_line(&mut reader, &mut line).unwrap();
            lines.push(line);
        }
        lines
    };
    assert_eq!(row(&indie.plan(), "alpha")["next"]["kind"], "task");
    assert_eq!(asked(), Vec::<String>::new());
    indie.ok(&["config", "set", "indie_red_first", "true"]);
    // The proxy never answers, so the plan falls back to the task.
    assert_eq!(row(&indie.plan(), "alpha")["next"]["kind"], "task");
    let lines = asked();
    let connect = |line: &String| line.starts_with("CONNECT api.github.com:443 ");
    assert!(!lines.is_empty() && lines.iter().all(connect), "{lines:?}");
}

#[test]
fn the_days_hours_and_asks_come_from_the_sessions() {
    let mut indie = Indie::new("indie-end");
    indie.scan();
    indie.activate("alpha");
    indie.ok(&["work", "session", "open", "alpha", "--id", "sess-alpha"]);
    let asked = "Ship the synthetic change?";
    let link = "https://example.com/decision";
    indie.ok(&[
        "work",
        "session",
        "ask",
        "sess-alpha",
        asked,
        "--recheck",
        link,
    ]);
    with_env(
        &mut indie.home,
        "CAREERBREW_NOW",
        "2026-11-19T11:30:00+00:00",
    );
    let rows = indie.json(&["indie", "end", "--json"]);
    let want = json!({"days": [{"id": "2026-11-19:alpha", "day": "2026-11-19", "bet": "alpha",
        "hours": 1.5, "asks": 1, "session": "sess-alpha"}]});
    assert_eq!(rows, want);
    let typed = indie.json(&["indie", "end", "--hours", "alpha=0.5", "--json"]);
    assert_eq!(typed["days"][0]["hours"], 0.5, "{typed}");
    let saved = std::fs::read_to_string(indie.home.data.join("indie/days.jsonl")).unwrap();
    assert_eq!(saved.lines().count(), 1, "{saved}");
}

#[test]
fn the_day_page_lists_the_session_and_the_owners_decisions() {
    let indie = Indie::new("indie-day-page");
    indie.scan();
    indie.activate("alpha");
    indie.ok(&["config", "set", "run_pages", "true"]);
    indie.ok(&["indie", "run"]);
    let page = std::fs::read_dir(indie.home.data.join("out/reports"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            name.starts_with("indie-day-") && name.ends_with(".json")
        })
        .unwrap();
    let page: Value = serde_json::from_str(&std::fs::read_to_string(page).unwrap()).unwrap();
    let counts = json!({"bets": 3, "with_next_action": 3, "sessions": 1, "questions": 2});
    assert_eq!(page["counts"], counts, "{page}");
    let next: Vec<&str> = page["next"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert!(next.contains(&"ask-beta"), "{next:?}");
    assert!(next.contains(&"goal"), "{next:?}");
}

/// Read `config/models.yaml` from a checkout that holds only `models`.
fn models_file(indie: &mut Indie, models: &str) {
    let checkout = indie.home.home.join("models-checkout");
    std::fs::create_dir_all(checkout.join("config")).unwrap();
    std::fs::write(checkout.join("config/models.yaml"), models).unwrap();
    let dir = checkout.to_str().unwrap().to_owned();
    with_env(&mut indie.home, "CAREERBREW_NATIVE_REPO", &dir);
}

/// Hand-write `alias` as the session model and read what a session starts on.
fn session_start(indie: &Indie, settings: &str, alias: &str) -> Value {
    let path = indie.home.data.join("settings.yaml");
    std::fs::write(path, format!("{settings}indie_session_model: {alias}\n")).unwrap();
    indie.plan()["session_start"].clone()
}

#[test]
fn a_blank_none_or_padded_alias_never_names_a_session_model() {
    let mut indie = Indie::new("indie-alias");
    let table = "session_models:\n  null: claude-none-1\n  '  ': claude-blank-1\n  \
                 ' sonnet ': claude-sonnet-5-5\n  opus: claude-opus-5-5\n  7: claude-int-1\n";
    models_file(&mut indie, table);
    let settings = std::fs::read_to_string(indie.home.data.join("settings.yaml")).unwrap();
    for alias in ["null", "''", "'  '", "' opus '", "None", "'7'"] {
        let start = session_start(&indie, &settings, alias);
        assert_eq!(start["model"], "opus", "{alias}: {start}");
        assert_eq!(start["model_id"], "claude-opus-5-5", "{alias}: {start}");
        let warning = start["warning"].as_str().unwrap_or_default();
        assert!(warning.contains("indie_session_model"), "{alias}: {start}");
    }
    let start = session_start(&indie, &settings, "sonnet");
    assert_eq!(start["model_id"], "claude-sonnet-5-5", "{start}");
    assert!(start["warning"].is_null(), "{start}");
}

#[test]
fn a_models_file_with_no_usable_session_model_is_a_clear_error() {
    let mut indie = Indie::new("indie-no-models");
    for models in [
        "session_models: {}\n",
        "session_models:\n  opus: ''\n",
        "session_models:\n  opus: null\n",
        "session_models:\n  opus: '  '\n",
        "session_models:\n- opus\n",
        "session_models: opus\n",
    ] {
        models_file(&mut indie, models);
        let want = "config/models.yaml has no session_models alias 'opus'";
        indie.refused(&["indie", "run", "--json"], want);
    }
}

impl Indie {
    fn bets_file(&self) -> PathBuf {
        self.home.data.join("indie/bets.yaml")
    }

    /// The bets file after `args`, with the file then put back.
    fn after(&self, args: &[&str]) -> String {
        let old = std::fs::read_to_string(self.bets_file()).unwrap();
        self.ok(args);
        let new = std::fs::read_to_string(self.bets_file()).unwrap();
        std::fs::write(self.bets_file(), old).unwrap();
        new
    }

    /// Runs `args` while another writer holds the bets lock and saves
    /// `meanwhile`: the command must wait for that save.
    fn beside(&self, args: &[&str], meanwhile: &str) -> (i32, String) {
        let lock = careerbrew_vault::lock::acquire_parent(&self.bets_file()).unwrap();
        let mut command = Command::new(BIN);
        command.args(args);
        base(&mut command, &self.home);
        command
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = command.spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(3));
        assert!(child.try_wait().unwrap().is_none(), "{args:?} did not wait");
        std::fs::write(self.bets_file(), meanwhile).unwrap();
        drop(lock);
        let done = child.wait_with_output().unwrap();
        let text = String::from_utf8([done.stdout, done.stderr].concat()).unwrap();
        (done.status.code().unwrap(), text)
    }
}

#[test]
fn a_bet_command_saved_meanwhile_still_needs_the_owners_yes() {
    let indie = Indie::new("indie-bet-lock");
    indie.scan();
    let with_command = indie.after(&["indie", "bet", "alpha", "--measure", "echo 1"]);
    let change = ["indie", "bet", "alpha", "--measure", "echo 2"];
    let (code, text) = indie.beside(&change, &with_command);
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("is the owner's call"), "{text}");
    assert_eq!(indie.saved_bet("alpha")["measure"], "echo 1");
}

#[test]
fn a_scan_keeps_a_bet_saved_meanwhile() {
    for (id, args) in [
        ("indie-scan-lock", ["indie", "scan", "--json"]),
        ("indie-run-lock", ["indie", "run", "--json"]),
    ] {
        let indie = Indie::new(id);
        indie.scan();
        let edited = indie.after(&["indie", "bet", "alpha", "--hypothesis", "kept words"]);
        // A new repo makes the scan save the bets.
        indie.repo("delta", &[(NOW, "feat: new")]);
        let (code, text) = indie.beside(&args, &edited);
        assert_eq!(code, 0, "{text}");
        assert_eq!(indie.saved_bet("alpha")["hypothesis"], "kept words");
        assert!(indie.saved_bet("delta")["path"].is_string(), "{text}");
    }
}

#[test]
fn a_decision_keeps_an_edit_saved_while_the_baseline_ran() {
    let indie = Indie::new("indie-decide-lock");
    indie.scan();
    // The command changes the bet while it measures. `pa[y]` does not match
    // the command's own stored text.
    let measure = format!(
        "sh -c \"sed -i.bak 's/people pa[y] for/people stay for/' '{}'; echo 5\"",
        indie.bets_file().display()
    );
    indie.fill("alpha", "product", &measure);
    indie.decide("alpha", "activate");
    assert_eq!(indie.state("alpha"), "active");
    let hypothesis = indie.saved_bet("alpha")["hypothesis"].to_string();
    assert!(hypothesis.contains("people stay for alpha"), "{hypothesis}");
}

#[test]
fn data_edit_keeps_a_bet_saved_meanwhile_and_names_a_changed_command() {
    let mut indie = Indie::new("indie-data-edit");
    indie.scan();
    indie.fill("alpha", "product", FIVE);
    let script = indie.home.home.join("editor.sh");
    let editor = format!("/bin/sh '{}'", script.display());
    with_env(&mut indie.home, "EDITOR", &editor);
    let edit = |text: &str| {
        std::fs::write(&script, text).unwrap();
        terminal_current(&indie.home, &["data", "edit", "indie/bets.yaml"])
    };
    let other = format!(
        "echo '# other' >> '{}'\necho '# mine' >> \"$1\"\n",
        indie.bets_file().display()
    );
    let seen = edit(&other);
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    let want = "bets changed while the editor was open";
    assert!(seen.stdout.contains(want), "{}", seen.stdout);
    let saved = std::fs::read_to_string(indie.bets_file()).unwrap();
    assert!(saved.contains("# other") && !saved.contains("# mine"));
    let seen = edit("sed -i.bak 's/echo 5/echo 6/' \"$1\"\nrm \"$1.bak\"\n");
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    let want = "changed the measure command or a line of bet alpha";
    assert!(seen.stdout.contains(want), "{}", seen.stdout);
    assert_eq!(indie.saved_bet("alpha")["measure"], "echo 6");
    // Words alone change no command: no extra line.
    let seen = edit("echo '# mine' >> \"$1\"\n");
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert!(!seen.stdout.contains("measure command"), "{}", seen.stdout);
}

#[test]
fn a_decision_is_refused_when_the_bet_changes_under_the_baseline() {
    for (id, change, want) in [
        ("indie-decide-gone", None, "no bet alpha"),
        (
            "indie-decide-cleared",
            Some(&["--measure", ""][..]),
            "lacks measure",
        ),
        (
            "indie-decide-replaced",
            Some(&["--measure", "echo 9"][..]),
            "changed while its baseline ran",
        ),
        (
            "indie-decide-direction",
            Some(&["--lower-is-better"][..]),
            "changed while its baseline ran",
        ),
    ] {
        let indie = Indie::new(id);
        indie.scan();
        // The measure command is the other writer: it saves `next`.
        let next = indie.home.home.join("next.yaml");
        let measure = format!(
            "sh -c \"cp '{}' '{}'; echo 5\"",
            next.display(),
            indie.bets_file().display()
        );
        indie.fill("alpha", "product", &measure);
        let saved = match change {
            None => "bets: {}\n".to_owned(),
            Some(edit) => indie.after(&[&["indie", "bet", "alpha"], edit, &["--yes"]].concat()),
        };
        std::fs::write(&next, &saved).unwrap();
        indie.refused(&["indie", "decide", "alpha", "activate", "--yes"], want);
        let left = std::fs::read_to_string(indie.bets_file()).unwrap();
        assert_eq!(left, saved, "{id}");
        assert!(indie.readings("alpha").is_empty(), "{id}");
    }
}
