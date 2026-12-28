//! Recorded Python answers for the day log and watcher rows of the unit test
//! map (#2088).
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
pub mod seed;
#[path = "common/terminal.rs"]
mod terminal;

use common::{Home, Setup};
use serde_json::{json, Value};

const NOW: &str = "2026-10-21T10:00:00";
const PROJECT: &str = "{incarnation_id: '44444444444444444444444444444444', \
    created_at: '2026-10-01T10:00:00+00:00', memory: '', sources: [], tasks: []}";

fn home(id: &'static str, files: &[(&'static str, String)]) -> Home {
    let mut all = vec![
        (".plaintext", ""),
        (
            "settings.yaml",
            "timezone: Etc/UTC\nquestions_per_day: 10\n",
        ),
    ];
    for (name, text) in files {
        all.push((*name, text.clone().leak()));
    }
    let mut home = oracle::prepare_setup(&Setup {
        id,
        cli: &[],
        files: all.leak(),
    });
    common::native_checkout(&mut home);
    home
}

/// Runs one command in both programs and keeps the result for the next one.
fn step(home: &Home, args: &[&str]) -> String {
    let label = args.join(" ");
    let (got, _) = oracle::compare_live(home, args, true, &label);
    assert_eq!(got.code, Some(0), "{label}: {got:?}");
    seed::snapshot(home);
    got.stdout
}

/// Decided questions, one for each (status, day of October).
fn decided(kind: &str, data: Value, decisions: &[(&str, u8)]) -> String {
    let items: Vec<Value> = decisions
        .iter()
        .enumerate()
        .map(|(n, (status, day))| {
            json!({"id": format!("old-{n}"), "type": "question", "kind": kind, "data": data,
                   "status": status, "decided_at": format!("2026-10-{day:02}T10:00:{n:02}")})
        })
        .collect();
    json!({ "items": items }).to_string()
}

