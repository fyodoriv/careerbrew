//! Gate step inputs (task gate-step-inputs): a step skips on a cache hit only
//! when no file it reads changed. `scripts/check.sh` gives some steps
//! nx-style inputs: git pathspecs that leave out notes (TASKS.md,
//! RECURRING.md, docs/learnings/). A cache hit is a false green if a step
//! reads a path its inputs leave out. So these tests grep all code a step
//! runs for the left-out paths, and for walks over the whole repo, and fail
//! on any hit that is not on a reviewed list with its reason.
//!
//! The last tests guard another gate input, the recorded answer files: a
//! merge can leave two cases under one key, and JSON readers keep the last.

use regex::Regex;
use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::{fmt, fs, path::Path, process::Command};

const CODE: &str = r"\.(py|sh|ts|tsx|js|mjs|cjs|json|ya?ml|toml)$|^hooks/|^lefthook";
/// A walk, search or copy of a folder: a hit when the line names the repo
/// root, or a story runs it after `cd "$ROOT"`.
const WALK: &str = r#"git (-C \S+ )?(ls-files|ls-tree|grep|archive|bundle|clone)\b|"ls-files"|ls-tree|rglob\(|os\.walk|listdir|scandir|copytree\(|cp -[a-zA-Z]*[rR]|\btar\b|rsync|\bfind\b|grep -[a-zA-Z]*[rR]|\brg\b|glob\("\*\*|readdirSync|fs\.cp"#;
/// A listing of the repo root itself: TASKS.md and RECURRING.md sit there.
const ROOT_LIST: &str = r#"\b(ROOT|REPO_ROOT)\)?\.(r?glob|iterdir)\(|listdir\(\s*(str\()?(ROOT|REPO_ROOT)|"\$\{?ROOT\}?"/\*"#;
const CD_ROOT: &str = r#"^\s*cd "?\$\{?ROOT\}?"?\s*$"#;
const RUNS_PYTEST: &str = r#"-m pytest|\buv run [^'"]*\bpytest\b|(^|[;&|(]\s*)pytest\b"#;
const AT_ROOT: &str =
    r#"\bROOT\b|REPO_ROOT|\$\{?ROOT\b|\$\{?root\b|\brepo\b|"\."|\s\.\s|__dirname"#;

/// Mentions of a left-out path in code that some excluding step runs, each
/// checked by hand. The path `*` covers every left-out path.
const MENTIONS: &[(&str, &str)] = &[
    // The gate itself: its docs, learnings, leaks and tasks steps read every file.
    ("scripts/check.sh", "*"),
    // Comments.
    ("scripts/input-key.sh", "TASKS.md"),
    ("scripts/metrics.sh", "RECURRING.md"),
    ("scripts/checkup.sh", "RECURRING.md"),
    // Reads the TASKS.md of a bet's own repo, never this repo's.
    ("src/careerbrew/indie.py", "TASKS.md"),
    // Writes a TASKS.md into its own scratch repos.
    ("tests/e2e/us-112-indie-day.sh", "TASKS.md"),
    // Reads the TASKS.md of each personal project's own repo (US-119).
    ("src/careerbrew/indie_dashboard.py", "TASKS.md"),
    ("tests/e2e/us-119-indie-dashboard.sh", "TASKS.md"),
    // A synthetic board's source label; no file is read.
    ("web/e2e/indie-board.ts", "TASKS.md"),
    // The PR path filter selects the docs checks outside the gate cache.
    (".github/workflows/public-readiness.yml", "RECURRING.md"),
    // Step names in `CHECK_STEPS` lists, not the folder.
    (".github/workflows/public-readiness.yml", "docs/learnings"),
    (".github/workflows/ci.yml", "docs/learnings"),
    (".github/workflows/macos-nightly.yml", "docs/learnings"),
    // Recorded output of `indie run` in a made-up home.
    (
        "crates/cbcli/tests/common/oracle/step_rust28b2.json",
        "TASKS.md",
    ),
    // Recorded `indie` answers for a made-up bet without a task file.
    (
        "crates/cbcli/tests/common/oracle/step_rust25.json",
        "TASKS.md",
    ),
    // Recorded `indie` answers for a made-up project without a task file.
    (
        "crates/cbcli/tests/common/oracle/step_rust28g.json",
        "TASKS.md",
    ),
    // Recorded web answer for a made-up home without a task file.
    (
        "crates/cbcli/tests/fixtures/web_indie_board.json",
        "TASKS.md",
    ),
    // Recorded web answers for a made-up home's own checkout.
    (
        "crates/cbcli/tests/fixtures/web_indie_active.json",
        "TASKS.md",
    ),
    (
        "crates/cbcli/tests/fixtures/web_indie_red_pr.json",
        "TASKS.md",
    ),
    (
        "crates/cbcli/tests/fixtures/web_indie_saved_inputs.json",
        "TASKS.md",
    ),
    // The retired learnings script's recorded output.
    (
        "xtask/tests/fixtures/oracle/learnings_table.json",
        "docs/learnings",
    ),
];

