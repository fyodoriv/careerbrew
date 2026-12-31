//! Each case owns a fresh encrypted vault, key file and public deck.
//! Run the real refresh CLI and inspect its files through the Rust store.
use careerbrew_setup::value::{from_canon, to_canon};
use careerbrew_tutor::{digest, public};
use careerbrew_vault::{
    atomic::StoreError,
    canon::Canon,
    json_yaml::yaml_read,
    store::{KeyProvider, Store},
    synthetic::key_for_data,
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const HEAP: &str = "What is a heap?";
const LEDGER: &str = "tutor/card-refresh.json";
const MINE: &str = "tutor/decks/mine.yaml";
const NOTION: &str = "tutor/decks/notion.yaml";

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

fn rules() -> String {
    digest(include_str!("../../../prompts/card-rules.md"))[..8].to_owned()
}

fn explanation() -> String {
    public::SECTIONS
        .iter()
        .map(|s| format!("{s}\n{}", ["word"; 40].join(" ")))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn card(question: &str) -> Value {
    json!({
        "id": format!("kb-{}", public::qhash(question)), "question":question,
        "answer":"A tree where each parent is ordered before its children.",
        "topic":"computer science","tags":["heap"],"explanation":explanation(),"match":[],"prompt":"x"
    })
}

struct Case {
    home: tempfile::TempDir,
    root: PathBuf,
    public: PathBuf,
    key: PathBuf,
}

impl KeyProvider for Case {
    fn load_key(&self, create: bool) -> Result<String, StoreError> {
        key_for_data(&self.root, &self.key, create)
    }
}

impl Case {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("records");
        let public = home.path().join("cards");
        let key = home.path().join("keys/backup.key");
        fs::create_dir(&public).unwrap();
        fs::create_dir(&root).unwrap();
        Self {
            home,
            root,
            public,
            key,
        }
    }

    fn store(&self) -> Store<'_> {
        Store::new(&self.root, true, self)
    }

    fn command(&self) -> Command {
        // `scripts/check.sh` builds it beside this crate's programs before these tests.
        let program =
            Path::new(env!("CARGO_BIN_EXE_card-refresh")).with_file_name("careerbrew-native");
        let mut cmd = self.configured(program);
        cmd.env("CAREERBREW_NATIVE_PYTHON", "off");
        cmd
    }

    fn native(&self) -> Command {
        self.configured(PathBuf::from(env!("CARGO_BIN_EXE_card-refresh")))
    }

    fn configured(&self, program: PathBuf) -> Command {
        let home = self.home.path();
        let mut cmd = Command::new(program);
        cmd.current_dir(repo())
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", home)
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&self.root),
            )
            .env("CAREERBREW_PUBLIC_CARDS", &self.public)
            .env("CAREERBREW_KEY_FILE", &self.key)
            .env("CAREERBREW_PAIR_KEY_FILE", home.join("keys/pair.key"))
            .env("CAREERBREW_BACKUP_DIRS", home.join("backups"))
            .env("CAREERBREW_CLIENT_HOME", home)
            .env("CAREERBREW_ENCRYPT", "on")
            .env("CAREERBREW_LLM", "off")
            .env("CAREERBREW_NOTIFY", "off")
            .env("CAREERBREW_EXTRA_KNOWLEDGE", "0")
            .env("CAREERBREW_TEST_OWNER", "1")
            .env("CAREERBREW_POSTHOG_KEY", "")
            .env("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9")
            .env("DO_NOT_TRACK", "1");
        cmd
    }

    fn cb(&self, args: &[&str]) -> String {
        run(self.command().args(args), 0)
    }

    fn refresh(&self, args: &[&str], status: i32) -> String {
        run(self.native().args(args), status)
    }

    fn plan(&self, items: Value, dry: bool, status: i32) -> String {
        let path = self.home.path().join("plan.yaml");
        fs::write(&path, items.to_string()).unwrap();
        let mut cmd = self.native();
        cmd.arg("apply").arg(&path);
        if dry {
            cmd.args(["--dry-run", "--keep"]);
        }
        let text = run(&mut cmd, status);
        assert_eq!(path.exists(), dry || status != 0);
        text
    }

    fn apply(&self, items: Value) -> String {
        self.plan(items, false, 0)
    }

    fn public_file(&self) -> PathBuf {
        self.public.join("computer-science.yaml")
    }

    fn seed(&self, rows: &[Value]) {
        fs::write(self.public_file(), json!({"cards":rows}).to_string()).unwrap();
    }

    fn deck(&self, name: &str) -> Value {
        let file = self.public.join(format!("{name}.yaml"));
        from_canon(&yaml_read(&fs::read_to_string(file).unwrap()).unwrap())["cards"].take()
    }

    fn records(&self, relative: &str) -> Value {
        let path = self.root.join(relative);
        let value = if relative.ends_with(".yaml") {
            self.store().read_yaml(&path, Canon::Null, false)
        } else {
            self.store().read_json(&path, Canon::Null, false)
        }
        .unwrap();
        from_canon(&value)
    }

    fn seed_private(&self, relative: &str, rows: &Value) {
        self.store()
            .write_yaml(&self.root.join(relative), &to_canon(&json!({"cards":rows})))
            .unwrap();
    }

    fn add(&self, q: &str, a: &str, tag: &str) -> String {
        self.cb(&["cards", "add", q, a, "--tags", tag]);
        let deck = self.records(MINE);
        let row = deck["cards"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["question"] == q)
            .unwrap();
        let id = row["id"].as_str().unwrap();
        assert!(id.starts_with("mine-"));
        id.to_owned()
    }
}

