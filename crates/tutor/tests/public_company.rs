//! Publish uses a synthetic vault in this test process.
use careerbrew_tutor::public;
use serde_json::json;
use std::{collections::BTreeSet, fs, path::Path, process::Command};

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
fn public_company_samples_match_python() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = tempfile::tempdir().unwrap();
    let companies = temp.path().join("knowledge/companies");
    fs::create_dir_all(&companies).unwrap();
    fs::write(
        companies.join("alias.yaml"),
        "name: 'Example Alias' # note\n",
    )
    .unwrap();
    fs::write(companies.join("number.yaml"), "name: 42\n").unwrap();
    for root in [repo.as_path(), temp.path()] {
        let output = Command::new(repo.join(".venv/bin/python"))
            .args([
                "-c",
                r#"
import json
import sys
from pathlib import Path
from careerbrew.tutor import public

public.paths.REPO_ROOT = Path(sys.argv[1])
print(json.dumps(sorted(public._sample_companies())))
"#,
            ])
            .env("CAREERBREW_HOME", temp.path())
            .env("HOME", temp.path())
            .arg(root)
            .output()
            .unwrap();
        assert!(output.status.success());
        let expected: BTreeSet<String> = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            public::sample_companies(&root.join("knowledge/companies")).unwrap(),
            expected
        );
    }
}
