//! Teach me's "Save my fix" (issue 846): the card changes in place and the fix
//! survives a Notion import. Ports the asserts of tests/unit/test_issue_846.py.

use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const NOW: &str = "2027-01-04T09:00:00+00:00";
const FIX: &str = "Append at the end, then sift up.";

// Only in-process library calls share the test process environment.
static LIBRARY_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// A temporary folder with the data root in `data` and the key outside it.
struct Home(tempfile::TempDir, PathBuf);

impl Home {
    /// A promotion goal, no new cards a day, and the Notion bundle to import.
    fn new(plain: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("data");
        fs::create_dir_all(&root).unwrap();
        let home = Self(dir, root);
        if plain {
            home.write(".plaintext", "");
        } else {
            let key = home.key();
            careerbrew_vault::synthetic::key_for_data(home.root(), &key, true).unwrap();
        }
        home.write("settings.yaml", "timezone: UTC\ncards_new_per_day: 0\n");
        home.write(
            "goals.yaml",
            "queue:\n- {id: g, kind: promotion, title: Promo case, minutes_per_day: 90}\n",
        );
        let bundle = repo().join("tests/fixtures/notion-bundle");
        for entry in fs::read_dir(bundle).unwrap() {
            let entry = entry.unwrap();
            let text = fs::read_to_string(entry.path()).unwrap();
            home.write(
                &format!("imports/notion/{}", entry.file_name().to_string_lossy()),
                &text,
            );
        }
        home
    }

    fn root(&self) -> &Path {
        &self.1
    }

    fn key(&self) -> PathBuf {
        self.0.path().join("key/backup.key")
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.root().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn run(&self, args: &[&str]) -> String {
        let out = Command::new(BIN)
            .args(args)
            .current_dir(repo())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.root())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.root()),
            )
            .env("CAREERBREW_KEY_FILE", self.key())
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NOW", NOW)
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "UTC")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn next(&self) -> Value {
        serde_json::from_str(&self.run(&["teach", "next", "--json"])).unwrap()
    }

    /// Saves `answer` as the fix for the validate step that is next.
    fn fix(&self, card: &str, answer: &str) -> Value {
        let step = self.next();
        assert_eq!(step["kind"], "validate", "{step}");
        assert_eq!(step["card"]["id"], card, "{step}");
        self.write("fix.txt", answer);
        let file = self.root().join("fix.txt");
        let id = step["id"].as_str().unwrap();
        let args = [
            "teach",
            "complete",
            id,
            "--seconds",
            "5",
            "--json",
            "--answer-file",
            file.to_str().unwrap(),
        ];
        serde_json::from_str(&self.run(&args)).unwrap()
    }

    /// The cards in one saved deck of a plain home.
    fn deck(&self, deck: &str) -> Vec<Value> {
        let file = self.root().join(format!("tutor/decks/{deck}.yaml"));
        let text = fs::read_to_string(file).unwrap();
        let saved = careerbrew_setup::value::yaml_read(&text).unwrap();
        saved["cards"].as_array().unwrap().clone()
    }
}

fn card<'a>(deck: &'a [Value], id: &str) -> &'a Value {
    deck.iter().find(|card| card["id"] == id).unwrap()
}

#[test]
fn a_saved_fix_updates_the_notion_card_and_leaves_the_check_queue() {
    let home = Home::new(true);
    home.run(&["import", "notion"]);
    let question = card(&home.deck("notion"), "notion-f1")["question"].clone();

    let reply = home.fix("notion-f1", FIX);

    assert_eq!(reply["message"], "Fixed and validated.", "{reply}");
    let deck = home.deck("notion");
    assert_eq!(deck.len(), 4, "a fix never adds a second card: {deck:?}");
    assert_eq!(card(&deck, "notion-f1")["answer"], FIX);
    assert_eq!(card(&deck, "notion-f1")["question"], question);
    assert_eq!(home.next()["card"]["id"], "notion-f2");
}

#[test]
fn a_saved_fix_survives_a_notion_import_and_keeps_the_schedule() {
    let home = Home::new(true);
    home.run(&["import", "notion"]);
    home.run(&["cards", "grade", "notion-f1", "good"]);
    home.fix("notion-f1", FIX);

    home.run(&["import", "notion"]);

    let deck = home.deck("notion");
    assert_eq!(deck.len(), 4, "{deck:?}");
    assert_eq!(card(&deck, "notion-f1")["answer"], FIX);
    let scheduled = fs::read_to_string(home.root().join("tutor/card-state.json")).unwrap();
    assert!(scheduled.contains("notion-f1"), "{scheduled}");
    let stats = home.run(&["cards", "stats"]);
    assert!(stats.contains("reviewed today 1 "), "{stats}");
    let state = fs::read_to_string(home.root().join("teach/state.json")).unwrap();
    let state: Value = serde_json::from_str(&state).unwrap();
    assert!(
        state["validated_cards"]
            .as_array()
            .unwrap()
            .contains(&json!("notion-f1")),
        "{state}"
    );
}