/// Walks over the whole repo in code that some excluding step runs, each
/// checked by hand.
const WALKS: &[&str] = &[
    // Both matches are recorded CLI help text.
    "crates/cbcli/tests/common/oracle/cli.json",
    // Archives a pinned commit and excludes private and data folders.
    "scripts/record-driver-fixtures.sh",
    // Archive only pinned packages and synthetic inputs, without private data.
    "scripts/setup-oracle.sh",
    "scripts/replay-source-guard.sh",
    "scripts/web-oracle.sh",
    "scripts/component-oracle.sh",
    "scripts/release-oracle.sh",
    // Synthetic policy vectors hold the operation name, no executable code.
    "xtask/tests/fixtures/vecdriver/policy.json",
    // Lists only ignored Rust paths under xtask/src and xtask/tests.
    "scripts/check-xtask-sources.sh",
    // Copies the repo, then runs setup.sh and doctor.sh in the copy.
    "tests/e2e/us-01-setup.sh",
    // Copies knowledge/ and config/: neither holds a left-out path.
    "tests/e2e/us-26-sources.sh",
    // Bundles the committed main branch, never part of a cache key.
    "tests/e2e/us-40-corporate-rehearsal.sh",
    // Snapshots its data folder, not the repo.
    "tests/e2e/us-43-data-show.sh",
    // Lists the files of its temporary repo.
    "tests/e2e/us-80-learn-project.sh",
    // Walks one job-hunt data folder.
    "src/careerbrew/machine.py",
    // Reads docs of the repo given to `learn start --repo`; no story gives this one.
    "src/careerbrew/learn/project.py",
    // Archives one pinned old commit without private data.
    "scripts/step-oracle.sh",
    "scripts/record-driver-fixtures.sh",
    // Walks only Playwright's output of a failed run.
    "scripts/visual-pictures.sh",
    // Greps every tracked file for sensitive terms: a note never turns a clean
    // scan into a finding.
    "src/careerbrew/privacy.py",
];

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

/// A Python file that #304 removed: gone, and from one of the two deleted trees.
fn removed(rel: &str) -> bool {
    rel.ends_with(".py")
        && careerbrew_xtask::project::PYTHON_TREES
            .iter()
            .any(|tree| Path::new(rel).starts_with(tree))
        && !root().join(rel).exists()
        && careerbrew_xtask::project::retired_here()
}

fn text(rel: &str) -> String {
    if removed(rel) {
        return String::new();
    }
    String::from_utf8_lossy(&fs::read(root().join(rel)).unwrap()).into_owned()
}

