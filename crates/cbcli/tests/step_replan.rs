//! Plugin changes and the full promotion replan of `changes`. Python's
//! answers are recorded, so these cases outlive the Python code.
mod common;
#[path = "common/model.rs"]
mod model;
#[path = "common/oracle.rs"]
mod oracle;
use common::{
    assert_refused_unwritten, assert_stopped_unwritten, observe, observe_current, restore, strict,
    with_env, Home, Setup, Side,
};
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-11-20T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const BASELINE: &[&[&str]] = &[&["changes"]];
const ACME_ADD: &[&str] = &["plugin", "add", "tests/fixtures/plugin-acme"];
const TEAMS: &str = "synth:\n  ladder: acme-eng\n  target_level: e5\n";
const LADDER: (&str, &str) = (
    "ladders/synthetic.yaml",
    "id: synthetic-ladder\nname: Synthetic ladder é\nlevels: [one, two]\ncompetencies:\n  - id: craft\n    name: Craft ✓\n    weight: 0.5\n    signals: {tags: [quality], keywords: [widget*]}\n    expect: {one: 1, two: 3}\n",
);
const SETTINGS: (&str, &str) = (
    "settings.yaml",
    "ladder: synthetic-ladder\ntarget_level: two\n",
);
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n  - {id: t1, title: Ship the synthetic feature, project: alpha, effort_hours: 1, impact: 4, urgency: 3, tags: [delivery]}\n",
);
const GOALS: (&str, &str) = (
    "goals.yaml",
    "long_term:\n  - {id: g1, text: Lead design reviews}\n",
);
const RATIO: (&str, &str) = (
    "metrics.jsonl",
    "{\"metric\":\"estimate_ratio\",\"value\":1.5,\"at\":\"2026-11-10T10:00:00+00:00\",\"task\":\"t1\"}\n",
);
const EVIDENCE: (&str, &str) = (
    "work/evidence.jsonl",
    "{\"title\":\"Shipped synthetic feature\",\"at\":\"2026-11-19T10:30:00+00:00\",\"tags\":[\"delivery\",\"quality\"]}\n",
);
/// What `work promo` leaves in `out/`, for this level and an earlier one.
const DOCUMENT: (&str, &str) = ("out/promo-synthetic-ladder-two.md", "# Synthetic case\n");
const CHART: (&str, &str) = (
    "out/promo-synthetic-ladder-two.html",
    "<h1>Synthetic chart</h1>\n",
);
const EARLIER: (&str, &str) = (
    "out/promo-generic-swe-senior.html",
    "<h1>Earlier chart</h1>\n",
);

fn offline(home: &mut Home) {
    with_env(home, "CAREERBREW_LLM", "off");
    with_env(home, "TZ", "UTC");
}

/// A first snapshot, then an edit of it: one ladder added, one changed and
/// one removed.
fn ladder_home(files: &'static [(&'static str, &'static str)]) -> Home {
    let home = prepare_setup(&Setup {
        id: "replan-ladders",
        cli: BASELINE,
        files,
    });
    let path = home._dir.path().join("snap/data/changes/snapshot.json");
    let key = std::fs::read_to_string(&home.key).ok();
    let key = key.as_deref().map(str::trim);
    let raw = std::fs::read(&path).unwrap();
    let plain = careerbrew_vault::open(key, &raw).unwrap();
    let mut snapshot: serde_json::Value = serde_json::from_slice(&plain).unwrap();
    let ladders = snapshot["ladders"].as_object_mut().unwrap();
    ladders.remove("synthetic-ladder");
    *ladders.get_mut("generic-swe").unwrap() = "old".into();
    ladders.insert("former-ladder".into(), "old".into());
    let edited = snapshot.to_string().into_bytes();
    let sealed = raw.starts_with(careerbrew_vault::MAGIC);
    let bytes = match key.filter(|_| sealed) {
        Some(key) => careerbrew_vault::seal(key, &edited).unwrap(),
        None => edited,
    };
    std::fs::write(path, bytes).unwrap();
    home
}

/// A plugin change after the baseline, as one setup.
fn plugin_home(id: &'static str, cli: &'static [&'static [&'static str]]) -> Home {
    prepare_setup(&Setup {
        id,
        cli,
        files: &[PLAIN],
    })
}