fn run(cmd: &mut Command, code: i32) -> String {
    let out = cmd.output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn stamping_completes_review_without_printing_content() {
    let c = Case::new();
    let a = card(HEAP);
    let b = card("What is a trie?");
    c.seed(&[a.clone(), b.clone()]);
    let id = c.add(
        "Tell me about a time you led a launch?",
        "Synthetic launch story cue.",
        "behavioural",
    );
    assert!(c.refresh(&["check"], 1).contains("2 need review"));
    c.apply(json!([
        {"deck":"public","action":"keep","id":a["id"]},
        {"deck":"public","action":"keep","id":b["id"]},
        {"deck":"private","action":"keep","id":id}
    ]));
    let out = c.refresh(&["check"], 0);
    assert!(out.contains("0 change(s) needed"));
    assert!(!out.contains("heap") && !out.contains("launch"));
}

#[test]
fn hard_rule_refusals_write_nothing_and_inline_code_passes() {
    let c = Case::new();
    let a = card(HEAP);
    c.seed(std::slice::from_ref(&a));
    let before = fs::read(c.public_file()).unwrap();
    for (rule, field, value) in [
        ("H1-question", "question", "Explain a heap.".to_owned()),
        ("H2-long-answer", "answer", ["word"; 61].join(" ")),
        ("H3-enumeration", "answer", "- a\n- b\n- c\n- d".to_owned()),
        (
            "H5-markup",
            "answer",
            "Use a <br> tag for this answer.".to_owned(),
        ),
    ] {
        let mut item = json!({"deck":"public","action":"rewrite","id":a["id"]});
        item[field] = json!(value);
        assert!(c.plan(json!([item]), false, 1).contains(rule), "{rule}");
        assert_eq!(fs::read(c.public_file()).unwrap(), before);
        assert!(!c.root.join(LEDGER).exists());
    }
    c.apply(json!([{"deck":"private","action":"add","question":"What does `<link rel=preload>` do?","answer":"It fetches `<link>` targets early."}]));
}

#[test]
fn merging_keeps_both_sets_of_matches() {
    let c = Case::new();
    let mut a = card(HEAP);
    let mut b = card("What is a binary heap?");
    a["match"] = json!(["aaa"]);
    b["match"] = json!(["bbb"]);
    c.seed(&[a.clone(), b.clone()]);
    let out = c.apply(json!([
        {"deck":"public","action":"merge","id":b["id"],"into":a["id"]},
        {"deck":"public","action":"keep","id":a["id"]}
    ]));
    assert!(out.starts_with("public keep 1, public merge 1;"));
    let cards = c.deck("computer-science");
    assert_eq!(cards.as_array().unwrap().len(), 1);
    assert_eq!(cards[0]["id"], a["id"]);
    // The joined links are private: the public file holds none.
    assert_eq!(cards[0].get("match"), None);
    let links = c.records("tutor/public-links.json");
    assert_eq!(links[a["id"].as_str().unwrap()], json!(["aaa", "bbb"]));
    assert_eq!(cards[0]["refreshed"], rules());
}

#[test]
fn rewrite_preserves_scheduled_history_and_delete_counts_it() {
    let c = Case::new();
    let id = c.add(
        "What is CAP?",
        "Synthetic answer about consistency and availability.",
        "system design",
    );
    c.cb(&["cards", "grade", &id, "good"]);
    let path = "tutor/card-state.json";
    let before = c.records(path);
    assert!(before.get(&id).is_some());
    let question = "What does the CAP theorem say?";
    let out = c.apply(json!([{"deck":"private","action":"rewrite","id":id,"question":question}]));
    assert!(out.contains("removed cards with review history 0"));
    assert_eq!(c.records(path), before);
    let mine = c.records(MINE);
    assert_eq!(mine["cards"][0]["id"], id);
    assert_eq!(mine["cards"][0]["question"], question);
    let out = c.apply(json!([{"deck":"private","action":"delete","id":id}]));
    assert!(out.contains("removed cards with review history 1"));
}

#[test]
fn personal_copy_is_exempt_from_duplicate_check() {
    let c = Case::new();
    let q = "Tell me about a time you disagreed with a colleague?";
    let mut a = card(q);
    a["topic"] = json!("behavioural");
    a["refreshed"] = json!(rules());
    c.seed(&[a]);
    let id = c.add(q, "Synthetic disagreement story cue.", "behavioural");
    let out = c.refresh(&["check", "--list"], 1);
    assert!(out
        .lines()
        .any(|s| s == format!("  {id}  not-reviewed H4-repeats-public")));
    c.apply(json!([{"deck":"private","action":"keep","id":id,"personal":true}]));
    assert!(c.refresh(&["check"], 0).contains("0 change(s) needed"));
}

#[test]
fn reimport_restores_deleted_and_rewritten_decisions() {
    let c = Case::new();
    let rows = json!([
        {"id":"notion-1","question":HEAP,"answer":"Synthetic."},
        {"id":"notion-2","question":"Old question?","answer":"Synthetic."}
    ]);
    c.seed_private(NOTION, &rows);
    c.apply(json!([
        {"deck":"private","action":"delete","id":"notion-1"},
        {"deck":"private","action":"rewrite","id":"notion-2","question":"New question?","personal":true}
    ]));
    c.seed_private(NOTION, &rows);
    let before = fs::read(c.root.join(NOTION)).unwrap();
    let needed = c.refresh(&["check", "--list"], 1);
    assert_eq!(
        needed
            .lines()
            .filter(|s| s.starts_with("  "))
            .collect::<Vec<_>>(),
        [
            "  notion-1  drift-removed-card-is-back",
            "  notion-2  drift-rewrite-lost"
        ]
    );
    assert_eq!(
        c.refresh(&["reapply", "--dry-run"], 0).trim(),
        "dry run: private cards removed again 1, rewritten again 1"
    );
    assert_eq!(fs::read(c.root.join(NOTION)).unwrap(), before);
    assert_eq!(c.refresh(&["check", "--list"], 1), needed);
    let ledger = fs::read(c.root.join(LEDGER)).unwrap();
    let expected = "private cards removed again 1, rewritten again 1\n";
    let imported = fs::read(c.root.join(NOTION)).unwrap();
    assert_eq!(
        run(c.native().args(["reapply", "--dry-run"]), 0),
        format!("dry run: {expected}"),
    );
    assert_eq!(fs::read(c.root.join(NOTION)).unwrap(), imported);
    assert_eq!(run(c.native().arg("reapply"), 0), expected);
    assert_eq!(
        c.records(NOTION)["cards"],
        json!([
            {"id":"notion-2", "question":"New question?", "answer":"Synthetic.", "tags":[], "topic":"general"}
        ])
    );
    let bytes = c
        .store()
        .read_text(&c.root.join(NOTION), None, false)
        .unwrap()
        .unwrap();
    assert_eq!(bytes, "cards:\n- id: notion-2\n  question: New question?\n  answer: Synthetic.\n  topic: general\n  tags: []\n");
    let sealed = fs::read(c.root.join(NOTION)).unwrap();
    assert!(sealed.starts_with(careerbrew_vault::MAGIC));
    assert_eq!(
        run(c.native().arg("reapply"), 0).trim(),
        "private cards removed again 0, rewritten again 0"
    );
    assert_eq!(fs::read(c.root.join(NOTION)).unwrap(), sealed);
    assert_eq!(fs::read(c.root.join(LEDGER)).unwrap(), ledger);
    assert!(c.refresh(&["check"], 0).contains("0 change(s) needed"));
    let deck = c.records(NOTION);
    assert_eq!(deck["cards"].as_array().unwrap().len(), 1);
    assert_eq!(deck["cards"][0]["question"], "New question?");
}

#[test]
fn ledger_contains_the_cue_only_after_decryption() {
    let c = Case::new();
    let marker = "CANARY-STORY-9Z";
    let id = c.add(
        "Tell me about a CANARY-STORY-9Z time?",
        "Synthetic.",
        "behavioural",
    );
    c.apply(json!([{"deck":"private","action":"rewrite","id":id,"answer":format!("{marker} cue."),"personal":true}]));
    let raw = fs::read(c.root.join(LEDGER)).unwrap();
    assert!(raw.starts_with(careerbrew_vault::MAGIC));
    assert!(!raw.windows(marker.len()).any(|w| w == marker.as_bytes()));
    assert_eq!(
        c.records(LEDGER)["cards"][&id]["answer"],
        format!("{marker} cue.")
    );
}

#[test]
fn new_public_card_requires_explanation_and_current_prompt() {
    let c = Case::new();
    c.seed(&[card(HEAP)]);
    let question = "When do you use union-find?";
    let mut add = json!({"deck":"public","action":"add","question":question,
        "answer":"To track connected groups as edges arrive.","topic":"leetcode","tags":["graphs"]});
    assert!(c.plan(json!([add]), false, 1).contains("explanation"));
    add["explanation"] = json!(explanation());
    c.apply(json!([add]));
    let added = &c.deck("leetcode")[0];
    assert_eq!(added["question"], question);
    assert_eq!(added["id"], format!("kb-{}", public::qhash(question)));
    assert_eq!(added["explainer"], public::prompt_version(repo()).unwrap());
}

#[test]
fn committed_public_cards_meet_the_current_rules() {
    let c = Case::new();
    let deck = repo().join("knowledge/cards");
    assert!(deck.is_dir());
    let out = run(
        c.native().env("CAREERBREW_PUBLIC_CARDS", deck).arg("check"),
        0,
    );
    assert!(!out.contains("public: 0 card(s)"));
    assert!(out.contains("0 change(s) needed"));
}

#[test]
fn us_125() {
    let c = Case::new();
    c.cb(&["init"]);
    let a = card(HEAP);
    let mut b = card("What is a binary heap");
    b["answer"] = json!("A heap stored in an array.");
    c.seed(&[a.clone(), b.clone()]);
    let copy = c.add(HEAP, "My raw copy of the heap answer.", "computer science");
    let mine = c.add(
        "Tell me about a time you led a launch?",
        "CANARY-STORY-125 launch cue.",
        "behavioural",
    );

    let out = c.refresh(&["check"], 1);
    for part in [
        "public: 2 card(s), 2 need review",
        "H1-question 1",
        "H4-repeats-public 1",
        "change(s) needed",
    ] {
        assert!(out.contains(part), "{part}");
    }
    assert!(!out.contains("CANARY-STORY-125") && !out.contains("binary heap"));
    let plan = json!([
        {"deck":"public","action":"merge","id":b["id"],"into":a["id"]},
        {"deck":"public","action":"keep","id":a["id"]},
        {"deck":"private","action":"delete","id":copy},
        {"deck":"private","action":"keep","id":mine,"personal":true}
    ]);
    let before = fs::read(c.root.join(MINE)).unwrap();
    let original = fs::read(c.public_file()).unwrap();
    let dry = c.plan(plan.clone(), true, 0);
    assert!(
        dry.contains("dry run: private delete 1, private keep 1, public keep 1, public merge 1")
    );
    assert!(dry.contains("nothing written"));
    assert_eq!(fs::read(c.root.join(MINE)).unwrap(), before);
    assert_eq!(fs::read(c.public_file()).unwrap(), original);
    assert!(!c.root.join(LEDGER).exists());
    assert_eq!(c.refresh(&["check"], 1), out);

    assert!(c
        .apply(plan)
        .contains("public deck 1 card(s), private decks 1 card(s)"));
    assert!(c.refresh(&["check"], 0).contains("0 change(s) needed"));
    assert!(c.cb(&["cards", "stats"]).contains("cards 2 "));
    let raw = fs::read(c.root.join(LEDGER)).unwrap();
    assert!(raw.starts_with(careerbrew_vault::MAGIC));
    assert!(!String::from_utf8_lossy(&raw).contains("CANARY-STORY-125"));

    // Simulate an import bringing back a card with a saved deletion.
    let mut rows = c.records(MINE)["cards"].take();
    rows.as_array_mut()
        .unwrap()
        .push(json!({"id":"mine-back","question":HEAP,"answer":"Back again."}));
    c.seed_private(MINE, &rows);
    let mut ledger = c.records(LEDGER);
    ledger["cards"]["mine-back"] = json!({"action":"delete","rules":ledger["rules"]});
    c.store()
        .write_json(&c.root.join(LEDGER), &to_canon(&ledger))
        .unwrap();
    assert!(c
        .refresh(&["check"], 1)
        .contains("drift-removed-card-is-back 1"));
    assert!(c
        .refresh(&["reapply"], 0)
        .contains("private cards removed again 1"));
    assert!(c.refresh(&["check"], 0).contains("0 change(s) needed"));
    println!("US-125 ok");
}

#[test]
fn ordered_exports_and_rule_counts_match_the_review_script() {
    let c = Case::new();
    c.seed(&[card(HEAP)]);
    let rows = json!([
        {"id":"zeta", "question":"Zulu cue?", "answer":"No answer written yet", "topic":"study"},
        {"id":"alpha", "question":"Alpha cue?", "answer":"Use `<code>`.", "topic":"study", "tags":["cue"]},
        {"id":"copy", "question":HEAP, "answer":"https://example.com", "topic":"other"},
        {"id":"duplicate", "question":"What IS a heap?", "answer":"x ".repeat(61), "topic":"other"},
        {"id":"list", "question":"Missing mark", "answer":"- 1\n- 2\n- 3\n- 4\n<b>Five</b>", "topic":"other"}
    ]);
    c.seed_private(MINE, &rows);
    let before = fs::read(c.root.join(MINE)).unwrap();
    let counts = c.refresh(&["check", "--list"], 1);
    assert!(!counts.contains("Zulu cue"));
    for reason in [
        "H1-question",
        "H2-long-answer",
        "H3-enumeration",
        "H4-repeats-public",
        "H4-duplicate",
        "H5-markup",
    ] {
        assert!(counts.contains(reason), "{reason}");
    }
    assert!(counts.contains("waiting for your own answer: 1"));
    let export = c.refresh(
        &["export", "--deck", "private", "--topic", "study", "--needs"],
        0,
    );
    assert!(export.find("Alpha cue").unwrap() < export.find("Zulu cue").unwrap());
    assert!(!export.contains(HEAP));
    c.refresh(&["export", "--deck", "public", "--explanations"], 0);
    assert_eq!(fs::read(c.root.join(MINE)).unwrap(), before);
}

#[test]
fn a_review_never_creates_a_key_for_a_linked_deck() {
    let c = Case::new();
    c.seed_private(MINE, &json!([card(HEAP)]));
    let linked = c.home.path().join("sealed.yaml");
    fs::rename(c.root.join(MINE), &linked).unwrap();
    std::os::unix::fs::symlink(&linked, c.root.join(MINE)).unwrap();
    fs::remove_file(&c.key).unwrap();
    let output = c.native().arg("check").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(!c.key.exists());
}

#[test]
fn reapply_checks_all_destinations_before_changing_the_first_deck() {
    let c = Case::new();
    let rows = json!([{"id":"fixture", "question":"How?", "answer":"Original cue."}]);
    c.seed_private(MINE, &rows);
    c.apply(json!([{"deck":"private", "action":"delete", "id":"fixture"}]));
    c.seed_private(MINE, &rows);
    let before = fs::read(c.root.join(MINE)).unwrap();
    let target = c.home.path().join("linked.yaml");
    fs::write(&target, &before).unwrap();
    std::os::unix::fs::symlink(&target, c.root.join(NOTION)).unwrap();
    run(c.native().arg("reapply"), 2);
    assert_eq!(fs::read(c.root.join(MINE)).unwrap(), before);
    assert_eq!(fs::read(&target).unwrap(), before);
    assert!(c.root.join(NOTION).is_symlink());
}

#[test]
fn a_restore_cannot_drop_an_unrelated_unfinished_card() {
    let c = Case::new();
    c.seed_private(
        MINE,
        &json!([{"id":"one", "question":"How?", "answer":"Cue."}]),
    );
    c.apply(json!([{"deck":"private", "action":"delete", "id":"one"}]));
    c.seed_private(
        MINE,
        &json!([
            {"id":"one", "question":"How?", "answer":"Cue."},
            {"id":"two", "question":"Why?", "answer":""}
        ]),
    );
    let before = fs::read(c.root.join(MINE)).unwrap();
    run(c.native().arg("reapply"), 2);
    assert_eq!(fs::read(c.root.join(MINE)).unwrap(), before);
}

#[test]
fn an_application_name_or_private_term_stops_the_whole_plan() {
    let c = Case::new();
    let current = card(HEAP);
    c.seed(std::slice::from_ref(&current));
    let before = fs::read(c.public_file()).unwrap();
    let term = ["fixture", "joined", "term"].join("");
    let name = ["Synthetic", "Applicant"].join("");
    c.store()
        .write_yaml(
            &c.root.join("profile.yaml"),
            &to_canon(&json!({"name":term})),
        )
        .unwrap();
    c.store()
        .write_text(
            &c.root.join("jobs/applications.jsonl"),
            &json!({"company":format!("{name}, Ltd.")}).to_string(),
        )
        .unwrap();
    for token in [&name, &term] {
        let output = c.plan(json!([
            {"deck":"private","action":"add","question":"One?","answer":"First."},
            {"deck":"public","action":"rewrite","id":current["id"],"question":format!("How would you handle {token} today?")}
        ]),false,1);
        assert!(!output.contains(token));
        assert!(output.contains("nothing written"));
        assert_eq!(fs::read(c.public_file()).unwrap(), before);
        assert!(!c.root.join(LEDGER).exists());
        assert!(!c.root.join(MINE).exists());
    }
    let output = c.plan(
        json!([
            {"deck":"public","action":"rewrite","id":current["id"],"topic":term}
        ]),
        false,
        1,
    );
    assert!(!output.contains(&term));
    assert!(output.contains("personal data"));
    assert_eq!(fs::read(c.public_file()).unwrap(), before);
    assert_eq!(fs::read_dir(&c.public).unwrap().count(), 1);
    assert!(!c.root.join(LEDGER).exists());
}

#[test]
fn sealed_plans_keep_the_reviewed_target_and_private_tags() {
    let c = Case::new();
    let plan = c.root.join("review.yaml");
    let rows = json!([
        {"deck":"private","action":"add","question":"Where?","answer":"Here.","tags":["A","B","C","D","E","F"]},
        {"deck":"private","action":"add","question":"When?","answer":"Now."}
    ]);
    c.store().write_yaml(&plan, &to_canon(&rows)).unwrap();
    let original = fs::read(&plan).unwrap();
    run(c.native().arg("apply").arg(&plan).arg("--keep"), 0);
    assert_eq!(fs::read(&plan).unwrap(), original);
    let cards = c.records(MINE);
    let first = &cards["cards"][0];
    assert_eq!(first["tags"], json!(["a", "b", "c", "d", "e"]));
    let id = first["id"].as_str().unwrap();
    let into = &cards["cards"][1]["id"];
    c.apply(json!([{"action":"merge","deck":"private","id":id,"into":into}]));
    assert_eq!(c.records(LEDGER)["cards"][id]["into"], *into);
    assert_eq!(c.records(MINE)["cards"], json!([cards["cards"][1]]));
}

#[test]
fn a_private_plan_preserves_other_files_and_an_empty_home_is_refused() {
    let c = Case::new();
    c.seed(&[card(HEAP)]);
    let public = fs::read(c.public_file()).unwrap();
    c.seed_private(
        NOTION,
        &json!([{"id":"unrelated","question":"Why?", "answer":"Because."}]),
    );
    let other = fs::read(c.root.join(NOTION)).unwrap();
    let plan = json!([{"deck":"private","action":"add","question":"When?", "answer":"Today."}]);
    let path = c.home.path().join("plan.yaml");
    fs::write(&path, plan.to_string()).unwrap();
    run(
        c.native()
            .env("CAREERBREW_HOME", "")
            .arg("apply")
            .arg(&path),
        2,
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), plan.to_string());
    c.apply(plan);
    assert_eq!(fs::read(c.public_file()).unwrap(), public);
    assert_eq!(fs::read(c.root.join(NOTION)).unwrap(), other);
    let id = &c.records(MINE)["cards"][0]["id"];
    let before = fs::read(c.root.join(MINE)).unwrap();
    let reject = c.plan(
        json!([{"deck":"private","action":"rewrite","id":id,"answer":""}]),
        false,
        1,
    );
    assert!(reject.contains("missing answer"));
    assert_eq!(fs::read(c.root.join(MINE)).unwrap(), before);
}

