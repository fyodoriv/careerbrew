//! Review exclusions from the actual gate and follow unit imports used by stories.
use super::*;
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

pub(super) fn files() -> BTreeSet<String> {
    // Include new sources before staging. Never follow links into a local data tree.
    let names = success(
        Command::new("git")
            .current_dir(root())
            .args([
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ])
            .output()
            .unwrap(),
    );
    names
        .split_terminator('\0')
        .filter(|s| {
            !s.starts_with("private/")
                && !s.starts_with("data/")
                && !s.contains("/node_modules/")
                && root().join(s).is_file()
                && !root().join(s).is_symlink()
        })
        .map(str::to_owned)
        .collect()
}

static CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\.(py|sh|ts|tsx|js|mjs|cjs|json|ya?ml|toml)$|^hooks/|^lefthook"#).unwrap()
});
static WALK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"git (-C \S+ )?(ls-files|ls-tree|grep|archive|bundle|clone)\b|"ls-files"|ls-tree|rglob\(|os\.walk|listdir|scandir|copytree\(|cp -[a-zA-Z]*[rR]|\btar\b|rsync|\bfind\b|grep -[a-zA-Z]*[rR]|\brg\b|glob\("\*\*|readdirSync|fs\.cp"#).unwrap()
});
static ROOT_LIST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\b(ROOT|REPO_ROOT)\)?\.(r?glob|iterdir)\(|listdir\(\s*(str\()?(ROOT|REPO_ROOT)|"\$\{?ROOT\}?"/\*"#).unwrap()
});
static CD_ROOT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^\s*cd "?\$\{?ROOT\}?"?\s*$"#).unwrap());
static RUNS_PYTEST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"-m pytest|\buv run [^'"]*\bpytest\b|(^|[;&|(]\s*)pytest\b"#).unwrap()
});
static AT_ROOT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\bROOT\b|REPO_ROOT|\$\{?ROOT\b|\$\{?root\b|\brepo\b|"\."|\s\.\s|__dirname"#)
        .unwrap()
});

const MENTIONS: &[(&str, &str)] = &[
    // the gate itself: its docs, learnings, leaks, and tasks steps read every file
    ("scripts/check.sh", "*"),
    // a comment: an example pathspec
    ("scripts/input-key.sh", "TASKS.md"),
    // a comment
    ("scripts/metrics.sh", "RECURRING.md"),
    // a comment
    ("scripts/checkup.sh", "RECURRING.md"),
    // comments and a message that name a task
    ("src/careerbrew/judge.py", "TASKS.md"),
    // reads the TASKS.md of a bet's own repo (the path the owner's scan found), never this
    // repo's
    ("src/careerbrew/indie.py", "TASKS.md"),
    // writes a TASKS.md into its own scratch repos. it never reads this repo's
    ("tests/e2e/us-112-indie-day.sh", "TASKS.md"),
    // reads the TASKS.md of each personal project's own repo (US-119), never this repo's
    ("src/careerbrew/indie_dashboard.py", "TASKS.md"),
    // writes a TASKS.md into its own scratch repos. it never reads this repo's
    ("tests/e2e/us-119-indie-dashboard.sh", "TASKS.md"),
    // a synthetic board's source label. no file is read
    ("web/e2e/indie-board.ts", "TASKS.md"),
    // the PR path filter selects the docs checks outside the gate cache
    (".github/workflows/public-readiness.yml", "RECURRING.md"),
    // the name of the learnings step in CHECK_STEPS
    (".github/workflows/public-readiness.yml", "docs/learnings"),
    // the step names `docs learnings` in a CHECK_STEPS list, not the folder
    (".github/workflows/ci.yml", "docs/learnings"),
    // the step names `docs learnings` in a CHECK_STEPS list, not the folder
    (".github/workflows/macos-nightly.yml", "docs/learnings"),
    // the retired learnings script's recorded output. the xtask tests read it and check only
    // temporary folders
    (
        "xtask/tests/fixtures/oracle/learnings_table.json",
        "docs/learnings",
    ),
];