fn edit_plugin(home: &Home) {
    let data = home._dir.path().join("snap/data");
    std::fs::write(data.join("plugins/acme/note.txt"), "synthetic change\n").unwrap();
}

/// A team file in the installed plugin, and that team selected.
fn select_team(home: &Home, teams: &str) {
    let data = home._dir.path().join("snap/data");
    let manifest = data.join("plugins/acme/careerbrew-plugin.yaml");
    let text = std::fs::read_to_string(&manifest).unwrap() + "team_settings: teams.yaml\n";
    std::fs::write(&manifest, text).unwrap();
    std::fs::write(data.join("plugins/acme/teams.yaml"), teams).unwrap();
    std::fs::write(data.join("settings.yaml"), "selected_team: synth\n").unwrap();
}

/// An added, removed or changed plugin re-assesses the promotion case.
#[test]
fn changes_plugin_pivot_matches_python() {
    strict(NOW);
    let mut added = plugin_home("replan-plugin-added", &[&["changes"], ACME_ADD]);
    offline(&mut added);
    assert_same(&added, &["changes"], true, "an added plugin");

    let mut removed = plugin_home("replan-plugin-removed", &[ACME_ADD, &["changes"]]);
    let data = removed._dir.path().join("snap/data");
    std::fs::remove_dir_all(data.join("plugins/acme")).unwrap();
    std::fs::write(data.join("plugins.lock.json"), r#"{"plugins":{}}"#).unwrap();
    offline(&mut removed);
    assert_same(&removed, &["changes"], true, "a removed plugin");

    let mut changed = plugin_home("replan-plugin-edited", &[ACME_ADD, &["changes"]]);
    edit_plugin(&changed);
    offline(&mut changed);
    assert_same(&changed, &["changes"], true, "a changed plugin folder");

    let mut team = plugin_home("replan-plugin-team", &[ACME_ADD, &["changes"]]);
    select_team(&team, TEAMS);
    offline(&mut team);
    assert_same(&team, &["changes"], true, "a changed plugin with a team");

    // A team's work hours are planner inputs, read by the full planner.
    let mut hours = plugin_home("replan-plugin-hours", &[ACME_ADD, &["changes"]]);
    select_team(&hours, "synth:\n  ladder: acme-eng\n  work_end: '12:00'\n");
    offline(&mut hours);
    assert_same(&hours, &["changes"], true, "a team with work hours");
}

/// A home with tasks or goals re-plans with the full planner.
#[test]
fn changes_full_replan_matches_python() {
    strict(NOW);
    for files in [
        &[PLAIN, LADDER, TASKS] as &[(&str, &str)],
        &[PLAIN, LADDER, TASKS, GOALS, RATIO],
        &[PLAIN, LADDER, GOALS],
        // A saved estimate ratio and no task or goal.
        &[PLAIN, LADDER, RATIO],
    ] {
        let mut home = ladder_home(files);
        offline(&mut home);
        assert_same(&home, &["changes"], true, "full replan");
    }
}

/// The replan does not read the `data` of an expired item, so its shape does
/// not stop the command.
#[test]
fn changes_replan_with_an_odd_expired_item_matches_python() {
    strict(NOW);
    let mut home = ladder_home(&[PLAIN, LADDER, TASKS]);
    offline(&mut home);
    let day = home._dir.path().join("snap/data/day");
    std::fs::create_dir_all(&day).unwrap();
    let inbox = r#"{"items": [{"status": "expired", "type": "x", "data": 1}]}"#;
    std::fs::write(day.join("inbox.json"), inbox).unwrap();
    assert_same(&home, &["changes"], true, "an odd expired item");
}

/// The documents `work promo` saved do not stop the replan.
#[test]
fn changes_replan_after_work_promo_matches_python() {
    strict(NOW);
    for files in [
        &[PLAIN, LADDER, SETTINGS, DOCUMENT, CHART, EARLIER] as &[(&str, &str)],
        &[PLAIN, LADDER, SETTINGS, TASKS, DOCUMENT, CHART, EARLIER],
    ] {
        let mut home = ladder_home(files);
        offline(&mut home);
        assert_same(&home, &["changes"], true, "replan after work promo");
    }
}

/// #3133 intentional difference from Python. Replanning must preserve
/// the previous open document and display the same local day as work promo.
#[test]
fn changes_replaces_the_promotion_document_with_local_dates() {
    use std::fs;
    use std::io::Read;
    strict(NOW);
    let mut home = ladder_home(&[PLAIN, LADDER, SETTINGS, TASKS]);
    offline(&mut home);
    restore(&home);
    fs::write(
        home.data.join(SETTINGS.0),
        format!("{}timezone: America/Toronto\n", SETTINGS.1),
    )
    .unwrap();
    fs::write(
        home.data.join(EVIDENCE.0),
        EVIDENCE.1.replace("10:30", "03:30"),
    )
    .unwrap();
    fs::create_dir_all(home.data.join("out")).unwrap();
    let doc = home.data.join(DOCUMENT.0);
    fs::write(&doc, DOCUMENT.1).unwrap();
    let mut previous = fs::File::open(&doc).unwrap();
    let got = observe_current(&home, &["changes"], &Side::Native);
    assert_eq!(got.code, Some(0), "{}", got.stdout);
    let mut notes = String::new();
    previous.read_to_string(&mut notes).unwrap();
    assert_eq!(notes, DOCUMENT.1);
    let text = fs::read_to_string(doc).unwrap();
    assert!(
        text.contains("2026-11-18 Shipped synthetic feature"),
        "{text}"
    );
}

/// A custom ladder takes the full planner, which reads the home's time zone.
#[test]
fn changes_replan_in_another_time_zone_matches_python() {
    strict(NOW);
    let mut home = ladder_home(&[
        PLAIN,
        LADDER,
        (
            "settings.yaml",
            "ladder: synthetic-ladder\ntarget_level: two\ntimezone: Europe/Paris\n",
        ),
    ]);
    offline(&mut home);
    assert_same(&home, &["changes"], true, "replan in another time zone");
}

/// The full planner of a sealed home reads and writes sealed records.
#[test]
fn changes_full_replan_sealed_matches_python() {
    strict(NOW);
    let mut home = ladder_home(&[LADDER, SETTINGS, TASKS, EVIDENCE]);
    let key = std::fs::read_to_string(&home.key).unwrap();
    for rel in [LADDER.0, SETTINGS.0, TASKS.0, EVIDENCE.0] {
        let path = home._dir.path().join("snap/data").join(rel);
        let raw = std::fs::read(&path).unwrap();
        std::fs::write(&path, careerbrew_vault::seal(key.trim(), &raw).unwrap()).unwrap();
    }
    offline(&mut home);
    assert_same(&home, &["changes"], true, "sealed full replan");
}

/// The model writes the summary, also when its reply is not text.
#[test]
fn changes_replan_with_a_model_matches_python() {
    strict(NOW);
    for reply in [
        serde_json::json!("A synthetic summary."),
        serde_json::json!(7),
    ] {
        let mut home = ladder_home(&[PLAIN, LADDER, TASKS]);
        let (port, _) = model::fake_reply(serde_json::json!({
            "choices": [{"message": {"role": "assistant", "content": reply}}]
        }));
        model::model_repo(&mut home, port, oracle::recording());
        with_env(&mut home, "TZ", "UTC");
        assert_same(&home, &["changes"], true, "replan with a model");
    }
}

/// A goal file of an older release still has `upcoming:`. Python moves it
/// to the queue, so the run goes to Python before any write.
#[test]
fn changes_replan_with_an_upcoming_goal_goes_to_python() {
    strict(NOW);
    let mut home = ladder_home(&[
        PLAIN,
        LADDER,
        (
            "goals.yaml",
            "upcoming:\n  text: Learn synthetic design\n  date: '2026-12-01'\n",
        ),
    ]);
    offline(&mut home);
    assert_refused_unwritten(&home, &["changes"], "an upcoming goal");
}

/// In a plugin home, a business route to another machine needs a grant.
/// Without one the run goes to Python, which refuses it.
#[test]
fn changes_replan_with_a_remote_route_goes_to_python() {
    strict(NOW);
    let mut home = plugin_home("replan-remote-route", &[ACME_ADD, &["changes"]]);
    edit_plugin(&home);
    let (port, asked) = model::fake_reply(serde_json::json!({
        "choices": [{"message": {"role": "assistant", "content": "A synthetic summary."}}]
    }));
    model::model_repo(&mut home, port, false);
    with_env(&mut home, "TZ", "UTC");
    let config = home._dir.path().join("repo/config/models.yaml");
    let local = std::fs::read_to_string(&config).unwrap();
    let remote = local.replace(
        &format!("http://127.0.0.1:{port}/v1"),
        "https://models.example.com/v1",
    );
    std::fs::write(&config, remote).unwrap();
    assert_refused_unwritten(&home, &["changes"], "a remote route without a grant");

    // The control: the same home with the local route is served.
    std::fs::write(&config, local).unwrap();
    let served = observe(&home, &["changes"], &Side::Native);
    assert_eq!(served.code, Some(0), "{}", served.stdout);
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
}

const INIT: &[&str] = &["init"];
const ADD_TASK: &[&str] = &[
    "work",
    "task",
    "Write the synthetic doc",
    "--impact",
    "3",
    "--hours",
    "1",
    "--why",
    "synthetic reason",
];
const ICS: &str = "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:s1\nSUMMARY:Sample sync\nDTSTART:20261120T150000Z\nDTEND:20261120T153000Z\nEND:VEVENT\nEND:VCALENDAR\n";

/// Adds the ladder after the first snapshot, so the next run re-plans.
fn add_ladder(home: &Home) {
    let folder = home._dir.path().join("snap/data/ladders");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("synthetic.yaml"), LADDER.1).unwrap();
}