#[test]
fn a_bad_public_merge_and_an_invalid_deck_leave_every_card_in_place() {
    let c = Case::new();
    let a = card(HEAP);
    c.seed(std::slice::from_ref(&a));
    let before = fs::read(c.public_file()).unwrap();
    let text = c.plan(
        json!([
            {"deck":"public","action":"merge","id":a["id"],"into":a["id"]},
            {"deck":"bad","action":"delete","id":a["id"]},
        ]),
        false,
        1,
    );
    assert!(text.contains("2 plan item(s) refused; nothing written"));
    assert_eq!(fs::read(c.public_file()).unwrap(), before);
    assert!(!c.root.join(LEDGER).exists());
    c.apply(json!([{"deck":"public","action":"delete","id":a["id"]}]));
    assert!(!c.public_file().exists());
}

#[test]
fn reapply_preserves_distinct_deck_files_with_the_same_slug() {
    let c = Case::new();
    let other = "tutor/decks/Mine.yaml";
    c.seed_private(
        MINE,
        &json!([{"id":"first","question":"One?","answer":"First."}]),
    );
    // On case-insensitive filesystems there cannot be two such files.
    if c.root.join(other).exists() {
        return;
    }
    c.seed_private(
        other,
        &json!([{"id":"second","question":"Two?","answer":"Second."}]),
    );
    c.store()
        .write_json(
            &c.root.join(LEDGER),
            &to_canon(&json!({"cards":{"second":{"action":"rewrite","answer":"New text."}}})),
        )
        .unwrap();
    let before = [MINE, other].map(|f| fs::read(c.root.join(f)).unwrap());
    run(c.native().arg("reapply"), 2);
    assert_eq!(
        before,
        [MINE, other].map(|f| fs::read(c.root.join(f)).unwrap())
    );
}

