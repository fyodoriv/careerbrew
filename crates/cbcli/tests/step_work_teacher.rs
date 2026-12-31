//! Native command contract for "work.teacher" (US-3161).
#[path = "common/lesson_home.rs"]
mod lesson_home;
use lesson_home::{assert_no_job_talk, Home, DAY, ON, OWN_DUE, PUBLISHED};
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;

impl Home {
    fn grow(&self) {
        self.write("goals.yaml", "queue:\n- {id: grow, kind: grow, title: Grow, topics: [ai engineering], minutes_per_day: 30, set_at: '2026-10-01T09:00:00+00:00'}\n");
    }

    fn session(&self) -> String {
        self.kept().unwrap()["session"].as_str().unwrap().into()
    }

    fn chat(&self, role: &str, meta: bool) {
        let id = self.session();
        let row = serde_json::json!({"type":role, "sessionId":id, "isMeta":meta,
            "entrypoint":"cli", "origin":{"kind":"human"}, "promptSource":"typed",
            "timestamp":"2026-11-20T10:02:00Z",
            "message":{"role":role,"content":"Answer: Move the value twice. (3 minutes)"}});
        self.write(
            &format!(".claude/projects/example/{id}.jsonl"),
            &format!("{row}\n"),
        );
    }
}

const TEACH: &[&str] = &["work", "teacher"];

#[test]
fn without_a_goal_only_the_setup_command_is_printed() {
    let h = Home::new(ON);
    let text = h.run(DAY, "10:00", TEACH);
    assert_eq!(text.lines().count(), 1);
    assert!(
        text.contains("careerbrew goals set") && text.contains("--kind grow"),
        "{text}"
    );
    assert!(h.kept().is_none());
}

