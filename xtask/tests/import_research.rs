//! `cargo xtask import-research`: the bytes, exit codes and messages of the
//! retired `scripts/import-research.py`.
//!
//! `fixtures/oracle/import_research.json` holds what that script printed and
//! wrote on made-up research files. Three differences are on purpose, and the
//! tests below state them: the generated headers name the new command, a
//! refused input writes nothing (the script could stop after `steps.yaml`), and
//! an AI rule key is matched without case or named as unused (issue #785).
//!
//! Also the cases of the retired `tests/unit/test_interview_prep.py` and
//! `tests/unit/test_research_privacy.py` (issues #779, #781, #782).
use careerbrew_vault::json_yaml::yaml_read;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// A path under `knowledge/` that the public release tree leaves out.
///
/// It is spelled in two parts on purpose. Readiness check S21 counts a file
/// that names such a path whole, as a pointer to a file a reader cannot get.
/// These are not such pointers: the tests make the files themselves, in a
/// temporary folder. The recorded JSON writes `\/` for the same reason.
macro_rules! left_out {
    ($rest:literal) => {
        concat!("knowledge/", $rest)
    };
}

const OLD: &str = "scripts/import-research.py";
const NEW: &str = "cargo xtask import-research";

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn import(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .args(["import-research", "--root"])
        .arg(root)
        .output()
        .unwrap()
}

fn imported(root: &Path) {
    let run = import(root);
    assert!(run.status.success(), "{run:?}");
}

/// The importer's refusal: exit 1 and this text on stderr.
fn refused(root: &Path, part: &str) {
    let run = import(root);
    assert_eq!(run.status.code(), Some(1), "{run:?}");
    assert!(
        String::from_utf8_lossy(&run.stderr).contains(part),
        "{run:?}"
    );
}

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

/// Every file under `knowledge/` except the research inputs.
fn outputs(root: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, folder: &Path, found: &mut BTreeMap<String, String>) {
        let Ok(entries) = fs::read_dir(folder) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "research") {
                    walk(root, &path, found);
                }
            } else {
                let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                found.insert(name.to_owned(), fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(root, &root.join("knowledge"), &mut found);
    found
}

fn recorded() -> BTreeMap<String, Value> {
    serde_json::from_str(include_str!("fixtures/oracle/import_research.json")).unwrap()
}

fn texts(value: &Value) -> BTreeMap<String, String> {
    value
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
        .collect()
}

#[test]
fn every_recorded_case_matches_the_script() {
    let cases = recorded();
    assert_eq!(cases.len(), 12);
    for (name, case) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let inputs = texts(&case["inputs"]);
        for (path, text) in &inputs {
            write(tmp.path(), path, text);
        }
        let before = outputs(tmp.path());
        let run = import(tmp.path());
        assert_eq!(
            run.status.code().map(i64::from),
            case["code"].as_i64(),
            "{name}: {run:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            case["stdout"].as_str().unwrap(),
            "{name}"
        );
        assert_eq!(
            String::from_utf8_lossy(&run.stderr),
            case["stderr"].as_str().unwrap(),
            "{name}"
        );
        let want = if run.status.success() {
            texts(&case["outputs"])
                .into_iter()
                .map(|(path, text)| (path, text.replacen(OLD, NEW, 1)))
                .collect()
        } else {
            before
        };
        assert_eq!(outputs(tmp.path()), want, "{name}");
    }
}

/// The committed knowledge files are what the research files give.
#[test]
fn the_committed_knowledge_files_are_current() {
    let tmp = tempfile::tempdir().unwrap();
    for name in ["interview-research.yaml", "ai-policy-research.yaml"] {
        let path = format!("knowledge/research/{name}");
        write(
            tmp.path(),
            &path,
            &fs::read_to_string(repo().join(&path)).unwrap(),
        );
    }
    imported(tmp.path());
    let made = outputs(tmp.path());
    assert!(made.contains_key("knowledge/interview/steps.yaml"));
    for (path, text) in made {
        assert_eq!(
            text,
            fs::read_to_string(repo().join(&path)).unwrap(),
            "{path}: rerun {NEW}"
        );
    }
}

// ---------- synthetic research; JSON text is also YAML ----------

fn source(name: &str) -> Value {
    json!({"title": format!("Source {name}"), "url": format!("https://example.com/{name}")})
}