#[test]
fn reapply_writes_numeric_answers_as_text_in_python_field_order() {
    let c = Case::new();
    let rows = json!([{"id":"one","question":"How many?","answer":"Old."}]);
    c.seed_private(MINE, &rows);
    c.store()
        .write_json(
            &c.root.join(LEDGER),
            &to_canon(&json!({"cards":{"one":{"action":"rewrite","answer":42}}})),
        )
        .unwrap();
    let bytes = || {
        c.store()
            .read_text(&c.root.join(MINE), None, false)
            .unwrap()
            .unwrap()
            .into_bytes()
    };
    let want =
        b"cards:\n- id: one\n  question: How many?\n  answer: '42'\n  topic: general\n  tags: []\n";
    run(c.native().arg("reapply"), 0);
    assert_eq!(bytes(), want);
    assert_eq!(c.records(MINE)["cards"][0]["answer"], "42");
}

#[test]
fn check_compares_the_reviewed_answer_as_text() {
    let c = Case::new();
    c.seed_private(
        MINE,
        &json!([{"id":"one","question":"How many?","answer":"42"}]),
    );
    c.store()
        .write_json(
            &c.root.join(LEDGER),
            &to_canon(&json!({
                "cards":{"one":{"action":"rewrite","rules":rules(),"answer":42}}
            })),
        )
        .unwrap();
    let report = c.refresh(&["check", "--list"], 0);
    assert!(report.contains("0 change(s) needed"));
    c.seed_private(
        MINE,
        &json!([{"id":"one","question":"How many?","answer":"43"}]),
    );
    assert!(c
        .refresh(&["check", "--list"], 1)
        .contains("drift-rewrite-lost"));
}

