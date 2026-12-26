//! Publish uses a synthetic vault in this test process.
use careerbrew_tutor::public;
use serde_json::json;
use std::{collections::BTreeSet, fs, path::Path};

#[test]
fn public_company_guard_refuses_the_whole_batch() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::env::set_var("CAREERBREW_HOME", root);
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("synthetic.key"));
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let deck = root.join("deck");
    let explanation = public::SECTIONS
        .iter()
        .map(|heading| format!("{heading}\n{}", "word ".repeat(40)))
        .collect::<Vec<_>>()
        .join("\n");
    let card = |q: &str| json!({"question": q, "answer": "A synthetic example answer.", "explanation": explanation});
    let rows = [card("What is a heap?"), card("Why Zentrovia?")];
    let err = public::publish(root, &deck, &repo, &rows, false).unwrap_err();
    assert_eq!(err.class, "PublishError");
    assert!(err.message.contains("card 2: names a company"));
    assert!(!err.message.contains("Zentrovia"));
    assert!(!deck.exists());
}

#[test]
fn public_company_samples_use_yaml_stems_and_only_string_names() {
    let temp = tempfile::tempdir().unwrap();
    let companies = temp.path().join("knowledge/companies");
    fs::create_dir_all(&companies).unwrap();
    fs::write(
        companies.join("ALIAS.yaml"),
        "name: 'Example Straße' # note\n",
    )
    .unwrap();
    fs::write(companies.join("number.yaml"), "name: 42\n").unwrap();
    fs::write(companies.join("empty.yaml"), "name: ''\n").unwrap();
    fs::write(companies.join("nested.yaml"), "alias:\n  name: Hidden\n").unwrap();
    fs::write(companies.join("ignored.txt"), "name: Ignored\n").unwrap();
    assert_eq!(
        public::sample_companies(&companies).unwrap(),
        BTreeSet::from(["alias", "empty", "example strasse", "nested", "number"].map(String::from)),
    );
}