#[test]
fn a_new_notion_answer_replaces_a_stale_fix() {
    let home = Home::new(true);
    home.run(&["import", "notion"]);
    home.fix("notion-f1", FIX);
    let rows = home.root().join("imports/notion/flashcards.json");
    let mut cards: Value = serde_json::from_str(&fs::read_to_string(&rows).unwrap()).unwrap();
    cards[0]["answer"] = json!("Edited in Notion after the fix.");
    fs::write(&rows, cards.to_string()).unwrap();

    home.run(&["import", "notion"]);

    assert_eq!(
        card(&home.deck("notion"), "notion-f1")["answer"],
        "Edited in Notion after the fix."
    );
}

#[test]
fn a_saved_fix_updates_a_card_the_user_added() {
    let home = Home::new(true);
    home.run(&[
        "cards",
        "add",
        "What is a heap?",
        "A wrong answer.",
        "--tags",
        "cs",
    ]);
    let id = home.deck("mine")[0]["id"].as_str().unwrap().to_owned();
    let answer = "A tree where each parent beats its children.";

    home.fix(&id, answer);

    let mine = home.deck("mine");
    assert_eq!(mine.len(), 1, "{mine:?}");
    assert_eq!(mine[0]["id"], id);
    assert_eq!(mine[0]["answer"], answer);
}

// Intentional difference from the recorded importer (#3380).
#[test]
fn teach_fix_after_refresh_tracks_the_source_answer() {
    check_refresh_fix("What is FIFO?", false);
}

#[test]
fn teach_fix_survives_a_rewritten_question() {
    check_refresh_fix("What does FIFO mean?", false);
}

#[test]
fn teach_fix_between_import_and_reapply_survives() {
    check_refresh_fix("What is FIFO?", true);
}

fn refresh_home() -> Home {
    let home = Home::new(true);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(home.root()),
    );
    std::env::set_var("CAREERBREW_NATIVE_REPO", repo());
    std::env::set_var("CAREERBREW_PUBLIC_CARDS", home.0.path().join("empty"));
    home
}

fn fifo_source(home: &Home, answer: &str) {
    // Preserve the bundle size declared in the synthetic manifest.
    let path = home.root().join("imports/notion/flashcards.json");
    let mut cards: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    cards[0]["question"] = json!("What is FIFO?");
    cards[0]["answer"] = json!(answer);
    fs::write(&path, cards.to_string()).unwrap();
}

fn apply_private(home: &Home, item: Value) {
    use careerbrew_tutor::refresh::{run, Request};
    let plan = home.0.path().join("plan.yaml");
    fs::write(&plan, json!([item]).to_string()).unwrap();
    let (ok, report) = run(Request::Apply {
        plan: &plan,
        dry_run: false,
        keep: false,
    })
    .unwrap();
    assert!(ok, "{report}");
}

#[test]
fn keep_preserves_a_fix_after_a_legacy_rewrite() {
    check_independent_fix(true, "A", "F");
}

#[test]
fn keep_preserves_a_fix_to_a_changed_import() {
    check_independent_fix(false, "Z", "G");
}

fn check_independent_fix(legacy: bool, imported: &str, fixed: &str) {
    use careerbrew_tutor::refresh::{run, Request};
    let _guard = LIBRARY_ENV.lock().unwrap();
    let home = refresh_home();
    let id = "notion-f1";
    fifo_source(&home, "A");
    home.run(&["import", "notion"]);
    apply_private(
        &home,
        json!({"deck":"private","id":id,"action":"rewrite","answer":"B"}),
    );
    let ledger = home.root().join("tutor/card-refresh.json");
    if legacy {
        let mut decisions: Value = serde_json::from_slice(&fs::read(&ledger).unwrap()).unwrap();
        let row = decisions["cards"][id].as_object_mut().unwrap();
        for key in ["original_question", "original_answer", "topic"] {
            row.remove(key);
        }
        fs::write(&ledger, decisions.to_string()).unwrap();
    }
    fifo_source(&home, imported);
    home.run(&["import", "notion"]);
    assert_eq!(card(&home.deck("notion"), id)["answer"], imported);
    assert_eq!(home.fix(id, fixed)["message"], "Fixed and validated.");
    let overrides = home.root().join("tutor/card-overrides.json");
    let before = fs::read(&overrides).unwrap();
    apply_private(&home, json!({"deck":"private","id":id,"action":"keep"}));
    run(Request::Reapply { dry_run: false }).unwrap();
    assert_eq!(card(&home.deck("notion"), id)["answer"], fixed);
    assert_eq!(fs::read(overrides).unwrap(), before);
}