#[test]
fn check_help_needs_no_home() {
    let c = Case::new();
    let help = run(
        c.native()
            .env_remove("CAREERBREW_HOME")
            .args(["check", "--help"]),
        0,
    );
    assert!(help.contains("usage:") && help.contains("check") && help.contains("--list"));
}

#[test]
fn a_numeric_review_decision_round_trips_through_the_plan_writer() {
    let c = Case::new();
    c.seed_private(
        MINE,
        &json!([{"id":"one","question":"How many?","answer":"Old."}]),
    );
    c.apply(json!([{"deck":"private","action":"rewrite","id":"one","answer":42}]));
    assert_eq!(c.records(LEDGER)["cards"]["one"]["answer"], 42);
    assert_eq!(c.records(MINE)["cards"][0]["answer"], "42");
    assert!(c.refresh(&["check"], 0).contains("0 change(s) needed"));
}

#[test]
fn apply_help_needs_neither_a_plan_nor_a_home() {
    let c = Case::new();
    for flag in ["-h", "--help"] {
        let help = run(
            c.native()
                .env_remove("CAREERBREW_HOME")
                .args(["apply", flag]),
            0,
        );
        for option in ["usage:", "apply", "plan", "--dry-run", "--keep"] {
            assert!(help.contains(option), "{help}");
        }
    }
    assert!(!c.key.exists());
}