/// A home that `init` wrote holds files the planner does not read, such as
/// the mail accounts. They do not send the re-plan to Python.
#[test]
fn changes_replan_in_an_init_home_matches_python() {
    strict(NOW);
    let mut task = prepare_setup(&Setup {
        id: "replan-init-task",
        cli: &[INIT, ADD_TASK, &["changes"]],
        files: &[],
    });
    add_ladder(&task);
    offline(&mut task);
    assert_same(&task, &["changes"], true, "an init home with a task");

    let mut calendar = prepare_setup(&Setup {
        id: "replan-init-calendar",
        cli: &[INIT, &["changes"]],
        files: &[],
    });
    add_ladder(&calendar);
    let data = calendar._dir.path().join("snap/data");
    std::fs::write(
        data.join("day/calendars.yaml"),
        "calendars: [{kind: ics, path: ~/sample.ics}]\n",
    )
    .unwrap();
    std::fs::write(
        calendar
            ._dir
            .path()
            .join("snap")
            .join("home")
            .join("sample.ics"),
        ICS,
    )
    .unwrap();
    offline(&mut calendar);
    assert_same(&calendar, &["changes"], true, "a local calendar");
}

/// The used home of the Python need count: a file of every kind the app
/// writes in daily use.
#[test]
fn changes_replan_in_a_used_home_matches_python() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "replan-used",
        cli: &[INIT, &["changes"]],
        files: &[],
    });
    let files: std::collections::BTreeMap<String, String> =
        serde_json::from_str(include_str!("python_need/used.json")).unwrap();
    let data = home._dir.path().join("snap/data");
    for (rel, text) in &files {
        let path = data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    add_ladder(&home);
    std::fs::write(
        home._dir
            .path()
            .join("snap")
            .join("home")
            .join("sample.ics"),
        ICS,
    )
    .unwrap();
    offline(&mut home);
    assert_same(&home, &["changes"], true, "the used home");
}