fn check_refresh_fix(question: &str, fix_after_import: bool) {
    use careerbrew_tutor::refresh::{run, Request};
    let _guard = LIBRARY_ENV.lock().unwrap();
    let home = refresh_home();
    fifo_source(&home, "A");
    let import = || home.run(&["import", "notion"]);
    import();
    let id = "notion-f1";
    home.run(&["cards", "grade", id, "good"]);
    let schedule = || fs::read(home.root().join("tutor/card-state.json")).unwrap();
    let before = schedule();
    apply_private(
        &home,
        json!({"deck":"private","action":"rewrite","id":id,"question":question,"answer":"B"}),
    );
    let answer = || card(&home.deck("notion"), id)["answer"].clone();
    assert_eq!(answer(), "B");
    if fix_after_import {
        import();
        assert_eq!(answer(), "A");
    }
    let fixed = "First in, first out.";
    assert_eq!(home.fix(id, fixed)["message"], "Fixed and validated.");
    for round in 0..2 {
        if !fix_after_import || round > 0 {
            import();
        }
        run(Request::Reapply { dry_run: false }).unwrap();
        assert_eq!(answer(), fixed);
        assert_eq!(card(&home.deck("notion"), id)["question"], question);
        assert_eq!(schedule(), before);
        if round == 0 && question != "What is FIFO?" {
            apply_private(&home, json!({"deck":"private","action":"keep","id":id}));
        }
    }
    // Even a source edit to the intermediate rewrite is a real edit.
    fifo_source(&home, "B");
    import();
    assert_eq!(answer(), "B");
    let saved: Value =
        serde_json::from_slice(&fs::read(home.root().join("tutor/card-overrides.json")).unwrap())
            .unwrap();
    assert!(saved.get(id).is_none());
    assert_eq!(schedule(), before);
}

#[test]
fn a_card_update_refuses_bad_input_and_the_fix_is_sealed() {
    let _guard = LIBRARY_ENV.lock().unwrap();
    let plain = Home::new(true);
    plain.run(&["import", "notion"]);
    // The library reads the data root from the environment.
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(plain.root()),
    );
    let blank = careerbrew_tutor::cards::update(plain.root(), "notion-f1", "   ").unwrap_err();
    assert!(blank.message.contains("answer"), "{}", blank.message);
    let unknown =
        careerbrew_tutor::cards::update(plain.root(), "notion-missing", "an answer").unwrap_err();
    assert_eq!(unknown.class, "KeyError");
    assert_eq!(unknown.message, "unknown card notion-missing");

    let sealed = Home::new(false);
    sealed.run(&["import", "notion"]);
    sealed.fix("notion-f1", "CANARY-FIX-8K answer");
    let raw = fs::read(sealed.root().join("tutor/card-overrides.json")).unwrap();
    let canary = b"CANARY-FIX-8K";
    assert!(!raw.windows(canary.len()).any(|part| part == canary));
}

#[test]
fn a_fix_over_damaged_overrides_writes_neither_file() {
    let home = Home::new(true);
    home.run(&["import", "notion"]);
    home.fix("notion-f1", FIX);
    let overrides = home.root().join("tutor/card-overrides.json");
    let damaged = format!("[{}]", fs::read_to_string(&overrides).unwrap());
    fs::write(&overrides, &damaged).unwrap();
    let deck = home.root().join("tutor/decks/notion.yaml");
    let before = fs::read(&deck).unwrap();
    let step = home.next();
    assert_eq!(step["card"]["id"], "notion-f2", "{step}");
    home.write("fix.txt", FIX);
    let file = home.root().join("fix.txt");
    let id = step["id"].as_str().unwrap();
    let out = Command::new(BIN)
        .args(["teach", "complete", id, "--seconds", "5", "--answer-file"])
        .arg(&file)
        .current_dir(repo())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home.root())
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.root()),
        )
        .env("CAREERBREW_KEY_FILE", home.key())
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_NOW", NOW)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();

    assert!(!out.status.success(), "{out:?}");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("card-overrides.json"), "{out:?}");
    assert_eq!(fs::read(&deck).unwrap(), before);
    assert_eq!(fs::read_to_string(&overrides).unwrap(), damaged);
}