#[test]
fn apply_refuses_a_public_link_before_writing_either_deck() {
    let c = Case::new();
    let a = card(HEAP);
    c.seed(std::slice::from_ref(&a));
    let other = c.home.path().join("other-checkout");
    fs::create_dir(&other).unwrap();
    let target = other.join("computer-science.yaml");
    fs::rename(c.public_file(), &target).unwrap();
    let original = fs::read(&target).unwrap();
    std::os::unix::fs::symlink(&target, c.public_file()).unwrap();
    let plan = json!([
        {"deck":"private","action":"add","question":"What day?","answer":"Today."},
        {"deck":"public","action":"keep","id":a["id"]}
    ]);
    assert!(c.plan(plan, false, 2).is_empty());
    assert!(c.public_file().is_symlink());
    assert_eq!(fs::read(target).unwrap(), original);
    assert!(!c.key.exists());
    assert!(!c.root.join(MINE).exists());
    assert!(!c.root.join(LEDGER).exists());
}

#[test]
fn apply_keeps_boolean_decisions_and_saves_python_text_in_the_deck() {
    for (yaml, value, answer) in [
        ("yes", true, "True"),
        ("true", true, "True"),
        ("false", false, "False"),
    ] {
        let c = Case::new();
        let old = json!([{"id":"one","question":"Is it ready?","answer":"Old."}]);
        c.seed_private(MINE, &old);
        let path = c.home.path().join("plan.yaml");
        fs::write(
            &path,
            format!("- deck: private\n  action: rewrite\n  id: one\n  answer: {yaml}\n"),
        )
        .unwrap();
        run(c.native().arg("apply").arg(&path), 0);
        assert!(!path.exists());
        assert_eq!(c.records(LEDGER)["cards"]["one"]["answer"], value);
        assert_eq!(c.records(MINE)["cards"][0]["answer"], answer);
        assert!(c.refresh(&["check"], 0).contains("0 change(s) needed"));
        c.seed_private(MINE, &old);
        c.refresh(&["reapply"], 0);
        assert_eq!(c.records(MINE)["cards"][0]["answer"], answer);
    }
}

