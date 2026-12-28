//! Public card files hold nothing from a private card (#3).
//! One test: this test process owns one synthetic vault.

use careerbrew_tutor::{cards, public};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;

const PRIVATE: &str = "Which synthetic heap does the orchard use?";
const SHARED: &str = "What is a binary heap?";
const OTHER: &str = "What is a trie?";

fn git(dir: &Path, args: &[&str]) {
    let done = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
}

fn ids(root: &Path, dir: &Path) -> Vec<String> {
    cards::ordered_cards(root, dir)
        .unwrap()
        .iter()
        .map(|card| card["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn public_card_files_hold_nothing_from_a_private_card() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("records");
    std::env::set_var("CAREERBREW_HOME", &root);
    std::env::set_var("CAREERBREW_KEY_FILE", temp.path().join("synthetic.key"));
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let hash = public::qhash(PRIVATE);
    fs::create_dir_all(root.join("tutor/decks")).unwrap();
    fs::write(
        root.join("tutor/decks/mine.yaml"),
        format!("cards:\n- {{id: learned, question: '{PRIVATE}'}}\n"),
    )
    .unwrap();

    // A checkout whose card file still held the link, and then lost it.
    let old = temp.path().join("checkout/cards");
    fs::create_dir_all(&old).unwrap();
    git(&old, &["init", "-q"]);
    let file = old.join("heaps.yaml");
    let head =
        format!("cards:\n- id: kb-000000000001\n  question: {SHARED}\n  explanation: Words.\n");
    let tail = format!("- id: kb-000000000002\n  question: {OTHER}\n");
    fs::write(&file, format!("{head}  match:\n  - {hash}\n{tail}")).unwrap();
    git(&old, &["add", "."]);
    git(&old, &["commit", "-qm", "linked"]);
    let before = ids(&root, &old);
    assert_eq!(before, ["learned", "kb-000000000002"]);
    fs::remove_file(root.join("tutor/public-links.json")).unwrap();
    fs::write(&file, format!("{head}{tail}")).unwrap();
    git(&old, &["commit", "-qam", "cleaned"]);

    // The learned card is still the only copy of its question.
    assert_eq!(ids(&root, &old), before);
    let shown = public::explanation_for(&root, &old, PRIVATE)
        .unwrap()
        .unwrap();
    assert_eq!(shown["id"], "kb-000000000001");

    // Publish writes no value from the private card.
    let fresh = temp.path().join("fresh");
    let explanation = public::SECTIONS
        .iter()
        .map(|section| format!("{section}\n{}", ["word"; 40].join(" ")))
        .collect::<Vec<_>>()
        .join("\n\n");
    let row: Value = json!({
        "source_id": hash, "question": SHARED, "topic": "heaps", "tags": ["heap"],
        "answer": "A tree where each parent is ordered before its children.",
        "explanation": explanation,
    });
    public::publish(&root, &fresh, &repo, &[row], false).unwrap();
    let written = fs::read_to_string(fresh.join("heaps.yaml")).unwrap();
    for private in [hash.as_str(), "match:", "prompt:", "learned"] {
        assert!(!written.contains(private), "{private} in {written}");
    }
    assert!(written.contains("explainer:"), "{written}");
    let kept = fs::read_to_string(root.join("tutor/public-links.json")).unwrap();
    assert!(!kept.is_empty());
    let id = format!("kb-{}", public::qhash(SHARED));
    let linked = public::load_linked(&root, &fresh).unwrap();
    assert_eq!(linked[0]["id"], id);
    assert_eq!(linked[0]["match"], json!([hash]));
    assert_eq!(public::check(&fresh).unwrap(), Vec::<String>::new());

    // A rewrite request still names the private source of the card.
    public::flag(&root, &fresh, &id, "unclear").unwrap();
    let asked = public::explain_queue(&root, &fresh, &repo, None).unwrap();
    let rewrite = asked.iter().find(|item| item["rewrite"] == id.as_str());
    assert_eq!(rewrite.unwrap()["source_id"], hash);

    // The check names the file and line of each private value, not the value.
    let bad = temp.path().join("bad");
    fs::create_dir(&bad).unwrap();
    fs::write(
        bad.join("heaps.yaml"),
        format!(
            "# Public study cards.\n{}  match:\n  - {hash}\n  prompt: abcd1234\n  rating: 3\n",
            written
                .lines()
                .skip(1)
                .map(|line| format!("{line}\n"))
                .collect::<String>()
                .replace(&id, "me-000000000001")
        ),
    )
    .unwrap();
    let problems = public::check(&bad).unwrap().join("\n");
    let text = fs::read_to_string(bad.join("heaps.yaml")).unwrap();
    for (start, what) in [
        ("- id:", "a private card id"),
        ("  match:", "`match`"),
        ("  prompt:", "`prompt`"),
        ("  rating:", "`rating`"),
    ] {
        let line = 1 + text.lines().position(|l| l.starts_with(start)).unwrap();
        let want = format!("bad/heaps.yaml:{line}: {what}");
        assert!(problems.contains(&want), "{want} not in {problems}");
    }
    assert!(!problems.contains(&hash), "{problems}");
}
