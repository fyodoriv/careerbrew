//! #279: one short lesson for each local day, off until `daily_lesson` is true.
//! Synthetic data only.

mod port_home;
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const DAY: &str = "2026-11-20";
const ON: &str = "timezone: UTC\ncards_new_per_day: 0\ndaily_lesson: true\n";
/// A card of the owner's own deck, due before `DAY` at 10:00.
const OWN_DECK: &str = "cards:\n- {id: own-1, question: 'Where does the billing service keep its synthetic retry limit?', answer: Synthetic, tags: [ai-python]}\n";
const OWN_DUE: &str = r#"{"own-1":{"card_id":1,"state":2,"step":null,"stability":3.5,"difficulty":5.0,"due":"2026-11-20T09:00:00+00:00","last_review":"2026-11-19T09:00:00+00:00"}}"#;
/// A card of `knowledge/cards` with the `ai-python` tag.
const PUBLISHED: &str = "kb-8e311336a457";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

struct Home(tempfile::TempDir, PathBuf);

impl Home {
    fn new(settings: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("data");
        fs::create_dir_all(&root).unwrap();
        let home = Self(dir, root);
        home.write(".plaintext", "");
        home.write("settings.yaml", settings);
        home
    }

    fn corporate(settings: &str) -> Self {
        let home = Self::new(settings);
        home.write("machine.yaml", "role: corporate\n");
        home
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.1.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn own_card(&self) {
        self.own_deck("mine");
    }

    /// The same due private card, in a deck with any name.
    fn own_deck(&self, deck: &str) {
        self.write(&format!("tutor/decks/{deck}.yaml"), OWN_DECK);
        self.write("tutor/card-state.json", OWN_DUE);
    }

    fn mistake(&self, pattern: &str, kind: &str) {
        let row = serde_json::json!({
            "at": format!("{DAY}T08:00:00+00:00"), "source": "drill", "pattern": pattern,
            "kind": kind, "detail": "Synthetic", "tip": "Synthetic", "repeat": false,
        });
        let path = self.1.join("tutor/mistakes.jsonl");
        let old = fs::read_to_string(&path).unwrap_or_default();
        self.write("tutor/mistakes.jsonl", &format!("{old}{row}\n"));
    }

    /// A fake notifier that keeps each call, one line each.
    fn notifier(&self) -> PathBuf {
        let bin = self.0.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        let notes = self.0.path().join("notes");
        let tool = bin.join("terminal-notifier");
        let script = format!("#!/bin/sh\necho \"$*\" >> '{}'\n", notes.display());
        fs::write(&tool, script).unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        notes
    }

    fn run(&self, day: &str, time: &str, args: &[&str]) -> String {
        let out = self.output(day, time, args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn output(&self, day: &str, time: &str, args: &[&str]) -> std::process::Output {
        self.command(day, time, args).output().unwrap()
    }

    fn command(&self, day: &str, time: &str, args: &[&str]) -> Command {
        let path = format!("{}:/usr/bin:/bin", self.0.path().join("bin").display());
        let mut cmd = Command::new(BIN);
        cmd.env_clear();
        if self.0.path().join("bin/orca").exists() {
            cmd.env("ORCA_TERMINAL_HANDLE", "synthetic");
        }
        cmd.args(args)
            .current_dir(repo())
            .env("PATH", path)
            .env("HOME", &self.1)
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&self.1),
            )
            .env("CAREERBREW_KEY_FILE", self.0.path().join("key/backup.key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent")
            .env("CAREERBREW_NOW", format!("{day}T{time}:00+00:00"))
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "UTC");
        cmd
    }

    fn lesson(&self, day: &str) -> Value {
        let out = self.run(day, "10:00", &["teach", "next", "--daily", "--json"]);
        serde_json::from_str(&out).unwrap()
    }

    fn kept(&self) -> Option<Value> {
        let text = fs::read_to_string(self.1.join("teach/daily.json")).ok()?;
        Some(serde_json::from_str(&text).unwrap())
    }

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

// Native only: "work.teacher" (#3161).
const TEACH: &[&str] = &["work", "teacher"];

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

fn assert_no_job_talk(lesson: &Value) {
    let text = lesson.to_string().to_lowercase();
    for word in [
        "interview",
        "recruiter",
        "job search",
        "job hunt",
        "sample co",
    ] {
        assert!(!text.contains(word), "{word}: {lesson}");
    }
}

// Intentional difference from Python (#3273): Today distinguishes a failed read from off.
#[test]
fn today_handles_work_lessons_and_failed_reads() {
    // The web front sets process environment variables. Keep its cases serial.
    today_on_a_work_machine();
    for enabled in [true, false] {
        let settings = if enabled { ON } else { "timezone: UTC\n" };
        let home = port_home::Home::new(&[
            ("settings.yaml", settings),
            ("teach/daily.json", "synthetic invalid lesson"),
        ]);
        let (status, today) = home.get("2026-11-20T10:00:00+00:00", "/api/today").unwrap();
        assert_eq!(status, 200);
        assert!(today.get("plan").is_some());
        assert!(today.get("lesson").is_none());
        assert_eq!(today.get("lesson_error").is_some(), enabled);
        assert!(!today.to_string().contains("synthetic invalid lesson"));
    }
}

// Intentional difference from Python (#3346): follow the displayed command
// instead of sending a corporate reader to the personal-only Practice view.
fn today_on_a_work_machine() {
    let now = "2026-11-20T10:00:00+00:00";
    let home = port_home::Home::new(&[
        ("settings.yaml", ON),
        ("machine.yaml", "role: corporate\n"),
        (
            "tutor/card-state.json",
            &OWN_DUE.replace("own-1", PUBLISHED),
        ),
    ]);
    let (status, today) = home.get(now, "/api/today").unwrap();
    assert_eq!(status, 200);
    assert!(today.get("lesson").is_none(), "would render #/practice");
    let shown = today["next"]["plain"].as_str().unwrap();
    assert!(shown.contains("This card is due for review."), "{shown}");
    let (_, command) = shown.rsplit_once("Run careerbrew ").unwrap();
    assert_eq!(command, "teach next --daily");
    let args = command.split_whitespace().collect::<Vec<_>>();
    let output = home.ok(now, &args);
    let title = output
        .lines()
        .next()
        .unwrap()
        .strip_prefix("lesson: ")
        .unwrap();
    assert!(shown.contains(title), "{shown}");
    assert_eq!(
        home.json(now, &["teach", "next", "--daily", "--json"])["ref"],
        PUBLISHED
    );
}

#[test]
fn it_is_off_by_default() {
    let home = Home::new("timezone: UTC\nnotify_events: true\n");
    home.own_card();
    assert_eq!(home.lesson(DAY), Value::Null);
    let text = home.run(DAY, "10:00", &["teach", "next", "--daily"]);
    assert!(
        text.contains("careerbrew config set daily_lesson true"),
        "{text}"
    );
    assert_eq!(home.kept(), None);
    let listed = home.run(DAY, "10:00", &["config", "show"]);
    assert!(!listed.contains("daily_lesson "), "{listed}");
}

#[test]
fn config_set_turns_it_on() {
    let home = Home::new("timezone: UTC\ncards_new_per_day: 0\n");
    home.own_card();
    home.run(DAY, "10:00", &["config", "set", "daily_lesson", "true"]);
    let text = home.run(DAY, "10:00", &["teach", "next", "--daily"]);
    assert!(text.starts_with("lesson: "), "{text}");
    let listed = home.run(DAY, "10:00", &["config", "show"]);
    assert!(listed.contains("daily_lesson "), "{listed}");
}

#[test]
fn each_local_day_has_one_lesson_and_missed_days_do_not_pile_up() {
    for home in [Home::new(ON), Home::corporate(ON)] {
        home.mistake("calling a model", "off-by-one");
        let first = home.lesson(DAY);
        assert_eq!(first["kind"], "mistake", "{first}");
        assert_eq!(first["date"], DAY, "{first}");
        home.mistake("search and retrieval", "wrong-answer");
        assert_eq!(home.lesson(DAY), first, "the day keeps its first pick");
        let next = home.lesson("2026-11-21");
        assert_eq!(next["date"], "2026-11-21", "{next}");
        // A month without the app leaves one lesson, the one of today.
        let later = home.lesson("2026-12-21");
        assert_eq!(later["date"], "2026-12-21", "{later}");
        assert_ne!(later["kind"], "mistake", "old mistakes drop out: {later}");
        assert_eq!(home.kept(), Some(later));
    }
}

#[test]
fn two_days_in_a_row_do_not_repeat_one_topic() {
    let home = Home::new(ON);
    home.mistake("calling a model", "off-by-one");
    let first = home.lesson(DAY);
    let next = home.lesson("2026-11-21");
    assert!(first.is_object() && next.is_object(), "{first} {next}");
    assert_ne!(first["ref"], next["ref"], "{first} {next}");
}

#[test]
fn a_work_machine_takes_no_job_search_mistake() {
    let personal = Home::new(ON);
    let work = Home::corporate(ON);
    for home in [&personal, &work] {
        home.mistake("two pointers", "off-by-one");
    }
    assert_eq!(personal.lesson(DAY)["ref"], "two pointers/off-by-one");
    let got = work.lesson(DAY);
    assert_ne!(got["kind"], "mistake", "not a general topic: {got}");
    assert_no_job_talk(&got);
    let worded = Home::corporate(ON);
    worded.mistake("calling a model", "interview-nerves");
    assert_no_job_talk(&worded.lesson(DAY));
}

#[test]
fn a_work_machine_takes_no_private_card_of_any_deck() {
    // A deck may have any name, also the one that marks published cards.
    for deck in ["mine", "notion", "team-notes", "public"] {
        let personal = Home::new(ON);
        let work = Home::corporate(ON);
        for home in [&personal, &work] {
            home.own_deck(deck);
        }
        let got = personal.lesson(DAY);
        assert_eq!(got["ref"], "own-1", "{deck}: {got}");
        let got = work.lesson(DAY);
        assert_ne!(got["ref"], "own-1", "{deck}: {got}");
        assert_no_job_talk(&got);
    }
}

#[test]
fn a_work_machine_still_reviews_a_published_card() {
    let home = Home::corporate(ON);
    home.write(
        "tutor/card-state.json",
        &OWN_DUE.replace("own-1", PUBLISHED),
    );
    let got = home.lesson(DAY);
    assert_eq!(got["ref"], PUBLISHED, "{got}");
    assert_eq!(got["kind"], "card", "{got}");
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
fn a_work_machine_takes_no_job_hunt_goal() {
    for kind in ["interview", "job-search"] {
        let home = Home::corporate("timezone: UTC\ndaily_lesson: true\n");
        home.write(
            "goals.yaml",
            &format!("queue:\n- {{id: g, kind: {kind}, title: Interview loop at Sample Co, minutes_per_day: 90}}\n"),
        );
        for day in [DAY, "2026-11-21", "2026-11-22"] {
            let got = home.lesson(day);
            assert!(got.is_object(), "general topics stay: {got}");
            assert_no_job_talk(&got);
        }
    }
}

fn reminder_home(events: bool, quiet: &str) -> (Home, PathBuf) {
    let home = Home::new(&format!(
        "{ON}notify_events: {events}\nnotify_backend: terminal-notifier\nnotify_quiet_hours: {quiet}\n"
    ));
    home.own_card();
    // A new home's watcher is off, and an off watcher runs no turn.
    home.write("day/watch.json", "{\"state\": \"on\"}");
    let notes = home.notifier();
    (home, notes)
}

/// One turn of the watcher's own loop: the only scheduler.
fn turn(home: &Home, time: &str) {
    home.run(DAY, time, &["__day-watch", "--interval=1", "--turns=1"]);
}

fn reminders(notes: &Path) -> usize {
    fs::read_to_string(notes)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains("Today's lesson"))
        .count()
}

#[test]
fn the_watcher_reminds_once_a_day() {
    let (home, notes) = reminder_home(true, "none");
    turn(&home, "10:00");
    turn(&home, "10:05");
    assert_eq!(reminders(&notes), 1);
}

#[test]
fn the_reminder_waits_for_the_end_of_quiet_hours() {
    let (home, notes) = reminder_home(true, "19:00-09:00");
    turn(&home, "08:00");
    assert_eq!(reminders(&notes), 0);
    turn(&home, "09:30");
    assert_eq!(reminders(&notes), 1);
}

#[test]
fn no_reminder_while_notifications_are_off() {
    let (home, notes) = reminder_home(false, "none");
    turn(&home, "10:00");
    assert_eq!(reminders(&notes), 0);
}