#[test]
fn refresh_adds_a_distinct_tree_beside_a_saved_plus_tree() {
    let c = Case::new();
    let plus = card("What is a B+ tree?");
    c.seed(std::slice::from_ref(&plus));
    c.apply(
        json!([{"deck":"public","action":"add","question":"What is a B tree?",
        "answer":"A balanced search tree with multiple children.","topic":"computer science",
        "explanation":explanation()}]),
    );
    let deck = c.deck("computer-science");
    let rows = deck.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0]["id"], rows[1]["id"]);
    assert!(rows
        .iter()
        .any(|row| row["question"] == plus["question"] && row["id"] == plus["id"]));
}

#[test]
fn refresh_names_the_question_holding_an_unrelated_id_and_the_next_step() {
    let c = Case::new();
    let mut old = card("What is a B+ tree?");
    let q = "How do heaps work?";
    old["id"] = json!(format!("kb-{}", public::qhash(q)));
    c.seed(&[old]);
    let error = c.plan(
        json!([{"deck":"public","action":"add","question":q}]),
        false,
        1,
    );
    assert!(
        error.contains("What is a B+ tree?") && error.contains("rewrite"),
        "{error}"
    );
}

// Intentional difference from the recorded behavior (#3380).
#[test]
fn keeping_an_approved_rewrite_retains_its_restore_decision() {
    let c = Case::new();
    let rows = json!([{"id":"notion-1","question":"What is FIFO?","answer":"Old.","topic":"general","tags":[]}]);
    c.seed_private(NOTION, &rows);
    c.cb(&["cards", "grade", "notion-1", "good"]);
    let schedule = c.records("tutor/card-state.json");
    assert!(schedule.get("notion-1").is_some());
    c.apply(json!([{"deck":"private","action":"rewrite","id":"notion-1","answer":"First in, first out."}]));
    let approved = c.records(NOTION);
    assert_eq!(approved["cards"][0]["answer"], "First in, first out.");
    c.apply(json!([{"deck":"private","action":"keep","id":"notion-1"}]));
    c.seed_private(NOTION, &rows);
    assert_eq!(
        c.refresh(&["reapply"], 0).trim(),
        "private cards removed again 0, rewritten again 1"
    );
    assert_eq!(c.records(NOTION), approved);
    assert_eq!(c.records("tutor/card-state.json"), schedule);
    assert_eq!(c.records(LEDGER)["cards"]["notion-1"]["rules"], rules());
}