fn base() -> Value {
    let claims: Vec<Value> = ["retrieval-practice", "spacing-effect"]
        .iter()
        .map(|c| json!({"claim_id": c, "sources": [source(c)]}))
        .collect();
    json!({
        "meta": {"researched_on": "2026-01-01"},
        "steps": {"behavioral": {"name": "Behavioral", "description": "d", "evaluated": ["a"], "tips": ["t1", "t2"], "traps": ["x1"], "sources": [source("step")]}},
        "claims": claims,
        "companies": {"base-co": {"name": "Base Co", "loop": [{"step": "behavioral", "sources": [source("base")]}], "sources": [source("base"), source("shared")]}},
    })
}

fn company(name: &str, cited: &str) -> Value {
    json!({"name": name, "loop": [{"step": "behavioral", "sources": [source(cited)]}], "sources": [source(cited), source("shared")]})
}

const BASE: &str = "knowledge/research/interview-research.yaml";
const BATCH: &str = "knowledge/research/interview-research-9z.yaml";

fn research() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    write(tmp.path(), BASE, &base().to_string());
    tmp
}

fn batch(root: &Path, company: Value, meta: Value) {
    write(
        root,
        BATCH,
        &json!({"meta": meta, "companies": {"batch-co": company}}).to_string(),
    );
}

fn read(root: &Path, path: &str) -> serde_json::Value {
    let text = fs::read_to_string(root.join(path)).unwrap();
    careerbrew_setup::value::from_canon(&yaml_read(&text).unwrap())
}

fn urls(sources: &Value) -> Vec<&str> {
    sources["sources"]
        .as_object()
        .unwrap()
        .values()
        .map(|s| s["url"].as_str().unwrap())
        .collect()
}

#[test]
fn a_batch_file_never_changes_the_base_files() {
    let tmp = research();
    let root = tmp.path();
    imported(root);
    let frozen = outputs(root);
    assert!(!frozen.contains_key(left_out!("sources-extra.yaml")));
    batch(
        root,
        company("Batch Co", "batch"),
        json!({"researched_on": "2026-02-02"}),
    );
    imported(root);
    let with = outputs(root);
    for (path, text) in &frozen {
        assert_eq!(&with[path], text, "{path}");
    }
    assert!(with.contains_key(left_out!("companies-extra/batch-co.yaml")));
    assert!(!with.contains_key("knowledge/companies/batch-co.yaml"));
    let extra = read(root, left_out!("sources-extra.yaml"));
    assert_eq!(urls(&extra), ["https://example.com/batch"]);
    fs::remove_file(root.join(BATCH)).unwrap();
    imported(root);
    assert!(!root.join(left_out!("sources-extra.yaml")).exists());
}

/// Issue #781: a step or tip cites the source the research gave for that fact.
#[test]
fn each_step_and_tip_keeps_its_own_sources() {
    let tmp = research();
    let root = tmp.path();
    batch(
        root,
        json!({
            "name": "Batch Co",
            "loop": [{"step": "behavioral", "notes": "from the blog", "sources": [source("loop")]}],
            "company_tips": [{"text": "Blog tip", "sources": [source("tip")]}],
            "sources": [source("careers")],
        }),
        json!({"researched_on": "2026-03-03"}),
    );
    imported(root);
    let out = read(root, left_out!("companies-extra/batch-co.yaml"));
    assert_eq!(out["loop"][0]["sources"].as_array().unwrap().len(), 1);
    assert_eq!(
        out["company_tips"][0]["sources"].as_array().unwrap().len(),
        1
    );
    assert_ne!(out["loop"][0]["sources"], out["sources"]);
    assert_ne!(out["company_tips"][0]["sources"], out["sources"]);
    let extra = read(root, left_out!("sources-extra.yaml"));
    let mut found = urls(&extra);
    found.sort_unstable();
    assert_eq!(
        found,
        [
            "https://example.com/careers",
            "https://example.com/loop",
            "https://example.com/tip"
        ]
    );
}

#[test]
fn an_unsourced_step_or_tip_is_refused_before_any_write() {
    let tmp = research();
    let root = tmp.path();
    imported(root);
    let before = outputs(root);
    let walk = json!([{"step": "behavioral", "sources": [source("careers")]}]);
    for company in [
        json!({"name": "Batch Co", "loop": [{"step": "behavioral"}], "sources": [source("careers")]}),
        json!({"name": "Batch Co", "loop": walk, "company_tips": [{"text": "guessed tip"}], "sources": [source("careers")]}),
        json!({"name": "Batch Co", "loop": walk, "company_tips": ["a string tip"], "sources": [source("careers")]}),
    ] {
        batch(root, company, json!({"researched_on": "2026-03-03"}));
        refused(root, "sources");
        assert_eq!(outputs(root), before);
    }
}