fn edit_snapshot(home: &common::Home, edit: impl FnOnce(&mut serde_json::Value)) {
    let path = home._dir.path().join("snap/data/changes/snapshot.json");
    let key = std::fs::read_to_string(&home.key).ok();
    let key = key.as_deref().map(str::trim);
    let raw = std::fs::read(&path).unwrap();
    let plain = careerbrew_vault::open(key, &raw).unwrap();
    let mut prev: serde_json::Value = serde_json::from_slice(&plain).unwrap();
    edit(&mut prev);
    let edited = prev.to_string().into_bytes();
    let bytes = match key {
        Some(key) => careerbrew_vault::seal(key, &edited).unwrap(),
        None => edited,
    };
    std::fs::write(path, bytes).unwrap();
}

// ---------- changes: fetched source pages ----------

const PIPELINE: (&str, &str) = (
    "jobs/strategy.json",
    r#"{"tiers": {"a": [{"company": "Datadog"}]}}"#,
);
const DATADOG_PAGES: [&str; 3] = [
    "careers.datadoghq.com/candidate-experience.html",
    "careers.datadoghq.com/root.html",
    "interviewing.io/datadog-interview-questions.html",
];

/// The recorded answer of each source page, outside the data root.
fn record_pages(folder: &std::path::Path, marker: &str) {
    for name in DATADOG_PAGES {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let body = format!("<h1>Loop &eacute; {marker}</h1>\x1c<p>&lt;b&gt;{name}&lt;/b&gt;</p>");
        std::fs::write(path, body).unwrap();
    }
}