// Intentional difference from the recorded behavior (#3380).
#[test]
fn a_topic_only_rewrite_reports_drift_and_restores_without_tags() {
    let c = Case::new();
    let rows = json!([{"id":"notion-1","question":"What is FIFO?","answer":"Old.","topic":"general","tags":[]}]);
    c.seed_private(NOTION, &rows);
    c.apply(json!([{"deck":"private","action":"rewrite","id":"notion-1","topic":"trees"}]));
    let approved = c.records(NOTION);
    assert_eq!(approved["cards"][0]["topic"], "trees");
    c.refresh(&["check"], 0);
    c.seed_private(NOTION, &rows);
    let snapshot = || [NOTION, LEDGER].map(|f| fs::read(c.root.join(f)).unwrap());
    let before = snapshot();
    assert!(before
        .iter()
        .all(|b| b.starts_with(careerbrew_vault::MAGIC)));
    assert!(c
        .refresh(&["check", "--list"], 1)
        .contains("notion-1  drift-rewrite-lost"));
    let expected = "private cards removed again 0, rewritten again 1";
    assert_eq!(
        c.refresh(&["reapply", "--dry-run"], 0).trim(),
        format!("dry run: {expected}")
    );
    assert_eq!(snapshot(), before);
    assert_eq!(c.refresh(&["reapply"], 0).trim(), expected);
    assert_eq!(c.records(NOTION), approved);
    let after = snapshot();
    assert!(after[0].starts_with(careerbrew_vault::MAGIC));
    assert_eq!(after[1], before[1]);
    c.refresh(&["check"], 0);
}

#[test]
fn legacy_rewrite_without_topic_and_override_without_original_still_load() {
    let c = Case::new();
    let q = "What is FIFO?";
    c.seed_private(
        NOTION,
        &json!([{"id":"one","question":q,"answer":"Imported.","topic":"queues","tags":[]}]),
    );
    for (path, value) in [
        (
            LEDGER,
            json!({"cards":{"one":{"action":"rewrite","question":q,"answer":"Old.","rules":rules()}}}),
        ),
        (
            "tutor/card-overrides.json",
            json!({"one":{"question":q,"previous":"Old.","answer":"First in, first out."}}),
        ),
    ] {
        c.store()
            .write_json(&c.root.join(path), &to_canon(&value))
            .unwrap();
    }
    c.refresh(&["reapply"], 0);
    let restored = &c.records(NOTION)["cards"][0];
    assert_eq!(restored["answer"], "First in, first out.");
    assert_eq!(restored["topic"], "queues");
}

#[test]
fn keeping_a_changed_import_retires_the_old_rewrite() {
    let c = Case::new();
    let import =
        |answer: &str| {
            c.seed_private(NOTION,&json!([
        {"id":"one","question":"What is FIFO?","answer":answer,"topic":"general","tags":[]}
    ]))
        };
    import("A");
    c.apply(json!([{"deck":"private","action":"rewrite","id":"one","answer":"B"}]));
    import("Z");
    c.apply(json!([{"deck":"private","action":"keep","id":"one"}]));
    c.refresh(&["check"], 0);
    c.refresh(&["reapply"], 0);
    assert_eq!(c.records(NOTION)["cards"][0]["answer"], "Z");
    assert_eq!(c.records(LEDGER)["cards"]["one"]["action"], "keep");
}