#[test]
fn an_orca_failure_is_one_line_and_work_can_continue() {
    let h = Home::new(ON);
    h.grow();
    let bin = h.0.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    for name in ["orca", "claude"] {
        let tool = bin.join(name);
        fs::write(&tool, "#!/bin/sh\necho synthetic-diagnostic >&2\nexit 2\n").unwrap();
        fs::set_permissions(tool, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let out = h.run(DAY, "10:00", TEACH);
    assert!(
        out.lines()
            .last()
            .unwrap()
            .starts_with("Orca could not open"),
        "{out}"
    );
    assert!(!out.contains("synthetic-diagnostic"));
    let retry = h.run(DAY, "10:01", TEACH);
    assert!(retry.contains("No tab there? Run"), "{retry}");
    assert!(retry.contains(&format!("claude --session-id {}", h.session())));
}

#[test]
fn terminal_handle_alone_opens_one_orca_terminal_per_day_without_business_text() {
    let h = Home::corporate(ON);
    assert!(h.run(DAY, "10:00", TEACH).contains("goals set"));
    h.grow();
    h.mistake("evals", "synthetic-customer");
    h.own_card();
    let bin = h.0.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    for name in ["orca", "claude"] {
        let tool = bin.join(name);
        fs::write(&tool, "#!/bin/sh\necho \"$*\" >> \"$HOME/launches\"\n").unwrap();
        fs::set_permissions(tool, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let first = h.run(DAY, "10:00", TEACH);
    assert!(
        first.contains("15 minutes") && first.contains('?'),
        "{first}"
    );
    assert!(!first.contains("synthetic-customer") && !first.contains("billing"));
    assert_no_job_talk(&Value::String(first));
    let id = h.session();
    let pending = h.run(DAY, "10:00", TEACH);
    assert!(pending.contains("Look for the AI lessons tab"), "{pending}");
    assert!(pending.contains("No tab there? Run"), "{pending}");
    assert!(!pending.contains("No lesson chat was opened"));
    h.run(DAY, "10:00", &["work", "teacher", "--session", &id]);
    assert!(h.run(DAY, "10:01", TEACH).contains("already open"));
    let launches = fs::read_to_string(h.1.join("launches")).unwrap();
    assert_eq!(launches.lines().count(), 1);
    assert!(launches.contains("terminal create") && launches.contains(&id));
    h.run("2026-11-21", "10:00", TEACH);
    assert_ne!(id, h.session());
}

#[test]
fn only_an_answer_in_the_teaching_chat_counts_and_a_miss_returns() {
    let h = Home::corporate(ON);
    h.grow();
    let open = h.run(DAY, "10:00", TEACH);
    assert!(open.contains("claude --session-id"));
    let id = h.session();
    let change = |words| {
        h.run(
            DAY,
            "10:01",
            &["work", "teacher", "--session", &id, "--change", words],
        )
    };
    assert!(change("teach me Rust ownership").contains("Rust ownership"));
    assert!(change("10 minutes").contains("10 minutes"));
    assert!(!change("teach me synthetic-customer interview").contains("synthetic-customer"));
    let grade = || {
        h.run(
            DAY,
            "10:03",
            &["work", "teacher", "--session", &id, "--grade", "not-yet"],
        )
    };
    h.write("teach/steps.jsonl", "");
    let count = || {
        let out = h.run(DAY, "10:04", &["work", "measure", "--json"]);
        serde_json::from_str::<Value>(&out).unwrap()["study_days"].clone()
    };
    assert!(grade().contains("Answer:"));
    for (role, meta) in [("assistant", false), ("user", true)] {
        h.chat(role, meta);
        assert!(grade().contains("Answer:"));
        assert!(fs::read_to_string(h.1.join("teach/steps.jsonl"))
            .unwrap()
            .is_empty());
    }
    assert_eq!(count(), 0);
    h.chat("user", false);
    assert!(grade().contains("not-yet"));
    assert!(grade().contains("done"));
    assert_eq!(count(), 1);
    let log = fs::read_to_string(h.1.join("teach/steps.jsonl")).unwrap();
    let row: Value = serde_json::from_str(&log).unwrap();
    assert_eq!(row["kind"], "lesson");
    assert_eq!(row["seconds"], 180);
    assert_eq!(row["outcome"], "not-yet");
    assert!(!log.contains("Move the value"));
    assert!(h
        .run("2026-11-21", "10:00", TEACH)
        .contains("Rust ownership"));
    assert!(h
        .run(
            "2026-11-21",
            "10:01",
            &["work", "teacher", "--session", &id, "--grade", "confirmed"]
        )
        .contains("today"));
}

#[test]
fn teacher_respects_the_off_switch() {
    let h = Home::new("timezone: UTC\ndaily_lesson: false\n");
    h.grow();
    let off = h.run(DAY, "10:00", TEACH);
    assert!(off.contains("config set daily_lesson true"));
    assert!(!off.to_lowercase().contains("answer"));
    let retry = [
        "work",
        "teacher",
        "--session",
        "expired",
        "--grade",
        "confirmed",
    ];
    assert!(h.run(DAY, "10:01", &retry).contains("daily_lesson"));
    assert!(h.kept().is_none());
}

// The paired nextest times include identical setup and day planning. Only
// the second case runs the extra command that /work calls after the plan.
fn open_lane() -> Home {
    let h = Home::corporate("timezone: UTC\n");
    h.grow();
    let plan = h.run(DAY, "10:00", &["day", "run", "--json"]);
    let plan: Value = serde_json::from_str(&plan).unwrap();
    assert_eq!(plan["growth"]["lane"]["state"], "open");
    assert_eq!(plan["growth"]["lane"]["start"], "careerbrew work teacher");
    h
}

#[test]
fn work_start_before_teacher_points_to_the_daily_chat() {
    let h = open_lane();
    assert!(h.kept().is_none());
}

#[test]
fn work_start_with_a_goal_needs_no_reminder_setting() {
    let h = open_lane();
    let out = h.run(DAY, "10:00", TEACH);
    assert!(out.contains("claude --session-id"), "{out}");
}

#[test]
fn printing_a_command_does_not_mean_the_chat_started() {
    let h = Home::new(ON);
    h.grow();
    h.run(DAY, "10:00", TEACH);
    let retry = h.run(DAY, "10:01", TEACH);
    assert!(retry.contains("No tab there? Run"), "{retry}");
    assert!(retry.contains(&format!("claude --session-id {}", h.session())));
}

#[test]
fn only_typed_or_queued_human_turns_count() {
    let h = Home::new(ON);
    h.grow();
    h.run(DAY, "10:00", TEACH);
    let id = h.session();
    let grade = ["work", "teacher", "--session", &id, "--grade", "confirmed"];
    h.write("teach/steps.jsonl", "");
    h.chat("user", false);
    let file = format!(".claude/projects/example/{id}.jsonl");
    let typed: Value = serde_json::from_str(&fs::read_to_string(h.1.join(&file)).unwrap()).unwrap();
    for patch in [
        serde_json::json!({"entrypoint":"sdk-cli","promptSource":"sdk"}),
        serde_json::json!({"entrypoint":"sdk-cli"}),
        serde_json::json!({"promptSource":"sdk"}),
        serde_json::json!({"origin":null,"promptSource":null}),
        serde_json::json!({"origin":{"kind":"agent"}}),
        serde_json::json!({"toolUseResult":{"result":"synthetic"}}),
    ] {
        let mut row = typed.clone();
        row.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        h.write(&file, &row.to_string());
        let out = h.run(DAY, "10:03", &grade);
        assert!(
            out.contains("Answer:") && out.contains("terminal"),
            "{patch}: {out}"
        );
        assert_ne!(h.kept().unwrap()["done"], true);
        assert_eq!(
            fs::read_to_string(h.1.join("teach/steps.jsonl")).unwrap(),
            ""
        );
    }
    let mut queued = typed;
    queued["promptSource"] = "queued".into();
    let mut follow_up = queued.clone();
    follow_up["message"]["content"] = "ok".into();
    h.write(&file, &format!("broken\n{queued}\ninvalid\n{follow_up}\n"));
    assert!(h.run(DAY, "10:03", &grade).contains("confirmed"));
}

#[test]
fn grading_survives_a_new_leading_goal_or_a_spent_budget() {
    for spent in [true, false] {
        let h = Home::new(ON);
        h.grow();
        h.run(DAY, "10:00", TEACH);
        h.chat("user", false);
        if spent {
            h.write(
                "teach/steps.jsonl",
                "{\"at\":\"2026-11-20T10:01:00Z\",\"seconds\":1800,\"outcome\":\"confirmed\"}\n",
            );
        } else {
            let goals = fs::read_to_string(h.1.join("goals.yaml")).unwrap();
            h.write("goals.yaml", &format!("{goals}- {{id: study, kind: learn, title: Study, date: '2026-11-21', topics: [], minutes_per_day: 10}}\n"));
            assert!(h.run(DAY, "10:03", TEACH).contains("No AI lesson"));
        }
        let out = h.run(
            DAY,
            "10:04",
            &[
                "work",
                "teacher",
                "--session",
                &h.session(),
                "--grade",
                "confirmed",
            ],
        );
        assert!(out.contains("confirmed"), "{out}");
        let rows = fs::read_to_string(h.1.join("teach/steps.jsonl")).unwrap();
        let last: Value = serde_json::from_str(rows.lines().next_back().unwrap()).unwrap();
        assert_eq!(last["daily_session"], h.session());
    }
}

#[test]
fn yesterday_is_not_silently_credited_to_today() {
    let h = Home::new(ON);
    h.grow();
    h.run(DAY, "10:00", TEACH);
    h.chat("user", false);
    let out = h.run(
        "2026-11-21",
        "00:01",
        &[
            "work",
            "teacher",
            "--session",
            &h.session(),
            "--grade",
            "confirmed",
        ],
    );
    assert!(out.contains("not saved"), "{out}");
    assert_eq!(h.kept().unwrap()["date"], DAY);
}

#[test]
fn sentence_with_an_apostrophe_reaches_the_teacher_as_data() {
    use std::io::Write;
    use std::process::Stdio;
    let h = Home::corporate(ON);
    h.grow();
    let out = h.run(DAY, "10:00", TEACH);
    assert!(out.contains("--change -") && out.contains("standard input"));
    assert!(out.contains("Teach new topics first"));
    let mut child = h
        .command(
            DAY,
            "10:01",
            &[
                "work",
                "teacher",
                "--session",
                &h.session(),
                "--change",
                "-",
            ],
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"Teach me Rust's ownership\n")
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(String::from_utf8(result.stdout)
        .unwrap()
        .contains("Rust ownership"));
}

#[test]
fn damaged_lesson_log_names_only_the_bad_file() {
    let h = Home::new(ON);
    h.grow();
    h.write("teach/steps.jsonl", "broken-synthetic-row\n");
    let out = h.output(DAY, "10:00", TEACH);
    assert!(!out.status.success());
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "Check teach/steps.jsonl and retry work teacher.\n"
    );
    assert!(out.stdout.is_empty());
}

#[test]
fn damaged_personal_deck_points_to_the_decks_folder() {
    let h = Home::new(ON);
    h.grow();
    h.write("tutor/decks/mine.yaml", "cards: [synthetic-marker");
    let out = h.output(DAY, "10:00", TEACH);
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(
        !out.status.success() && error.contains("tutor/decks"),
        "{error}"
    );
    assert!(!error.contains("synthetic-marker"));
}

#[test]
fn damaged_machine_settings_name_the_file_without_its_contents() {
    let h = Home::new(ON);
    h.grow();
    h.write("machine.yaml", "role: [synthetic-marker");
    let out = h.output(DAY, "10:00", TEACH);
    assert!(!out.status.success());
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(error.contains("machine.yaml"), "{error}");
    assert_eq!(error.lines().count(), 1);
    assert!(!error.contains("synthetic-marker"));
    assert!(out.stdout.is_empty());
    assert!(h.kept().is_none());
}

#[test]
fn teacher_errors_name_the_record_and_exit_unsuccessfully() {
    let h = Home::new(ON);
    h.grow();
    let fails = |args: &[&str], file: &str| {
        let out = h.output(DAY, "10:03", args);
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(!out.status.success() && error.contains(file), "{error}");
        assert_eq!(error.lines().count(), 1);
    };
    h.run(DAY, "10:00", TEACH);
    h.write(".claude/projects", "synthetic");
    fails(
        &[
            "work",
            "teacher",
            "--session",
            &h.session(),
            "--grade",
            "confirmed",
        ],
        "projects",
    );
    h.write("teach/daily.json", "broken");
    fails(TEACH, "teach/daily.json");
    let bad = h.output(DAY, "10:03", &["work", "teacher", "--grade", "yes"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8(bad.stderr)
        .unwrap()
        .contains("confirmed, not-yet"));
}

#[test]
fn work_chat_keeps_the_question_when_only_the_reference_has_job_words() {
    let h = Home::corporate(ON);
    h.grow();
    // Meet the public deck's section and word count checks without reading a real deck.
    let explanation = careerbrew_tutor::public::SECTIONS
        .iter()
        .map(|heading| {
            format!(
                "{heading}\n{}",
                "Display each piece as it arrives. ".repeat(5)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let question = "How can a client display a stream incrementally?";
    let card = serde_json::json!({
        "id": PUBLISHED, "question": question, "topic": "ai engineering",
        "answer": "Explain streaming to the recruiter during a job interview.",
        "tags": ["ai-python"], "explanation": explanation
    });
    h.write(
        "synthetic-public/cards.yaml",
        &serde_json::json!({"cards": [card]}).to_string(),
    );
    h.write(
        "tutor/card-state.json",
        &OWN_DUE.replace("own-1", PUBLISHED),
    );
    let ask = |args: &[&str]| {
        let out = h
            .command(DAY, "10:00", args)
            .env("CAREERBREW_PUBLIC_CARDS", h.1.join("synthetic-public"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains(question), "{text}");
        assert!(!text.contains("Reference for the check"), "{text}");
        assert_no_job_talk(&Value::String(text));
    };
    ask(TEACH);
    ask(&["work", "teacher", "--session", &h.session()]);
}

#[test]
fn a_daily_card_uses_the_existing_schedule_and_lesson_log() {
    let h = Home::corporate(ON);
    h.grow();
    h.write(
        "tutor/card-state.json",
        &OWN_DUE.replace("own-1", PUBLISHED),
    );
    let out = h.run(DAY, "10:00", TEACH);
    assert!(out.contains("Review ("), "{out}");
    assert!(!out.contains("Read the pieces"));
    assert!(out.contains("Ask the card first"), "{out}");
    let chat = h.run(
        DAY,
        "10:01",
        &["work", "teacher", "--session", &h.session()],
    );
    assert!(chat.contains("for the check after the answer"), "{chat}");
    assert!(chat.contains("Read the pieces as they arrive"), "{chat}");
    h.chat("user", false);
    let result = h.run(
        DAY,
        "10:03",
        &[
            "work",
            "teacher",
            "--session",
            &h.session(),
            "--grade",
            "confirmed",
        ],
    );
    assert!(result.contains("confirmed"), "{result}");
    for (file, key, expected) in [
        ("tutor/card-reviews.jsonl", "rating", "good"),
        ("teach/steps.jsonl", "outcome", "confirmed"),
    ] {
        let text = fs::read_to_string(h.1.join(file)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap()[key], expected);
    }
}

#[test]
fn work_instructions_fit_the_reading_budget() {
    for text in [
        include_str!("../../../commands/work.md"),
        include_str!("../../../docs/agent-hosts.md"),
    ] {
        assert!(text.len() <= 7_000, "{} bytes", text.len());
    }
}

#[test]
fn one_sentence_changes_the_next_question_or_asks_for_clarification() {
    let h = Home::corporate(ON);
    h.grow();
    h.run(DAY, "10:00", TEACH);
    let id = h.session();
    let change = |sentence| {
        h.run(
            DAY,
            "10:01",
            &["work", "teacher", "--session", &id, "--change", sentence],
        )
    };
    assert!(change("Can we study SQL indexes?").contains("SQL indexes"));
    assert!(change("I have 8 minutes.").contains("8 minutes"));
    let before = h.kept();
    let reply = change("Make it different");
    assert_eq!(reply.matches('?').count(), 1);
    assert_eq!(before, h.kept());
    let next = h.run(DAY, "10:02", &["work", "teacher", "--session", &id]);
    assert!(next.contains("SQL indexes") && next.contains("8 minutes"));
}

#[test]
fn owner_grades_share_the_day_and_repeat_scores_use_later_dates() {
    let h = Home::new(ON);
    h.grow();
    let measure = || {
        let out = h.run(DAY, "10:05", &["work", "measure", "--step", "3", "--json"]);
        serde_json::from_str::<Value>(&out).unwrap()
    };
    let empty = measure();
    for key in ["days", "study_days", "repeat_right_percent"] {
        assert_eq!(empty[key], "no data");
        assert!(empty[format!("{key}_reason")]
            .as_str()
            .is_some_and(|s| !s.is_empty()));
    }
    h.write(
        "work/measure/merges.json",
        r#"[{"step":3,"day":"2026-11-17","inside":true,"commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","merged_at":1794916800}]"#,
    );
    for date in ["2026-11-19", DAY, DAY] {
        h.run(
            date,
            "08:00",
            &["work", "measure", "--record-start", "opened"],
        );
    }
    terminal_grade(&h, "2026-11-19", false);
    terminal_grade(&h, DAY, false);
    assert!(h.run(DAY, "10:03", TEACH).contains("done for today"));
    let drills = measure();
    assert_eq!(drills["study_days"], 2);
    assert_eq!(drills["repeat_right_percent"], 100.0);
    assert!(!h.1.join("teach/steps.jsonl").exists());
    h.write("teach/steps.jsonl",concat!(
        "{\"at\":\"2026-11-19T10:00:00Z\",\"kind\":\"lesson\",\"ref\":\"evals\",\"outcome\":\"not-yet\"}\n",
        "{\"at\":\"2026-11-20T10:00:00Z\",\"kind\":\"lesson\",\"ref\":\"evals\",\"outcome\":\"not-yet\"}\n"));
    let report = measure();
    assert_eq!(report["days"], 2);
    assert_eq!(report["study_days"], 2);
    assert_eq!(report["repeat_right_percent"], 50.0);
    h.write("tutor/attempts.jsonl", "{broken\n");
    let partial = measure();
    assert_eq!(partial["study_days"], 2);
    assert_eq!(partial["repeat_answers"], "no data");
    assert_eq!(
        partial["study_days_reason"],
        "could not read drill attempts"
    );
    assert_eq!(partial["repeat_right_percent"], 0.0);
    h.write("work/measure/starts.jsonl", "{broken\n");
    let unreadable = measure();
    assert_eq!(unreadable["days"], "no data");
    assert_eq!(unreadable["repeat_right_percent"], "no data");
    assert_eq!(
        unreadable["study_days_reason"],
        "could not read work starts"
    );
    fs::remove_file(h.1.join("teach/steps.jsonl")).unwrap();
    h.write("work/measure/starts.jsonl", "");
    let broken = measure();
    for key in ["study_days", "repeat_right_percent"] {
        assert_eq!(broken[key], "no data");
        assert_eq!(
            broken[format!("{key}_reason")],
            "could not read drill attempts"
        );
    }
}

#[test]
fn automated_drills_do_not_complete_a_lesson() {
    let h = Home::new(ON);
    h.grow();
    h.write(
        "work/measure/merges.json",
        r#"[{"step":3,"day":"2026-11-17","inside":true,"commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","merged_at":1794916800}]"#,
    );
    h.run(DAY, "09:00", DRILL);
    let attempts = h.1.join("tutor/attempts.jsonl");
    let old = fs::read_to_string(&attempts).unwrap();
    let row: Value = serde_json::from_str(&old).unwrap();
    assert_eq!(row["graded_by"], "self");
    assert!(row.get("owner_grade").is_none());
    terminal_grade(&h, DAY, true);
    let out = h.run(DAY, "10:03", &["work", "measure", "--step", "3", "--json"]);
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap()["study_days"],
        0
    );
    assert!(h.run(DAY, "10:00", TEACH).contains("claude --session-id"));
}

const DRILL: &[&str] = &["drill", "answer", "ai-debug-rag-1", "--seconds", "300"];

// Give the real command a terminal even in headless CI.
fn terminal_grade(h: &Home, day: &str, agent: bool) {
    let base = h.command(day, "10:01", DRILL);
    let mut cmd = std::process::Command::new("script");
    cmd.env_clear()
        .envs(base.get_envs().filter_map(|(k, v)| Some((k, v?))))
        .current_dir(base.get_current_dir().unwrap())
        .env("PROGRAM", base.get_program());
    if agent {
        cmd.env("CLAUDECODE", "1");
    }
    let command = r#""$PROGRAM" drill answer ai-debug-rag-1 --seconds 300 --met scope,scoring,data,flow,numbers,failure"#;
    let out = with_terminal(cmd, command);
    assert!(out.status.success(), "{out:?}");
}

fn with_terminal(mut cmd: std::process::Command, command: &str) -> std::process::Output {
    if cfg!(target_os = "macos") {
        cmd.args(["-q", "/dev/null", "sh", "-c", command]);
    } else {
        cmd.args(["-qec", command, "/dev/null"]);
    }
    cmd.output().unwrap()
}

#[test]
fn terminal_fixture_supplies_a_tty_and_preserves_exit_status() {
    let out = with_terminal(std::process::Command::new("script"), "test -t 0 && exit 17");
    assert_eq!(out.status.code(), Some(17), "{out:?}");
}

#[test]
fn drill_credit_never_discards_an_open_chat() {
    let h = Home::new(ON);
    h.grow();
    h.run(DAY, "10:00", TEACH);
    let id = h.session();
    terminal_grade(&h, DAY, false);
    let request = h.run(
        DAY,
        "10:01",
        &[
            "work",
            "teacher",
            "--session",
            &id,
            "--change",
            "Can we study SQL indexes?",
        ],
    );
    assert!(request.contains("SQL indexes"), "{request}");
    h.chat("user", false);
    let result = h.run(
        DAY,
        "10:03",
        &["work", "teacher", "--session", &id, "--grade", "confirmed"],
    );
    assert!(result.contains("confirmed"), "{result}");
    assert!(fs::read_to_string(h.1.join("teach/steps.jsonl"))
        .unwrap()
        .contains("confirmed"));
}

fn checkout(h: &Home, name: &str, date: &str, message: &str) -> std::path::PathBuf {
    let repo = h.0.path().join(name);
    fs::create_dir_all(&repo).unwrap();
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for folder in ["knowledge", "config"] {
        std::os::unix::fs::symlink(source.join(folder), repo.join(folder)).unwrap();
    }
    if date.is_empty() {
        return repo;
    }
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&repo)
            .args(args)
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .env("GIT_AUTHOR_DATE", format!("{date}T09:00:00Z"))
            .env("GIT_COMMITTER_DATE", format!("{date}T09:00:00Z"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    git(&["init", "-q"]);
    git(&[
        "remote",
        "add",
        "origin",
        &format!("https://github.com/example/{name}.git"),
    ]);
    git(&["commit", "--allow-empty", "-qm", message]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    repo
}

#[test]
fn first_start_uses_only_recent_public_ai_changes() {
    for (date, title, eligible) in [
        (
            "2026-11-19",
            "Test prompt injection with synthetic-canary",
            true,
        ),
        ("2026-11-12", "Test prompt injection", false),
        ("2026-11-19", "Fix the shell prompt colors", false),
        (
            "2026-11-19",
            "Fix type inference in the config parser",
            false,
        ),
        ("2026-11-19", "Fix system prompt", true),
        ("2026-11-19", "Improve model inference", true),
        ("", "No checkout", false),
    ] {
        let h = Home::new(ON);
        h.grow();
        let repo = checkout(&h, "careerbrew", date, title);
        let run = |day| {
            let out = h
                .command(day, "10:00", TEACH)
                .env("CAREERBREW_NATIVE_REPO", &repo)
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        let open = run(DAY);
        assert!(
            open.contains(if eligible {
                "(5 minutes)"
            } else {
                "(15 minutes)"
            }),
            "{title}: {open}"
        );
        assert!(!open.contains("synthetic-canary"));
        assert!(!h.kept().unwrap().to_string().contains("synthetic-canary"));
        if eligible {
            let question = h.run(
                DAY,
                "10:01",
                &["work", "teacher", "--session", &h.session()],
            );
            assert_eq!(question.matches('?').count(), 1, "{question}");
            assert!(run(DAY).contains("already open"));
            assert!(run("2026-11-21").contains("(15 minutes)"));
        }
    }
}

#[test]
fn work_machine_never_looks_up_changes() {
    for work in [true, false] {
        let h = if work {
            Home::corporate(ON)
        } else {
            Home::new(ON)
        };
        h.grow();
        let repo = checkout(&h, "careerbrew", DAY, "Adjust spacing");
        let other = checkout(&h, "agentbrew", DAY, "Fix prompt template");
        let tool = h.0.path().join("bin/git");
        fs::create_dir_all(tool.parent().unwrap()).unwrap();
        // The card reader can also run Git to recover old card links.
        fs::write(
            &tool,
            r#"#!/bin/sh
for arg in "$@"; do
    case "$arg" in
        remote.origin.url) touch "$HOME/origin-called" ;;
        refs/remotes/origin/main) touch "$HOME/history-called" ;;
    esac
done
exec /usr/bin/git "$@"
"#,
        )
        .unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        let out = h
            .command(DAY, "10:00", TEACH)
            .env("CAREERBREW_NATIVE_REPO", repo)
            .env("CAREERBREW_AGENTBREW_CHECKOUT", other)
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        for marker in ["origin-called", "history-called"] {
            assert_eq!(h.1.join(marker).exists(), !work, "{marker}: {text}");
        }
        assert!(
            text.contains(if work { "(15 minutes)" } else { "(5 minutes)" }),
            "{text}"
        );
    }
}

#[test]
fn indie_root_must_hold_a_matching_origin() {
    for same_owner in [false, true] {
        let h = Home::new(ON);
        h.grow();
        h.write(
            "settings.yaml",
            &format!("{ON}indie_roots: {}\n", h.0.path().display()),
        );
        let repo = checkout(&h, "careerbrew", DAY, "Adjust spacing");
        let other = checkout(&h, "agentbrew", DAY, "Improve model inference");
        if !same_owner {
            assert!(std::process::Command::new("git")
                .current_dir(other)
                .args([
                    "remote",
                    "set-url",
                    "origin",
                    "https://github.com/other/agentbrew.git"
                ])
                .status()
                .unwrap()
                .success());
        }
        let out = h
            .command(DAY, "10:00", TEACH)
            .env("CAREERBREW_NATIVE_REPO", repo)
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(
            text.contains(if same_owner {
                "(5 minutes)"
            } else {
                "(15 minutes)"
            }),
            "{text}"
        );
    }
}

#[test]
fn a_partial_study_window_never_freezes_a_false_zero() {
    let day = "2026-12-10";
    for broken in [
        "{bad\n",
        "{\"kind\":\"lesson\",\"outcome\":\"confirmed\",\"at\":\"bad\"}\n",
    ] {
        for credited in [false, true] {
            let h = Home::new(ON);
            h.grow();
            h.write(
                "work/measure/merges.json",
                r#"[{"step":3,"day":"2026-12-01","inside":true,"commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","merged_at":1796126400}]"#,
            );
            h.write("teach/steps.jsonl", broken);
            h.run(
                day,
                "08:00",
                &["work", "measure", "--record-start", "opened"],
            );
            terminal_grade(&h, day, !credited);
            let report = || {
                serde_json::from_str::<Value>(&h.run(
                    day,
                    "10:03",
                    &["work", "measure", "--step", "3", "--json"],
                ))
                .unwrap()
            };
            let current = report();
            let expected = if credited {
                serde_json::json!(1)
            } else {
                serde_json::json!("no data")
            };
            assert_eq!(current["study_days"], expected);
            let reason = &current["study_days_reason"];
            assert!(
                reason.as_str().is_some_and(|r| r.contains("read")),
                "{current}"
            );
            let source = tempfile::tempdir().unwrap();
            fs::write(source.path().join("delivered-changes.json"), "{").unwrap();
            let save = || {
                serde_json::from_str::<Value>(&h.run(
                    day,
                    "10:05",
                    &[
                        "work",
                        "measure",
                        "--save-baseline",
                        source.path().to_str().unwrap(),
                        "--json",
                    ],
                ))
                .unwrap()
            };
            let saved = save();
            assert_eq!(saved["baseline"]["metrics"]["study_days"], expected);
            assert_eq!(&saved["study_days_reason"], reason);
            assert_eq!(&report()["baseline"]["study_days_reason"], reason);

            h.write(
                "teach/steps.jsonl",
                r#"{"kind":"lesson","outcome":"confirmed","at":"2026-12-09T12:00:00Z"}"#,
            );
            let repaired = save();
            let count = 1 + u64::from(credited);
            assert_eq!(repaired["baseline"]["metrics"]["study_days"], count);
            assert!(repaired.get("study_days_reason").is_none());
            let current = report();
            assert_eq!(current["baseline"]["metrics"]["study_days"], count);
            assert!(current["baseline"].get("study_days_reason").is_none());
        }
    }
}