const WALKS: &[&str] = &[
    // copies the repo, then runs scripts/setup.sh and doctor.sh in the copy. those scripts are
    // in this test's grep
    "tests/e2e/us-01-setup.sh",
    // copies knowledge/ and config/: neither holds a left-out path
    "tests/e2e/us-26-sources.sh",
    // bundles the committed main branch (never in any cache key) and reads only its push remote
    // and checkup state
    "tests/e2e/us-40-corporate-rehearsal.sh",
    // snapshots the files of its data folder ($CAREERBREW_HOME), not the repo
    "tests/e2e/us-43-data-show.sh",
    // lists the files of its temp repo ($repo) to prove learning writes nothing there
    "tests/e2e/us-80-learn-project.sh",
    // globs one fixed path, web/node_modules/@esbuild/*/bin/esbuild, to find the esbuild binary.
    // it reads no other repo file
    "xtask/tests/fixtures/depvec/driver.py",
    // `failures` walks only web/test-results (Playwright's output of a failed run), never a
    // left-out path
    "scripts/visual-pictures.sh",
    // walks a job-hunt data folder (_data_files), not the repo
    "src/careerbrew/machine.py",
    // reads docs/**/*.md of the repo given to `learn start --repo`. no story gives it this repo
    // (checked below)
    "src/careerbrew/learn/project.py",
    // scan_repo greps every tracked file for sensitive terms (stories: `privacy scan`, `machine
    // ready`). With no terms only paths count. a term written in a tracked file finds that file
    // whatever the notes hold, and a term made at runtime is in no note, so a note never turns a
    // scan a story expects clean into a finding
    "src/careerbrew/privacy.py",
];