fn run(program: &str, args: &[&str]) -> String {
    let out = Command::new(program)
        .args(args)
        .current_dir(root())
        .output()
        .unwrap();
    assert!(out.status.success(), "{program} {args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// Untracked files too: the gate runs before a new script is committed.
fn git_files() -> BTreeSet<String> {
    run(
        "git",
        &["ls-files", "--cached", "--others", "--exclude-standard"],
    )
    .lines()
    .map(str::to_owned)
    .collect()
}

fn steps() -> Vec<String> {
    let found: BTreeSet<String> = re(r"\bstep ([a-z][a-z0-9-]*) ")
        .captures_iter(&text("scripts/check.sh"))
        .map(|c| c[1].to_owned())
        .collect();
    found.into_iter().collect()
}

/// {step: the paths its inputs leave out}, from `scripts/check.sh inputs`.
fn left_out(steps: &[String]) -> BTreeMap<String, BTreeSet<String>> {
    let mut args = vec!["scripts/check.sh", "inputs"];
    args.extend(steps.iter().map(String::as_str));
    let mut left: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for line in run("bash", &args).lines() {
        let (step, specs) = line.split_once('\t').unwrap_or((line, ""));
        for spec in specs.split_whitespace() {
            // Only exclusions: this test proves a path is not read, so it
            // cannot prove a positive input list complete.
            let path = spec
                .strip_prefix(":(exclude)")
                .unwrap_or_else(|| panic!("{step}: input {spec:?} is not an exclusion"));
            left.entry(step.to_owned())
                .or_default()
                .insert(path.trim_end_matches('/').to_owned());
        }
    }
    left
}

/// The unit test modules an e2e story of this repo runs.
fn story_run_tests() -> Option<BTreeSet<String>> {
    story_run_tests_in(&root().join("tests/e2e"), &root().join("tests/unit"))
}

/// The unit test modules a story in `e2e` runs, with conftest.py and the
/// modules in `unit` they import; None: all of them.
fn story_run_tests_in(e2e: &Path, unit: &Path) -> Option<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    let named = re(r"tests/unit/(\w+)\.py");
    for entry in fs::read_dir(e2e).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "sh") {
            continue;
        }
        for line in fs::read_to_string(&path).unwrap().lines() {
            let start = line.trim_start();
            let printed = ["#", "printf", "echo", "expect", "refute"]
                .iter()
                .any(|p| start.starts_with(p));
            if !re(RUNS_PYTEST).is_match(line) || printed {
                continue;
            }
            let names: Vec<String> = named.captures_iter(line).map(|c| c[1].to_owned()).collect();
            if names.is_empty() {
                return None; // a whole folder
            }
            found.extend(names);
            found.insert("conftest".to_owned());
        }
    }
    let import =
        re(r"(?m)^\s*(?:from (?:tests\.unit)?\.?(\w+) import|import (?:tests\.unit\.)?(\w+))");
    let mut todo: Vec<String> = found.iter().cloned().collect();
    while let Some(module) = todo.pop() {
        let body = fs::read_to_string(unit.join(format!("{module}.py"))).unwrap_or_default();
        for capture in import.captures_iter(&body) {
            let name = capture.get(1).or_else(|| capture.get(2)).unwrap().as_str();
            if unit.join(format!("{name}.py")).exists() && found.insert(name.to_owned()) {
                todo.push(name.to_owned());
            }
        }
    }
    Some(found)
}

/// The gate steps that may run this file. Unknown files: every step.
fn scope(rel: &str, steps: &[String], run: &Option<BTreeSet<String>>) -> BTreeSet<String> {
    let only = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
    if rel.starts_with("tests/unit/") {
        let stem = Path::new(rel).file_stem().unwrap().to_str().unwrap();
        return match run {
            Some(run) if !run.contains(stem) => only(&["unit"]),
            _ => only(&["unit", "e2e"]),
        };
    }
    if rel.starts_with("tests/e2e/")
        || rel.starts_with("web/e2e/")
        || rel.starts_with("web/visual/")
    {
        return only(&["e2e"]);
    }
    steps.iter().cloned().collect()
}

/// The whole path, or its last part on its own (catches
/// `ROOT / "docs" / "learnings"`).
fn names(line: &str, path: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || "_.-".contains(c);
    let last = path.rsplit('/').next().unwrap();
    line.contains(path)
        || line.match_indices(last).any(|(at, _)| {
            !line[..at].chars().next_back().is_some_and(part)
                && !line[at + last.len()..].chars().next().is_some_and(part)
        })
}

/// A shell variable other than `ROOT`.
fn other_var(line: &str) -> bool {
    re(r"\$\{?([A-Za-z_]\w*)")
        .captures_iter(line)
        .any(|c| &c[1] != "ROOT")
}

fn code_files() -> Vec<String> {
    let code = re(CODE);
    git_files()
        .into_iter()
        .filter(|f| code.is_match(f) && root().join(f).is_file() && !f.contains("/node_modules/"))
        .collect()
}