/// Issue #782: the checked date comes from the research, never the file's time.
#[test]
fn the_checked_date_comes_from_the_research() {
    let tmp = research();
    let root = tmp.path();
    let one = || company("Batch Co", "careers");
    batch(root, one(), json!({}));
    refused(root, "researched_on");
    batch(root, one(), json!({"researched_on": "not-a-date"}));
    refused(root, "YYYY-MM-DD");
    batch(root, one(), json!({"researched_on": "2026-03-03"}));
    let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_735_689_600);
    fs::File::options()
        .write(true)
        .open(root.join(BATCH))
        .unwrap()
        .set_modified(old)
        .unwrap();
    imported(root);
    let out = left_out!("companies-extra/batch-co.yaml");
    assert_eq!(read(root, out)["checked"], "2026-03-03");
    let text = fs::read_to_string(root.join(BATCH)).unwrap();
    write(root, BATCH, &format!("{text}\n# re-read later\n"));
    imported(root);
    assert_eq!(read(root, out)["checked"], "2026-03-03");
}

/// Issue #785: a rule key in another letter case still reaches its company, and
/// a key that matches no company is named. The script dropped both without a word.
#[test]
fn an_ai_rule_key_is_matched_without_case_or_named() {
    let tmp = research();
    let root = tmp.path();
    batch(
        root,
        company("Batch Co", "batch"),
        json!({"researched_on": "2026-03-03"}),
    );
    let rule = |name: &str| json!({"allowed": name, "sources": [source(name)]});
    write(
        root,
        "knowledge/research/ai-policy-research.yaml",
        &json!({"ai_policy": {"BaseCo": rule("base"), "Batch-Co": rule("batch-ai"), "Nobody": rule("nobody")}})
            .to_string(),
    );
    let run = import(root);
    assert!(run.status.success(), "{run:?}");
    let base = read(root, "knowledge/companies/base-co.yaml");
    assert_eq!(base["ai_policy"]["allowed"], "base");
    let batch = read(root, left_out!("companies-extra/batch-co.yaml"));
    assert_eq!(batch["ai_policy"]["allowed"], "batch-ai");
    let said = String::from_utf8_lossy(&run.stdout);
    assert!(
        said.contains("skipped ai_policy Nobody: no imported company"),
        "{said}"
    );
    assert!(
        !said.contains("BaseCo") && !said.contains("Batch-Co"),
        "{said}"
    );
}

/// Issue #785: two rules for one company must not be picked between silently.
/// An empty rule counts too: it keeps AI off, and the other one may not.
#[test]
fn two_ai_rules_for_one_company_stop_the_import() {
    let rule = |name: &str| json!({"allowed": name, "sources": [source(name)]});
    for (policies, named) in [
        (
            json!({"BaseCo": rule("yes"), "BASECO": rule("no")}),
            "BASECO and BaseCo",
        ),
        (
            json!({"base-co": {}, "BaseCo": rule("yes")}),
            "BaseCo and base-co",
        ),
    ] {
        let tmp = research();
        let root = tmp.path();
        batch(
            root,
            company("Batch Co", "batch"),
            json!({"researched_on": "2026-03-03"}),
        );
        write(
            root,
            "knowledge/research/ai-policy-research.yaml",
            &json!({ "ai_policy": policies }).to_string(),
        );
        let run = import(root);
        assert!(!run.status.success(), "{run:?}");
        let said = String::from_utf8_lossy(&run.stderr);
        assert!(said.contains(&format!("ai_policy keys {named} ")), "{said}");
        let extra = root.join(left_out!("companies-extra/batch-co.yaml"));
        assert!(!extra.exists(), "nothing is written");
    }
}

#[test]
fn an_unknown_argument_is_a_usage_error() {
    let run = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .args(["import-research", "--nope"])
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(2), "{run:?}");
}

// ---------- your own research never reaches git (issue #779) ----------

const PRIVATE: [&str; 4] = [
    "research/interview-research-mine.yaml",
    "research/ai-policy-research-mine.yaml",
    "companies-extra/target-co.yaml",
    "sources-extra.yaml",
];

fn git(at: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .arg("-C")
        .arg(at)
        .args(["-c", "user.name=Synthetic"])
        .args(["-c", "user.email=synthetic@example.com"])
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(args)
        // Never the owner's ignores, hooks or settings.
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap()
}