fn other_variable(line: &str) -> bool {
    static VAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$\{?([A-Za-z_]\w*)").unwrap());
    VAR.captures_iter(line).any(|m| &m[1] != "ROOT")
}

fn needle(path: &str) -> Regex {
    let base = path.rsplit('/').next().unwrap();
    Regex::new(&format!(
        r"{}|(?:^|[^\w.-]){}(?:$|[^\w.-])",
        regex::escape(path),
        regex::escape(base)
    ))
    .unwrap()
}

fn exclusions() -> BTreeMap<String, BTreeSet<String>> {
    let script = fs::read_to_string(root().join("scripts/check.sh")).unwrap();
    let steps: BTreeSet<_> = Regex::new(r"\bstep ([a-z][a-z0-9-]*) ")
        .unwrap()
        .captures_iter(&script)
        .map(|m| m[1].to_owned())
        .collect();
    let out = success(
        command(root(), "bash")
            .args(["scripts/check.sh", "inputs"])
            .args(steps)
            .output()
            .unwrap(),
    );
    let mut left = BTreeMap::<String, BTreeSet<String>>::new();
    for line in out.lines() {
        let (step, specs) = line.split_once('\t').unwrap();
        for spec in specs.split_whitespace() {
            let excluded = spec
                .strip_prefix(":(exclude)")
                .expect("positive inputs require a completeness check");
            left.entry(step.into())
                .or_default()
                .insert(excluded.trim_end_matches('/').into());
        }
    }
    left
}

fn stories(files: &BTreeSet<String>) -> impl Iterator<Item = (&str, String)> {
    files
        .iter()
        .filter(|p| p.starts_with("tests/e2e/") && p.ends_with(".sh"))
        .map(|p| (p.as_str(), fs::read_to_string(root().join(p)).unwrap()))
}

// A story that invokes pytest without naming specific modules might run every unit test.
fn story_units(files: &BTreeSet<String>) -> Option<BTreeSet<String>> {
    let module = Regex::new(r"tests/unit/(\w+)\.py").unwrap();
    let import = Regex::new(
        r"(?m)^\s*(?:from (?:tests\.unit)?\.?(\w+) import|import (?:tests\.unit\.)?(\w+))",
    )
    .unwrap();
    let mut tests = BTreeSet::new();
    for (_, body) in stories(files) {
        for line in body.lines() {
            if !RUNS_PYTEST.is_match(line)
                || ["#", "printf", "echo", "expect", "refute"]
                    .iter()
                    .any(|p| line.trim_start().starts_with(p))
            {
                continue;
            }
            let mut names = module.captures_iter(line).map(|m| m[1].to_owned());
            tests.insert(names.next()?);
            tests.extend(names);
            tests.insert("conftest".into());
        }
    }
    let mut todo: Vec<_> = tests.iter().cloned().collect();
    while let Some(name) = todo.pop() {
        let path = format!("tests/unit/{name}.py");
        if !files.contains(&path) {
            continue;
        }
        let source = fs::read_to_string(root().join(path)).unwrap();
        for caps in import.captures_iter(&source) {
            let name = caps.get(1).or_else(|| caps.get(2)).unwrap().as_str();
            if files.contains(&format!("tests/unit/{name}.py")) && tests.insert(name.to_owned()) {
                todo.push(name.to_owned());
            }
        }
    }
    Some(tests)
}

fn runs(path: &str, step: &str, units: Option<&BTreeSet<String>>) -> bool {
    if path.starts_with("tests/unit/") {
        let name = Path::new(path).file_stem().unwrap().to_str().unwrap();
        return step == "unit" || (step == "e2e" && units.is_none_or(|set| set.contains(name)));
    }
    step == "e2e"
        || !["tests/e2e/", "web/e2e/", "web/visual/"]
            .iter()
            .any(|dir| path.starts_with(dir))
}

#[test]
fn only_reviewed_steps_exclude_notes() {
    let left = exclusions();
    for path in ["TASKS.md", "RECURRING.md", "docs/learnings"] {
        assert!(left["e2e"].contains(path));
    }
    for step in ["exercises", "web-build", "registry"] {
        assert!(left.contains_key(step));
    }
    for step in ["unit", "docs", "learnings", "leaks", "tasks", "secrets"] {
        assert!(!left.contains_key(step), "{step} must see all files");
    }
}

#[test]
fn excluded_paths_and_repository_walks_require_review() {
    let names = files();
    let units = story_units(&names);
    let left = exclusions();
    let patterns: BTreeMap<_, _> = left
        .values()
        .flatten()
        .map(|s| (s.as_str(), needle(s)))
        .collect();
    let mut findings = BTreeSet::new();
    for rel in names
        .iter()
        .map(String::as_str)
        .filter(|s| CODE.is_match(s))
    {
        let excluded: BTreeSet<_> = left
            .iter()
            .filter(|(step, _)| runs(rel, step, units.as_ref()))
            .flat_map(|(_, paths)| paths.iter().map(String::as_str))
            .collect();
        if excluded.is_empty() {
            continue;
        }
        let bytes = fs::read(root().join(rel)).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        if !MENTIONS.contains(&(rel, "*")) {
            for path in excluded {
                if !MENTIONS.contains(&(rel, path)) && patterns[path].is_match(&text) {
                    let n = text
                        .lines()
                        .position(|line| patterns[path].is_match(line))
                        .unwrap()
                        + 1;
                    findings.insert(format!("{rel}:{n} names excluded path {path}"));
                }
            }
        }
        if WALKS.contains(&rel) || matches!(rel, "scripts/check.sh" | "scripts/input-key.sh") {
            continue;
        }
        if !ROOT_LIST.is_match(&text) && !WALK.is_match(&text) {
            continue;
        }
        let mut at_root = rel.starts_with("tests/e2e/") && rel.ends_with(".sh");
        for (i, line) in text.lines().enumerate() {
            if rel.ends_with(".sh") && line.trim_start().starts_with("cd ") {
                at_root = CD_ROOT.is_match(line);
            }
            if ["#", "echo ", "printf "]
                .iter()
                .any(|s| line.trim_start().starts_with(s))
            {
                continue;
            }
            if ROOT_LIST.is_match(line)
                || (WALK.is_match(line)
                    && (AT_ROOT.is_match(line) || (at_root && !other_variable(line))))
            {
                findings.insert(format!("{rel}:{} walks the repository", i + 1));
            }
        }
    }
    assert!(
        findings.is_empty(),
        "Review the exclusion in scripts/check.sh or document the safe read: {findings:?}"
    );
}

#[test]
fn reviewed_exceptions_are_current() {
    let names = files();
    for &rel in WALKS {
        assert!(names.contains(rel), "stale walk: {rel}");
    }
    for &(rel, path) in MENTIONS {
        assert!(names.contains(rel), "stale mention: {rel}");
        if path != "*" {
            assert!(
                needle(path).is_match(&fs::read_to_string(root().join(rel)).unwrap()),
                "{rel} no longer names {path}"
            );
        }
    }
    let repo = Regex::new(r#"--repo ("?\$\{?ROOT|\.(\s|$)|"?\$\(pwd\))"#).unwrap();
    for (story, body) in stories(&names) {
        for line in body.lines() {
            if line.contains("checkup.sh")
                && !line.trim_start().starts_with('#')
                && !line.trim_start().starts_with("cp ")
                && !line.contains("$repo/")
                && !line.contains("checkup.sh prints")
            {
                panic!("{story} runs checkup on this repo");
            }
            assert!(
                !(line.contains("learn start") && repo.is_match(line)),
                "{story} learns from this repo"
            );
        }
    }
}

#[test]
fn scanner_handles_paths_in_parts_imports_and_root_searches() {
    assert!(needle("docs/learnings").is_match(r#"ROOT / "docs" / "learnings""#));
    assert!(needle("TASKS.md").is_match(r#"cat "$ROOT/TASKS.md""#));
    assert!(!needle("docs/learnings").is_match("scripts/learnings-table.py"));
    let units = story_units(&files()).unwrap();
    for name in ["conftest", "test_server"] {
        assert!(units.contains(name));
    }
    for (path, e2e) in [
        ("tests/unit/test_server.py", true),
        ("tests/unit/test_learn.py", false),
    ] {
        assert_eq!(runs(path, "e2e", Some(&units)), e2e);
        assert!(runs(path, "unit", Some(&units)));
        assert!(runs(path, "e2e", None));
    }
    for line in [
        "REPO_ROOT.iterdir()",
        "os.listdir(ROOT)",
        r#"REPO_ROOT.glob("*.md")"#,
        r#"for f in "$ROOT"/*.md; do"#,
    ] {
        assert!(ROOT_LIST.is_match(line), "{line}");
    }
    for line in [
        r#"tar -C "$root" -cf - ."#,
        r#"grep -rl x "$ROOT""#,
        r#"find "$ROOT" -name "*.md""#,
        r#"git -C "$ROOT" grep x"#,
        r#"rg -l x "$ROOT""#,
    ] {
        assert!(WALK.is_match(line) && AT_ROOT.is_match(line), "{line}");
    }
    assert!(other_variable(r#"cp -R "$FIX/a" "$SCRATCH/b""#));
    assert!(!other_variable("git ls-files | xargs cat"));
    assert!(CD_ROOT.is_match(r#"cd "$ROOT""#));
    assert!(!CD_ROOT.is_match(r#"cd "$ROOT/web""#));
}

#[test]
fn pre_commit_reports_literal_allowlist_rules_for_ignored_xtask_sources() {
    let hooks = yaml(&fs::read_to_string(root().join("lefthook.yml")).unwrap());
    let script = root().join(
        hooks["pre-commit"]["commands"]["xtask-sources"]["run"]
            .as_str()
            .unwrap(),
    );
    let dir = tempdir().unwrap();
    let repo = dir.path();
    success(command(repo, "git").args(["init", "-q"]).output().unwrap());
    let mut ignore = fs::read_to_string(root().join(".gitignore")).unwrap();
    fs::write(repo.join(".gitignore"), &ignore).unwrap();
    for name in [
        "xtask/src/new.rs",
        "xtask/tests/new [test].rs",
        "xtask/src/notes.txt",
        "xtask/target/generated.rs",
        "xtask/src/main.rs",
    ] {
        let path = repo.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    let check = || run(&mut command(repo, script.to_str().unwrap()), 10);
    let blocked = check();
    assert_eq!(blocked.status.code(), Some(1), "{blocked:?}");
    let err = String::from_utf8(blocked.stderr).unwrap();
    let rules: Vec<_> = err.lines().filter(|s| s.starts_with("!/")).collect();
    assert_eq!(
        rules,
        ["!/xtask/src/new.rs", r"!/xtask/tests/new \[test\].rs"]
    );
    ignore.push_str(&format!("\n{}\n", rules.join("\n")));
    fs::write(repo.join(".gitignore"), ignore).unwrap();
    success(check());
}