#[test]
fn some_heavy_steps_leave_out_notes_and_unit_reads_everything() {
    let left = left_out(&steps());
    for path in ["TASKS.md", "RECURRING.md", "docs/learnings"] {
        assert!(left["e2e"].contains(path), "{left:?}");
    }
    for step in ["exercises", "web-build", "registry"] {
        assert!(left.contains_key(step), "{left:?}");
    }
    // Keep unit inputs complete. These steps check notes or every file.
    for step in ["unit", "docs", "learnings", "leaks", "tasks", "secrets"] {
        assert!(!left.contains_key(step), "{step} must read every file");
    }
}

#[test]
fn no_step_reads_a_path_its_inputs_leave_out() {
    let (steps, run) = (steps(), story_run_tests());
    let left = left_out(&steps);
    let mut found = Vec::new();
    for rel in code_files() {
        let body = text(&rel);
        let excluding: Vec<(String, &BTreeSet<String>)> = scope(&rel, &steps, &run)
            .into_iter()
            .filter_map(|s| left.get(&s).map(|paths| (s, paths)))
            .collect();
        let paths: BTreeSet<&String> = excluding.iter().flat_map(|(_, p)| p.iter()).collect();
        for path in paths {
            if MENTIONS.contains(&(rel.as_str(), "*"))
                || MENTIONS.contains(&(rel.as_str(), path.as_str()))
            {
                continue;
            }
            for (n, line) in body.lines().enumerate() {
                if names(line, path) {
                    let who: Vec<&str> = excluding
                        .iter()
                        .filter(|(_, paths)| paths.contains(path))
                        .map(|(step, _)| step.as_str())
                        .collect();
                    found.push(format!(
                        "{rel}:{}: names {path}, left out by {who:?}",
                        n + 1
                    ));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "a step reads a path its inputs leave out, so its cache hit could be a false green. \
         Drop the exclusion in inputs_of (scripts/check.sh), or add a reviewed entry to MENTIONS:\n{}",
        found.join("\n")
    );
}

#[test]
fn no_step_walks_the_whole_repo_unless_reviewed() {
    let (steps, run) = (steps(), story_run_tests());
    let left = left_out(&steps);
    let (walk, root_list, at_repo, cd, cd_root) = (
        re(WALK),
        re(ROOT_LIST),
        re(AT_ROOT),
        re(r"^\s*cd "),
        re(CD_ROOT),
    );
    let mut found = Vec::new();
    for rel in code_files() {
        let reviewed = WALKS.contains(&rel.as_str())
            || rel == "scripts/check.sh"
            || rel == "scripts/input-key.sh";
        if reviewed
            || !scope(&rel, &steps, &run)
                .iter()
                .any(|s| left.contains_key(s))
        {
            continue;
        }
        // scripts/e2e.sh starts each story in the repo root.
        let mut at_root = rel.starts_with("tests/e2e/") && rel.ends_with(".sh");
        for (n, line) in text(&rel).lines().enumerate() {
            if rel.ends_with(".sh") && cd.is_match(line) {
                at_root = cd_root.is_match(line);
            }
            let start = line.trim_start();
            if ["#", "echo ", "printf "]
                .iter()
                .any(|p| start.starts_with(p))
            {
                continue;
            }
            // In the repo root, a walk with no path of its own, or a path
            // other than $ROOT, reads the repo.
            let bare = at_root && !other_var(line);
            if root_list.is_match(line) || (walk.is_match(line) && (bare || at_repo.is_match(line)))
            {
                let shown: String = line.trim().chars().take(100).collect();
                found.push(format!("{rel}:{}: {shown}", n + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "code that a step with left-out inputs runs walks the whole repo. \
         Drop the exclusion in inputs_of (scripts/check.sh), or review it and add it to WALKS:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_reviewed_lists_hold_no_stale_entry() {
    let files = git_files();
    // #304 removes the listed Python files; their entries stay until the lists are next edited.
    let stale: Vec<&str> = MENTIONS
        .iter()
        .map(|(rel, _)| *rel)
        .chain(WALKS.iter().copied())
        .filter(|rel| !files.contains(*rel))
        .filter(|rel| !removed(rel))
        .collect();
    assert!(
        stale.is_empty(),
        "reviewed entries for files that are gone: {stale:?}"
    );
    for (rel, path) in MENTIONS {
        if *path != "*" && !removed(rel) {
            assert!(
                text(rel).lines().any(|line| names(line, path)),
                "{rel} no longer names {path}: remove its entry"
            );
        }
    }
    let learns = re(r#"--repo ("?\$\{?ROOT|\.(\s|$)|"?\$\(pwd\))"#);
    for entry in fs::read_dir(root().join("tests/e2e")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "sh") {
            continue;
        }
        for line in fs::read_to_string(&path).unwrap().lines() {
            // A story may copy checkup.sh into a temporary repo and run that
            // copy; any other line runs the repo's own.
            let runs_checkup = line.contains("checkup.sh")
                && !line.trim_start().starts_with('#')
                && !line.trim_start().starts_with("cp ")
                && !line.contains("$repo/")
                && !line.contains("checkup.sh prints");
            assert!(
                !runs_checkup,
                "a story runs scripts/checkup.sh in the repo, which reads TASKS.md: {line}"
            );
            assert!(
                !(line.contains("learn start") && learns.is_match(line)),
                "a story learns this repo, which reads docs/learnings/: {line}"
            );
        }
    }
}

#[test]
fn the_grep_sees_a_path_built_from_parts_and_unit_tests_a_story_runs() {
    assert!(names(r#"ROOT / "docs" / "learnings""#, "docs/learnings"));
    assert!(names(r#"cat "$ROOT/TASKS.md""#, "TASKS.md"));
    assert!(!names("scripts/learnings-table.py", "docs/learnings"));
    let steps = ["unit".to_owned(), "e2e".to_owned()];
    // Synthetic folders: no story of this repo has to run a unit test.
    let folder = tempfile::tempdir().unwrap();
    let (e2e, unit) = (folder.path().join("e2e"), folder.path().join("unit"));
    fs::create_dir(&e2e).unwrap();
    fs::create_dir(&unit).unwrap();
    for (path, body) in [
        (
            e2e.join("us-story.sh"),
            "# uv run pytest tests/unit/test_only_in_a_comment.py\n\
             uv run pytest tests/unit/test_run_by_a_story.py\n",
        ),
        (
            unit.join("test_run_by_a_story.py"),
            "from tests.unit.shared_helper import home\nimport json\n",
        ),
        (unit.join("shared_helper.py"), ""),
        (unit.join("test_only_in_a_comment.py"), ""),
    ] {
        fs::write(path, body).unwrap();
    }
    let run = story_run_tests_in(&e2e, &unit);
    let expected = ["conftest", "shared_helper", "test_run_by_a_story"];
    assert_eq!(run, Some(expected.map(str::to_owned).into()));
    let both: BTreeSet<String> = steps.iter().cloned().collect();
    for name in expected {
        assert_eq!(
            scope(&format!("tests/unit/{name}.py"), &steps, &run),
            both,
            "{name}"
        );
    }
    assert_eq!(
        scope("tests/unit/test_only_in_a_comment.py", &steps, &run),
        BTreeSet::from(["unit".to_owned()])
    );
    fs::write(e2e.join("us-all.sh"), "uv run pytest tests/unit\n").unwrap();
    let all = story_run_tests_in(&e2e, &unit);
    assert_eq!(all, None);
    let any = scope("tests/unit/test_only_in_a_comment.py", &steps, &all);
    assert_eq!(any, both);
    let (walk, at_repo) = (re(WALK), re(AT_ROOT));
    assert!(walk.is_match(r#"tar -C "$root" -cf - ."#));
    assert!(at_repo.is_match(r#"tar -C "$root" -cf - ."#));
    for line in [
        "REPO_ROOT.iterdir()",
        "os.listdir(ROOT)",
        r#"REPO_ROOT.glob("*.md")"#,
        r#"for f in "$ROOT"/*.md; do"#,
    ] {
        assert!(re(ROOT_LIST).is_match(line), "{line}");
    }
    for line in [
        r#"grep -rl x "$ROOT""#,
        r#"find "$ROOT" -name "*.md""#,
        r#"git -C "$ROOT" grep x"#,
        r#"rg -l x "$ROOT""#,
    ] {
        assert!(walk.is_match(line) && at_repo.is_match(line), "{line}");
    }
    assert!(other_var(r#"cp -R "$FIX/a" "$SCRATCH/b""#));
    assert!(!other_var("git ls-files | xargs cat"));
    assert!(re(CD_ROOT).is_match(r#"cd "$ROOT""#));
    assert!(!re(CD_ROOT).is_match(r#"cd "$ROOT/web""#));
}

/// Any JSON value, read only to fail on an object that repeats a key.
struct UniqueKeys;

impl<'de> Deserialize<'de> for UniqueKeys {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        input.deserialize_any(UniqueKeys)
    }
}

impl<'de> Visitor<'de> for UniqueKeys {
    type Value = Self;

    fn expecting(&self, out: &mut fmt::Formatter) -> fmt::Result {
        out.write_str("a JSON value")
    }
    fn visit_unit<E>(self) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_bool<E>(self, _: bool) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_i64<E>(self, _: i64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_u64<E>(self, _: u64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_f64<E>(self, _: f64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_str<E>(self, _: &str) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Self, A::Error> {
        while items.next_element::<Self>()?.is_some() {}
        Ok(self)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Self, A::Error> {
        let mut seen = HashSet::new();
        while let Some(key) = entries.next_key::<String>()? {
            if !seen.insert(key.clone()) {
                return Err(A::Error::custom(format!("duplicate key {key:?}")));
            }
            entries.next_value::<Self>()?;
        }
        Ok(self)
    }
}

/// Recorded answers sit in many folders, so read every JSON file under a
/// folder named `tests`: a new folder is covered too.
fn is_test_json(rel: &str) -> bool {
    rel.ends_with(".json") && Path::new(rel).iter().rev().skip(1).any(|p| p == "tests")
}

/// One line for each of `files` that repeats a key or is not JSON.
fn bad_records<'a>(base: &Path, files: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    files
        .into_iter()
        .filter_map(|rel| {
            let error =
                serde_json::from_slice::<UniqueKeys>(&fs::read(base.join(rel)).unwrap()).err()?;
            Some(format!("{rel}: {error}"))
        })
        .collect()
}

#[test]
fn test_json_files_repeat_no_key() {
    let files: Vec<String> = git_files()
        .into_iter()
        .filter(|f| is_test_json(f) && root().join(f).is_file())
        .collect();
    assert!(!files.is_empty(), "no JSON file under a tests folder");
    let bad = bad_records(root(), files.iter().map(String::as_str));
    assert!(
        bad.is_empty(),
        "a JSON file under a tests folder is invalid or repeats a key. A merge can leave two \
         copies of a case, and readers keep only the last one: delete the stale copy.\n{}",
        bad.join("\n")
    );
}

#[test]
fn a_repeated_case_key_is_named_with_its_file() {
    let folder = tempfile::tempdir().unwrap();
    let cases = [
        (
            "good.json",
            r#"{"a#0": {"code": 0}, "a#1": [{"code": 1.5}, null, true]}"#,
        ),
        ("top.json", r#"{"case#0": 1, "case#1": 2, "case#0": 3}"#),
        (
            "nested.json",
            r#"{"cases": [{"one#0": {"code": 0, "code": 1}}]}"#,
        ),
        ("escaped.json", r#"{"a": 1, "\u0061": 2}"#),
        ("broken.json", "{"),
    ];
    for (name, body) in cases {
        fs::write(folder.path().join(name), body).unwrap();
    }
    let bad = bad_records(folder.path(), cases.map(|(name, _)| name));
    assert_eq!(bad.len(), 4, "{bad:?}");
    for (line, start) in bad.iter().zip([
        r#"top.json: duplicate key "case#0""#,
        r#"nested.json: duplicate key "code""#,
        r#"escaped.json: duplicate key "a""#,
        "broken.json: EOF",
    ]) {
        assert!(line.starts_with(start), "{bad:?}");
    }
}

#[test]
fn every_tests_folder_is_covered() {
    for rel in [
        "crates/web/tests/fixtures/web_inbox.json",
        "crates/new/tests/answers.json",
        "tests/fixtures/x.json",
    ] {
        assert!(is_test_json(rel), "{rel}");
    }
    for rel in ["config/a.json", "web/src/tests.json", "tests/a.py"] {
        assert!(!is_test_json(rel), "{rel}");
    }
}