/// `--fetch` downloads, hashes and saves each source page of the pipeline:
/// a first run, an unchanged one, then a changed and a removed page.
#[test]
fn changes_fetched_pages_match_python() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "changes-fetch-pages",
        cli: &[],
        files: &[PLAIN, PIPELINE],
    });
    let folder = home._dir.path().join("pages");
    record_pages(&folder, "one");
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        folder.to_str().unwrap(),
    );
    let args: &[&str] = &["changes", "--fetch"];
    assert_same(&home, args, true, "a first fetch");

    // A saved hash that differs, a page that is gone and one no company cites.
    let mut later = prepare_setup(&Setup {
        id: "changes-fetch-pivot",
        cli: BASELINE,
        files: &[PLAIN, PIPELINE],
    });
    edit_snapshot(&later, |snapshot| {
        snapshot["pages"] = serde_json::json!({
            "careers-datadog-careers": "0000000000000000",
            "careers-datadog-the-candidate-experience": "0000000000000000",
            "retired-source": "0000000000000000",
        });
    });
    let folder = later._dir.path().join("pages");
    record_pages(&folder, "two");
    std::fs::remove_file(folder.join(DATADOG_PAGES[1])).unwrap();
    common::with_env(
        &mut later,
        "CAREERBREW_HTTP_FIXTURES",
        folder.to_str().unwrap(),
    );
    let label = "a changed and a removed page";
    if oracle::recording() {
        assert_same(&later, args, true, label);
        return;
    }
    // Intentional difference (#3278): a tracked page that does not answer keeps
    // its saved hash, and the command fails. Python called that page removed.
    let case = oracle::replay_case(&later, args, label);
    let native = observe(&later, args, &Side::Native);
    let gone = "removed: page careers-datadog-careers ";
    let python = case["python"]["stdout"].as_str().unwrap();
    assert_eq!(python.matches(gone).count(), 1, "{python}");
    let shown: String = python
        .split_inclusive('\n')
        .filter(|line| !line.starts_with(gone))
        .collect();
    assert_eq!((native.code, native.stdout), (Some(2), shown));
    let saved = std::fs::read_to_string(later.data.join("changes/snapshot.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let pages = saved["pages"].as_object().unwrap();
    assert_eq!(pages["careers-datadog-careers"], "0000000000000000");
    assert_ne!(
        pages["careers-datadog-the-candidate-experience"],
        "0000000000000000"
    );
    assert!(!pages.contains_key("retired-source"), "{saved}");
}

/// Python stops on a task list that is a number (src/careerbrew/day/planner.py),
/// so one sentence names the file before any write (#2274).
#[test]
fn changes_replan_names_a_day_file_python_stops_on() {
    strict(NOW);
    let mut home = ladder_home(&[PLAIN, LADDER, ("work/tasks.yaml", "tasks: 5\n")]);
    offline(&mut home);
    assert_stopped_unwritten(&home, &["changes"], "a task list that is a number");
}

/// Ladder text fields that are empty or `0.0`. Python prints them with `str()`
/// or passes over them.
const EMPTY_FORMS: (&str, &str) = (
    "ladders/synthetic.yaml",
    "id: synthetic-ladder\nname: Synthetic ladder\nlevels: [one, two]\ncompetencies:\n  - id: craft\n    name: Craft\n    weight: 0.5\n    signals: {tags: [quality]}\n    expect: {one: 1, two: 3}\n    how_to_close: []\n    descriptions: {two: []}\n    examples: {two: {looks_like: [[], {}, 0.0], doesnt_look_like: 0.0}}\n  - id: reach\n    name: Reach\n    weight: 0.4\n    signals: {tags: [reach]}\n    expect: {one: 1, two: 3}\n    how_to_close: {}\n    descriptions: {two: 0.0}\n    examples: {two: {}}\n  - id: care\n    name: Care\n    weight: 0.3\n    signals: {tags: [care]}\n    expect: {one: 1, two: 3}\n    how_to_close: 0.0\n    examples: {two: []}\n",
);

#[test]
fn changes_replan_with_empty_ladder_forms_matches_python() {
    strict(NOW);
    for files in [
        &[PLAIN, EMPTY_FORMS, SETTINGS] as &[(&str, &str)],
        &[PLAIN, EMPTY_FORMS, SETTINGS, TASKS, EVIDENCE],
    ] {
        let mut home = ladder_home(files);
        offline(&mut home);
        assert_same(&home, &["changes"], true, "empty ladder forms");
    }
}

/// A file after a run: whether it is a link, and its text.
fn end(home: &Home, rel: &str) -> serde_json::Value {
    let path = home.data.parent().unwrap().join(rel);
    let link = path.symlink_metadata().is_ok_and(|meta| meta.is_symlink());
    serde_json::json!({"link": link, "text": std::fs::read_to_string(&path).ok()})
}

/// An output that is a link to a file not there yet. Python writes through it
/// or replaces it.
#[cfg(unix)]
#[test]
fn changes_replan_with_a_dangling_output_link_matches_python() {
    strict(NOW);
    let mut differ = Vec::new();
    for (link, target) in [
        ("data/out/promo-synthetic-ladder-two.md", "../../kept/doc"),
        ("data/metrics.jsonl", "../kept/metrics"),
        ("data/day/plan-2026-11-20.json", "../../kept/plan"),
        ("data/work/evidence.jsonl", "../../kept/evidence"),
        ("data/goals.yaml", "../kept/goals"),
    ] {
        let mut home = ladder_home(&[PLAIN, LADDER, SETTINGS, TASKS]);
        offline(&mut home);
        let snap = home._dir.path().join("snap");
        std::fs::create_dir_all(snap.join("kept")).unwrap();
        let path = snap.join(link);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(target, path).unwrap();
        let args: &[&str] = &["changes"];
        let kept = format!("kept/{}", target.rsplit('/').next().unwrap());
        let run = |side: &Side| {
            let seen = oracle::result(&observe(&home, args, side));
            serde_json::json!({"seen": seen, "link": end(&home, link), "target": end(&home, &kept)})
        };
        let want = oracle::answer(link, oracle::start(&home, args), || run(&Side::Python));
        let got = run(&Side::Native);
        if got != want {
            differ.push(format!("{link}: native {got} python {want}"));
        }
    }
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}

/// Python makes the `logs` folder before its first event and stops on a link
/// to a missing folder. Native names the link before writing.
#[cfg(unix)]
#[test]
fn changes_replan_stops_on_a_broken_logs_link() {
    strict(NOW);
    let mut home = ladder_home(&[PLAIN, LADDER, SETTINGS, TASKS]);
    offline(&mut home);
    let snap = home._dir.path().join("snap");
    std::fs::create_dir_all(snap.join("kept")).unwrap();
    let logs = snap.join("data/logs");
    if logs.exists() {
        std::fs::remove_dir_all(&logs).unwrap();
    }
    std::os::unix::fs::symlink("../kept/logs", logs).unwrap();
    // With `out` there, only the link decides.
    std::fs::create_dir_all(snap.join("data/out")).unwrap();
    let args: &[&str] = &["changes"];
    let want = oracle::answer("a broken logs link", oracle::start(&home, args), || {
        let seen = oracle::result(&observe(&home, args, &Side::Python));
        serde_json::json!({"seen": seen, "made": made(&home, "kept/logs")})
    });
    assert_ne!(want["seen"]["code"], 0, "Python stops: {want}");
    common::restore(&home);
    common::assert_damage(&home,args,"error: logs, item 1, key output: output link is broken or has the wrong file type (fix: remove the invalid link). Nothing was changed.");
    assert!(!made(&home, "kept/logs"), "native made the link target");
    let link = home.data.join("logs");
    assert!(link.symlink_metadata().unwrap().is_symlink());

    // The control: the same home with a regular `logs` folder is served.
    let logs = snap.join("data/logs");
    std::fs::remove_file(&logs).unwrap();
    std::fs::create_dir_all(logs).unwrap();
    let served = observe(&home, args, &Side::Native);
    assert_eq!(
        served.code,
        Some(0),
        "a regular logs folder: {}",
        served.stdout
    );
}

/// Whether the run left something at `rel`, a path beside the data folder.
fn made(home: &Home, rel: &str) -> bool {
    home.data.parent().unwrap().join(rel).exists()
}

/// A hard link has no other path, so the file itself has to tell. The link is
/// made after `restore`, because the copy of a home does not keep it.
#[cfg(unix)]
#[test]
fn changes_replan_with_an_output_hard_linked_to_the_task_list_is_refused() {
    strict(NOW);
    let mut home = ladder_home(&[PLAIN, LADDER, SETTINGS, TASKS]);
    offline(&mut home);
    restore(&home);
    let tasks = home.data.join("work/tasks.yaml");
    let before = std::fs::read(&tasks).unwrap();
    std::fs::create_dir_all(home.data.join("out")).unwrap();
    let document = home.data.join("out/promo-synthetic-ladder-two.md");
    std::fs::hard_link(&tasks, document).unwrap();
    common::assert_damage(
        &home,
        &["changes"],
        "error: out/promo-*.md, item 1, key output: output shares a file with work/tasks.yaml (fix: remove the output link). Nothing was changed.",
    );
    assert_eq!(
        std::fs::read(&tasks).unwrap(),
        before,
        "the task list changed"
    );
}

/// The plan of today is replaced by a new file, so a hard link of it to the
/// plan of yesterday loses nothing.
#[cfg(unix)]
#[test]
fn changes_replan_with_today_hard_linked_to_yesterday_keeps_yesterday() {
    strict(NOW);
    let mut home = ladder_home(&[PLAIN, LADDER, SETTINGS, TASKS]);
    offline(&mut home);
    restore(&home);
    std::fs::create_dir_all(home.data.join("day")).unwrap();
    let yesterday = home.data.join("day/plan-2026-11-19.json");
    let before = br#"{"date": "2026-11-19", "schedule": []}"#;
    std::fs::write(&yesterday, before).unwrap();
    std::fs::hard_link(&yesterday, home.data.join("day/plan-2026-11-20.json")).unwrap();
    let seen = observe_current(&home, &["changes"], &Side::Native);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_eq!(std::fs::read(&yesterday).unwrap(), before);
}

/// The promotion document and the metrics file link to one missing file.
/// Python writes the document, adds a metrics row and then stops.
#[cfg(unix)]
#[test]
fn changes_replan_stops_on_one_target_for_two_outputs() {
    strict(NOW);
    let mut home = ladder_home(&[PLAIN, LADDER, SETTINGS, TASKS]);
    offline(&mut home);
    let snap = home._dir.path().join("snap");
    std::fs::create_dir_all(snap.join("kept")).unwrap();
    std::fs::create_dir_all(snap.join("data/out")).unwrap();
    for (link, target) in [
        ("data/out/promo-synthetic-ladder-two.md", "../../kept/one"),
        ("data/metrics.jsonl", "../kept/one"),
    ] {
        std::os::unix::fs::symlink(target, snap.join(link)).unwrap();
    }
    let args: &[&str] = &["changes"];
    let want = oracle::answer(
        "one target for two outputs",
        oracle::start(&home, args),
        || {
            let seen = oracle::result(&observe(&home, args, &Side::Python));
            serde_json::json!({"seen": seen, "target": end(&home, "kept/one")})
        },
    );
    assert_ne!(want["seen"]["code"], 0, "Python stops: {want}");
    common::restore(&home);
    common::assert_damage(&home,args,"error: out/promo-*.md, item 1, key output: two outputs share a file (fix: give each output a separate file). Nothing was changed.");
    assert!(!made(&home, "kept/one"), "native wrote the shared target");
}

/// Python writes the document through the link and into a file that its
/// planner reads, so careerbrew refuses before any write.
#[cfg(unix)]
#[test]
fn changes_replan_with_an_output_on_a_planner_file_is_refused() {
    strict(NOW);
    for input in ["work/tasks.yaml", "day/plan-2026-11-19.json"] {
        let mut home = ladder_home(&[PLAIN, LADDER, SETTINGS]);
        offline(&mut home);
        let snap = home._dir.path().join("snap");
        for folder in ["data/out", "data/day", "data/work"] {
            std::fs::create_dir_all(snap.join(folder)).unwrap();
        }
        let link = snap.join("data/out/promo-synthetic-ladder-two.md");
        std::os::unix::fs::symlink(format!("../{input}"), link).unwrap();
        restore(&home);
        common::assert_damage(
            &home,
            &["changes"],
            &format!("error: out/promo-*.md, item 1, key output: output shares a file with {input} (fix: remove the output link). Nothing was changed."),
        );
        assert!(!made(&home, input), "native wrote {input}");
    }
}

#[test]
fn damaged_replan_inputs_stop_and_recover() {
    strict(NOW);
    let mut home = ladder_home(&[PLAIN, LADDER, SETTINGS, TASKS]);
    offline(&mut home);
    for (rel, bad, good, key, place) in [
        (
            "goals.yaml",
            "long_term: false",
            GOALS.1,
            "long_term",
            "line 1",
        ),
        (
            "work/projects.yaml",
            "projects: []",
            "projects: {}",
            "projects",
            "line 1",
        ),
        (
            "work/evidence.jsonl",
            r#"{"tags":5}"#,
            EVIDENCE.1,
            "tags",
            "line 1",
        ),
        (
            "day/plan-2026-11-20.json",
            r#"{"schedule":5}"#,
            r#"{"schedule":[]}"#,
            "schedule",
            "item 1, key schedule",
        ),
    ] {
        restore(&home);
        let path = home.data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bad).unwrap();
        common::assert_damage(&home,&["changes"],&format!("error: {rel}, {place}: invalid {key} (fix: restore it from a backup). Nothing was changed."));
        std::fs::write(path, good).unwrap();
        assert_eq!(
            observe_current(&home, &["changes"], &Side::Native).code,
            Some(0),
            "{rel}"
        );
    }
    for rel in [
        "out/promo-synthetic-ladder-two.md",
        "goals.yaml",
        ".metrics.jsonl.lock",
        "metrics.jsonl",
        "logs/events.jsonl",
        "work/evidence.jsonl",
    ] {
        restore(&home);
        let path = home.data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        if path.exists() {
            std::fs::remove_file(&path).unwrap();
        }
        let name = if rel.starts_with("out/") {
            "out/promo-*.md"
        } else {
            rel
        };
        let outside = home.data.parent().unwrap().join("targets");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink("missing", outside.join("broken")).unwrap();
        for target in [
            outside.join("missing/target"),
            outside.join("broken"),
            outside.clone(),
        ] {
            std::os::unix::fs::symlink(target, &path).unwrap();
            let before = common::data_tree(&outside);
            common::assert_damage(
                &home,
                &["changes"],
                &format!("error: {name}, item 1, key output: output link is broken or has the wrong file type (fix: remove the invalid link). Nothing was changed."),
            );
            assert_eq!(common::data_tree(&outside), before);
            std::fs::remove_file(&path).unwrap();
        }
        assert_eq!(
            observe_current(&home, &["changes"], &Side::Native).code,
            Some(0),
            "{rel}"
        );
    }
}

#[cfg(unix)]
#[test]
fn replan_rejects_every_pair_of_outputs_sharing_an_inode() {
    strict(NOW);
    let mut home = ladder_home(&[PLAIN, LADDER, SETTINGS, TASKS]);
    offline(&mut home);
    let outputs = [
        "out/promo-synthetic-ladder-two.md",
        "metrics.jsonl",
        "work/evidence.jsonl",
        "goals.yaml",
    ];
    for (index, first) in outputs.iter().enumerate() {
        for second in &outputs[index + 1..] {
            restore(&home);
            let path = home.data.join(first);
            let alias = home.data.join(second);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            std::fs::hard_link(&path, &alias).unwrap();
            let name = if index == 0 { "out/promo-*.md" } else { first };
            common::assert_damage(
                &home,
                &["changes"],
                &format!("error: {name}, item 1, key output: two outputs share a file (fix: give each output a separate file). Nothing was changed."),
            );
            std::fs::remove_file(&alias).unwrap();
            std::fs::remove_file(&path).unwrap();
            assert_eq!(
                observe_current(&home, &["changes"], &Side::Native).code,
                Some(0),
                "{first} and {second}"
            );
        }
    }
}
