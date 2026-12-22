//! Each case owns one temporary Git history. No review is written to the source tree.
#[path = "support/release_oracle.rs"]
mod reference;
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const TOOL: &str = env!("CARGO_BIN_EXE_release-tree");
const RECORD: &str = "docs/proof/public-readiness.md";
const HEADER: &str = "# Public readiness review signatures

One line per review surface: `<surface> <reviewer> <date> <findings-left> <tree-hash>`.
`scripts/public-readiness.sh --tree-hash` prints the hash. No other text may follow this header.

";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn commit(dir: &Path) {
    git(dir, &["add", "--", "config", "docs", "sample", "excluded"]);
    git(dir, &["commit", "-qm", "fixture"]);
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    fs::create_dir_all(root.join("docs/proof")).unwrap();
    fs::create_dir(root.join("config")).unwrap();
    fs::write(root.join("config/public-release-exclude.txt"), "excluded\n").unwrap();
    fs::write(root.join("excluded"), "omitted").unwrap();
    fs::write(root.join("sample"), "initial").unwrap();
    // Git needs a path under docs before it tracks the first review.
    fs::write(root.join("docs/guide.md"), "fixture").unwrap();
    commit(root);
    dir
}

fn native(dir: &Path, args: &[&str]) -> Output {
    Command::new(TOOL)
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn complete(dir: &Path) -> String {
    let output = native(dir, &["--tree-hash"]);
    assert!(output.status.success());
    let digest = String::from_utf8(output.stdout).unwrap();
    let mut lines = HEADER.to_owned();
    for surface in [4, 5, 6, 7, 8, 9, 18] {
        lines.push_str(&format!("S{surface} judge-137 2024-02-29 0 {digest}"));
    }
    lines
}

fn compare(dir: &Path, revision: &str, code: i32) -> Value {
    let before = git(dir, &["status", "--porcelain"]);
    let record = fs::read(dir.join(RECORD)).ok();
    let expected = reference::answer(dir, &["--tree", revision], || {
        Command::new(reference::pinned().join(".venv/bin/python"))
            .current_dir(dir)
            .args([
                "-I",
                "-B",
                "-c",
                r#"
import json,runpy,sys
ref=runpy.run_path(sys.argv[1])
tree=ref["Tree"](sys.argv[2])
assert not tree.problem
out=ref["signatures"](tree)
n,note=ref["s7_inventory"](tree)
if n:
    out["S7"]=("fail",n,note)
print(json.dumps(out,sort_keys=True,separators=(",",":")))
sys.exit(int(any(row[0]!="pass" for row in out.values())))
"#,
            ])
            .arg(reference::pinned().join("scripts/public-readiness.py"))
            .arg(revision)
            .output()
            .unwrap()
    });
    let got = native(dir, &["--review-status", "--tree", revision]);
    assert_eq!(git(dir, &["status", "--porcelain"]), before);
    assert_eq!(fs::read(dir.join(RECORD)).ok(), record);
    assert_eq!(got.status.code(), Some(code));
    assert_eq!(got, expected);
    let results: Value = serde_json::from_slice(&got.stdout).unwrap();
    assert_eq!(results.as_object().unwrap().len(), 7);
    let text = String::from_utf8(got.stdout).unwrap();
    assert!(!text.contains("judge-137") && !text.contains("review-canary"));
    assert!(got.stderr.is_empty());
    results
}

fn save(dir: &Path, text: &str) {
    fs::write(dir.join(RECORD), text).unwrap();
    commit(dir);
}

#[test]
fn recorded_reviews_follow_the_selected_tree() {
    let tmp = fixture();
    let dir = tmp.path();
    let missing = compare(dir, "HEAD", 1);
    assert_eq!(missing["S4"][1], 1);
    save(dir, HEADER);
    assert_eq!(compare(dir, "HEAD", 1)["S9"][2], "no signature");
    let all = complete(dir);
    save(dir, &all);
    assert_eq!(compare(dir, "HEAD", 0)["S7"], json!(["pass", 0, "signed"]));
    save(dir, &all.replacen(" 0 ", " 3 ", 1));
    let open = compare(dir, "HEAD", 1);
    assert_eq!(open["S4"], json!(["fail", 3, "findings left"]));
    assert_eq!(open["S5"][0], "pass");
    save(dir, &all);
    fs::write(dir.join("excluded"), "not reviewed").unwrap();
    commit(dir);
    compare(dir, "HEAD", 0);
    fs::write(dir.join("sample"), "changed").unwrap();
    commit(dir);
    fs::write(dir.join(RECORD), "uncommitted review-canary").unwrap();
    compare(dir, "HEAD~1", 0);
    let stale = compare(dir, "HEAD", 1);
    assert!(stale
        .as_object()
        .unwrap()
        .values()
        .all(|v| v[2] == "the signature is for another tree"));
}

#[test]
fn malformed_or_duplicate_rows_invalidate_all_reviews() {
    let tmp = fixture();
    let dir = tmp.path();
    let good = complete(dir);
    for broken in [
        good.replacen("S4 ", "S3 ", 1),
        good.replacen("S4 ", "S18 ", 1),
        good.replacen("judge-137", "review-canary", 1),
        good.replacen("2024-02-29", "2025-02-29", 1),
        good.replacen(" 0 ", " -1 ", 1),
        good.trim_end().to_owned(),
        format!("{good}\n"),
        format!("{good}review-canary\n"),
        good.replacen("review signatures", "other header", 1),
    ] {
        save(dir, &broken);
        let got = compare(dir, "HEAD", 1);
        assert!(got.as_object().unwrap().values().all(|v| *v
            == json!([
                "fail",
                1,
                "the signature file is missing or holds other text"
            ])));
    }
}

#[test]
fn signing_cannot_clear_a_missing_binary_inventory_row() {
    let tmp = fixture();
    let dir = tmp.path();
    fs::write(dir.join("sample"), [0, 1, 2]).unwrap();
    commit(dir);
    save(dir, &complete(dir));
    let got = compare(dir, "HEAD", 1);
    assert_eq!(got["S4"][0], "pass");
    assert_eq!(got["S7"][0], "fail");
    assert_eq!(got["S7"][1], 1);
    assert!(got["S7"][2].as_str().unwrap().contains("missing=1"));
    for flag in ["--audit", "--tree-hash", "--write-release-tree"] {
        let mut args = vec!["--review-status", flag];
        if flag == "--write-release-tree" {
            args.push("export");
        }
        assert_eq!(native(dir, &args).status.code(), Some(2));
    }
    assert!(!dir.join("export").exists());
}