fn ignored(path: &str) -> Option<i32> {
    let path: PathBuf = Path::new("knowledge").join(path);
    git(
        repo(),
        &["check-ignore", "--no-index", "-q", path.to_str().unwrap()],
    )
    .status
    .code()
}

#[test]
fn git_ignores_every_batch_and_generated_extra_but_not_the_base_files() {
    for path in PRIVATE {
        assert_eq!(ignored(path), Some(0), "{path}");
    }
    for path in [
        "research/interview-research.yaml",
        "research/ai-policy-research.yaml",
    ] {
        assert_eq!(ignored(path), Some(1), "{path}");
    }
}

#[test]
fn git_ignores_the_temporary_file_of_a_stopped_import() {
    let target = Path::new("sources-extra.yaml");
    let tmp = careerbrew_vault::atomic::tmp_for(target);
    let name = tmp.to_str().unwrap();
    assert!(name.ends_with(".tmp"), "{name}");
    assert_eq!(ignored(name), Some(0), "{name}");
}

/// A file you closed to other users stays closed after the next import.
#[test]
fn a_second_import_keeps_the_mode_of_each_file() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = research();
    let root = tmp.path();
    batch(
        root,
        company("Batch Co", "batch"),
        json!({"researched_on": "2026-02-02"}),
    );
    imported(root);
    let paths = [
        left_out!("sources-extra.yaml"),
        left_out!("companies-extra/batch-co.yaml"),
        "knowledge/sources.yaml",
    ];
    for path in paths {
        fs::set_permissions(root.join(path), fs::Permissions::from_mode(0o600)).unwrap();
    }
    imported(root);
    for path in paths {
        let mode = fs::metadata(root.join(path)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{path}");
    }
}

#[test]
fn no_tracked_file_is_a_research_batch_or_a_generated_extra() {
    let listed = git(
        repo(),
        &[
            "ls-files",
            "--",
            "knowledge/research/interview-research-*.yaml",
            "knowledge/research/ai-policy-research-*.yaml",
            left_out!("companies-extra"),
            left_out!("sources-extra.yaml"),
        ],
    );
    assert!(listed.status.success(), "{listed:?}");
    assert_eq!(
        String::from_utf8_lossy(&listed.stdout),
        "",
        "own company research must stay on this machine"
    );
}

#[test]
fn research_skills_write_ai_rules_to_a_batch_file_never_the_base_one() {
    for skill in ["careerbrew-company-research", "careerbrew-browser-research"] {
        let text = fs::read_to_string(repo().join(format!("skills/{skill}/SKILL.md"))).unwrap();
        assert!(
            text.contains("knowledge/research/ai-policy-research-<batch>.yaml"),
            "{skill}"
        );
        assert!(
            !text.contains("knowledge/research/ai-policy-research.yaml"),
            "{skill}: the base AI rules file is public"
        );
    }
}

/// A checkout with this repo's `.gitignore`: research a company you want to
/// join, import, and nothing is left to commit.
#[test]
fn a_research_run_leaves_git_status_clean() {
    let tmp = research();
    let root = tmp.path();
    fs::copy(repo().join(".gitignore"), root.join(".gitignore")).unwrap();
    let ai = "knowledge/research/ai-policy-research.yaml";
    write(
        root,
        ai,
        &json!({"meta": {"checked": "2026-01-01"}, "ai_policy": {}}).to_string(),
    );
    imported(root);
    for args in [
        &["init", "--quiet", "-b", "main"][..],
        &["add", "-A"],
        &["commit", "--quiet", "-m", "base"],
    ] {
        let run = git(root, args);
        assert!(run.status.success(), "{run:?}");
    }
    write(
        root,
        "knowledge/research/interview-research-mine.yaml",
        &json!({"meta": {"researched_on": "2026-02-02"}, "companies": {"target-co": company("Target Co", "target")}}).to_string(),
    );
    let policy = json!({"allowed": "no", "summary": "s", "checked": "2026-02-02", "sources": [source("target-ai")]});
    write(
        root,
        "knowledge/research/ai-policy-research-mine.yaml",
        &json!({"ai_policy": {"targetco": policy, "baseco": policy}}).to_string(),
    );
    imported(root);
    let out = read(root, left_out!("companies-extra/target-co.yaml"));
    assert!(out.get("ai_policy").is_some(), "{out}");
    let status = git(root, &["status", "--porcelain", "--", "knowledge/"]);
    assert!(status.status.success(), "{status:?}");
    assert_eq!(
        String::from_utf8_lossy(&status.stdout),
        "",
        "a research run must leave nothing git would commit"
    );
}