/// `data[field]` of the open questions of one kind, in order of the name.
fn asked(home: &Home, kind: &str, field: &str) -> Vec<String> {
    let text = std::fs::read_to_string(home.data.join("day/inbox.json")).unwrap();
    let inbox: Value = serde_json::from_str(&text).unwrap();
    let mut names: Vec<String> = inbox["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == kind && item["status"] == "open")
        .map(|item| item["data"][field].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

fn feedback(
    home: &Home,
) -> std::collections::BTreeMap<careerbrew_day::signals::Key, careerbrew_day::signals::Counts> {
    use careerbrew_setup::value::to_canon;
    let read = |name| {
        serde_json::from_str::<Value>(&std::fs::read_to_string(home.data.join(name)).unwrap())
            .unwrap()
    };
    let inbox = read("day/inbox.json");
    let resets = home
        .data
        .join("day/signal-resets.json")
        .is_file()
        .then(|| to_canon(&read("day/signal-resets.json")["resets"]));
    let rows: Vec<_> = inbox["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(to_canon)
        .collect();
    careerbrew_day::signals::inbox_counts(
        &rows,
        resets.as_ref(),
        "2026-10-21T10:00:00Z".parse().unwrap(),
    )
    .unwrap()
}

/// feedback signals: three skips in a row mute one kind of question
/// for one project, for 14 days.
#[test]
fn skipped_questions_stop_for_that_project_only() {
    common::strict_here(NOW);
    let projects = format!("projects:\n  billing: {PROJECT}\n  ledger: {PROJECT}\n");
    let billing = json!({"project": "billing"});
    for (id, decisions, want) in [
        (
            "mute-three",
            &[("dismissed", 20), ("dismissed", 20), ("dismissed", 20)][..],
            &["ledger"][..],
        ),
        (
            "mute-answered",
            &[
                ("dismissed", 20),
                ("dismissed", 20),
                ("answered", 20),
                ("dismissed", 20),
            ],
            &["billing", "ledger"],
        ),
        (
            "mute-over",
            &[("dismissed", 5), ("dismissed", 5), ("dismissed", 5)],
            &["billing", "ledger"],
        ),
    ] {
        let inbox = decided("memory", billing.clone(), decisions);
        let home = home(
            id,
            &[
                ("work/projects.yaml", projects.clone()),
                ("day/inbox.json", inbox),
            ],
        );
        step(&home, &["day", "inbox"]);
        assert_eq!(asked(&home, "memory", "project"), want, "{id}");
    }
}

/// `signals reset` brings the muted question back.
#[test]
fn a_reset_signal_asks_again() {
    common::strict_here(NOW);
    let skips = [("dismissed", 20), ("dismissed", 20), ("dismissed", 20)];
    let inbox = decided("memory", json!({"project": "billing"}), &skips);
    let home = home(
        "mute-reset",
        &[
            (
                "work/projects.yaml",
                format!("projects:\n  billing: {PROJECT}\n"),
            ),
            ("day/inbox.json", inbox),
        ],
    );
    step(&home, &["day", "inbox"]);
    assert_eq!(asked(&home, "memory", "project"), [""; 0]);
    let said = step(&home, &["signals", "reset", "memory", "project:billing"]);
    assert!(said.contains("3 decision(s) forgotten"), "{said}");
    assert!(feedback(&home).is_empty());
    step(&home, &["day", "inbox"]);
    assert_eq!(asked(&home, "memory", "project"), ["billing"]);
}

/// Skipped questions about pull requests keep the ones about tickets.
#[test]
fn skipped_questions_of_one_tool_keep_the_other_tool() {
    common::strict_here(NOW);
    let results = "{\"id\":\"r1\",\"kind\":\"pr\",\"title\":\"Synthetic change\"}\n\
                   {\"id\":\"r2\",\"kind\":\"jira\",\"title\":\"Synthetic ticket\"}\n";
    let skips = [("dismissed", 20), ("dismissed", 20), ("dismissed", 20)];
    let inbox = decided("impact", json!({"source": "github"}), &skips);
    let home = home(
        "mute-tool",
        &[
            ("day/2026-10-21.jsonl", results.to_owned()),
            ("day/inbox.json", inbox),
        ],
    );
    step(&home, &["day", "inbox"]);
    assert_eq!(asked(&home, "impact", "source"), ["jira"]);
}

/// The owner reads what each decision changed, and the added kinds of line.
#[test]
fn the_owner_reads_what_each_decision_changed() {
    common::strict_here(NOW);
    let item = |id: u8, kind: &str, more: Value| {
        let mut item = json!({"id": format!("old-{id}"), "kind": kind, "status": "dismissed",
            "decided_at": format!("2026-10-20T10:00:0{id}")});
        item.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        item
    };
    let plugin = json!({"type": "proposal", "origin": "plugin:noisy"});
    let question = json!({"type": "question", "data": {"project": "billing"}});
    let items: Vec<Value> = (0..4)
        .map(|n| item(n, "plugin", plugin.clone()))
        .chain((4..7).map(|n| item(n, "competency", question.clone())))
        .collect();
    let inbox = json!({ "items": items }).to_string();
    let home = home("signals-owner", &[("day/inbox.json", inbox)]);
    terminal::assert_same_tty(&home, &["signals"], "signals on a terminal");
    let rows = step(&home, &["signals", "--json"]);
    assert!(rows.contains("competency"), "{rows}");
}

/// `signals` names the kinds of line the owner adds (#238).
#[test]
fn signals_name_the_lines_the_owner_adds() {
    common::strict_here(NOW);
    let draft = "sample: delivered an example change.";
    let body =
        format!("{draft}\nLed the planning meeting with design.\nLaunched the export: now live.");
    let row = |day: &str| {
        let row = json!({"day": day, "from": "sent", "draft": draft, "shown": draft, "body": body});
        format!("{row}\n")
    };
    let rows = row("2026-10-19") + &row("2026-10-20");
    let home = home("pm-added", &[("day/pm-edits.jsonl", rows)]);
    // The label shows on a terminal only.
    terminal::assert_same_tty(&home, &["signals"], "signals with added lines");
}

/// A decision about one suggestion of a plugin, on one day.
fn suggestion_decision(plugin: &str, n: u8, status: &str, day: &str) -> Value {
    json!({"id": format!("{plugin}-{n}"), "type": "proposal", "kind": "plugin",
           "origin": format!("plugin:{plugin}"), "data": {"plugin": plugin},
           "status": status, "decided_at": format!("{day}T10:00:{n:02}")})
}

/// `day suggestions` tells a plugin the weight of its next suggestions.
#[test]
fn a_plugin_reads_the_weight_of_its_next_suggestions() {
    common::strict_here(NOW);
    let row = json!({"accept": "Read it", "at": "2026-10-19T10:00:00+00:00", "link": "",
        "origin": "plugin:demo", "plugin": "demo", "ref": "r9", "task": "",
        "what": "Synthetic idea", "why": "w"});
    let items: Vec<Value> = ["accepted", "dismissed", "dismissed", "dismissed"]
        .iter()
        .enumerate()
        .map(|(n, status)| suggestion_decision("demo", n as u8, status, "2026-10-20"))
        .collect();
    let home = home(
        "plugin-weight",
        &[
            ("day/suggestions.jsonl", format!("{row}\n")),
            ("day/inbox.json", json!({ "items": items }).to_string()),
        ],
    );
    let said = step(&home, &["day", "suggestions"]);
    assert!(said.contains("rank with weight 0.667"), "{said}");
    let counts = feedback(&home);
    let demo = &counts[&("plugin".into(), "plugin:demo".into())];
    assert_eq!((demo.accepted, demo.dismissed), (1, 3));

    let old: Vec<_> = (0..5)
        .map(|n| suggestion_decision("demo", n, "dismissed", "2026-06-01"))
        .collect();
    std::fs::write(
        home.data.join("day/inbox.json"),
        json!({"items":old}).to_string(),
    )
    .unwrap();
    let shown = common::observe_current(&home, &["day", "suggestions"], &common::Side::Native);
    assert_eq!(shown.code, Some(0), "{shown:?}");
    assert!(
        shown
            .stdout
            .contains("demo: next suggestions rank with weight 1.0 "),
        "{shown:?}"
    );
}

/// Accept, dismiss and answer each keep the time of the decision.
#[test]
fn each_decision_keeps_its_time() {
    common::strict_here(NOW);
    let inbox = json!({"items": [
        {"id": "plugin-b49eb357", "kind": "plugin", "type": "proposal", "status": "open",
         "origin": "plugin:demo", "text": "Synthetic idea", "why": "synthetic reason",
         "data": {"accept": "Read it", "link": "", "plugin": "demo", "ref": "r1",
                  "task": "", "what": "Synthetic idea"}},
        {"id": "plugin-73eced0d", "kind": "plugin", "type": "proposal", "status": "open",
         "origin": "plugin:demo", "data": {"plugin": "demo", "ref": "r2"}},
        {"id": "note-eeee0000", "kind": "note", "type": "question", "status": "open",
         "data": {}},
    ]});
    let home = home("decided-at", &[("day/inbox.json", inbox.to_string())]);
    step(&home, &["day", "accept", "plugin-b49eb357"]);
    step(&home, &["day", "dismiss", "plugin-73eced0d"]);
    step(
        &home,
        &["day", "answer", "note-eeee0000", "a synthetic answer"],
    );
    let text = std::fs::read_to_string(home.data.join("day/inbox.json")).unwrap();
    let saved: Value = serde_json::from_str(&text).unwrap();
    for id in ["plugin-b49eb357", "plugin-73eced0d", "note-eeee0000"] {
        let item = saved["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == id)
            .unwrap();
        let at = item["decided_at"].as_str().unwrap_or_default();
        assert!(at.starts_with("2026-10-21T10:00:00"), "{id}: {item}");
    }
}

/// One "dismiss all" is one decision, old decisions fade, and an expired or
/// open item is not a decision.
#[test]
fn signals_count_a_group_once_and_forget_old_decisions() {
    common::strict_here(NOW);
    let mut items: Vec<Value> = (0..10)
        .map(|n| {
            let mut item = suggestion_decision("grouped", n, "dismissed", "2026-10-20");
            item["decided_group"] = json!("grp-1@2026-10-20T10:00:00");
            item
        })
        .collect();
    items.extend((0..5).map(|n| suggestion_decision("faded", n, "dismissed", "2026-06-01")));
    items.push(suggestion_decision("unused", 0, "expired", "2026-10-20"));
    items.push(suggestion_decision("unused", 1, "open", "2026-10-20"));
    let inbox = json!({ "items": items }).to_string();
    let home = home("signals-window", &[("day/inbox.json", inbox)]);
    let counts = feedback(&home);
    let grouped = &counts[&("plugin".into(), "plugin:grouped".into())];
    assert_eq!((grouped.accepted, grouped.dismissed), (0, 1));
    assert_eq!(careerbrew_day::signals::weight_of(Some(grouped)), 0.667);
    assert!(!counts.contains_key(&("plugin".into(), "plugin:faded".into())));
    assert_eq!(
        careerbrew_day::signals::weight_of(counts.get(&("plugin".into(), "plugin:faded".into()))),
        1.0
    );
    terminal::assert_same_tty(&home, &["signals"], "signals over a group and old days");
}

#[test]
fn open_proposals_keep_input_order_without_decisions() {
    use careerbrew_day::inbox;
    let items = ["b", "a"].map(|plugin| suggestion_decision(plugin, 1, "open", "2026-10-20"));
    let h = home(
        "unranked-proposals",
        &[("day/inbox.json", json!({"items":items}).to_string())],
    );
    common::restore(&h);
    let keys = |_| unreachable!("plaintext");
    let store = careerbrew_vault::store::Store::new(&h.data, false, &keys);
    let now = careerbrew_vault::clock::aware_at("2026-10-21T10:00:00Z")
        .unwrap()
        .to_utc();
    let open = inbox::open_items(&store, &h.data, now).unwrap();
    assert_eq!(
        open.iter()
            .map(|item| inbox::cstr(item, "id").unwrap())
            .collect::<Vec<_>>(),
        ["b-1", "a-1"]
    );
}

/// No decision gives no signal, and `reset` needs a kind and a source that
/// have one.
#[test]
fn signals_without_decisions_change_nothing() {
    common::strict_here(NOW);
    let home = home("signals-none", &[]);
    let said = step(&home, &["signals"]);
    assert!(said.contains("no decisions yet"), "{said}");
    for args in [
        &["signals", "reset"][..],
        &["signals", "reset", "nope", "x"],
    ] {
        let (got, _) = oracle::compare_live(&home, args, true, &args.join(" "));
        assert_ne!(got.code, Some(0), "{args:?}: {got:?}");
    }
}
