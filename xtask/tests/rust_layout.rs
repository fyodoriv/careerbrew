//! Rust workspace layout, step merge and launcher contracts from tests/unit.
//!
//! Shipped crates: every workspace crate either ships nothing or is rebuilt
//! after a pull. A crate whose "Production use" in its file in
//! `docs/rust-crates.d/` is not "none" must be on
//! `scripts/rust-shipped-crates.txt`; `build-native.sh` rebuilds every crate on
//! that list. A scan fails when app code reaches a Rust binary or a
//! `target/` path for a crate that is not on the list.
//!
//! Step merges (issue #350): two Rust step pull requests made from one base
//! merge with no conflict. Each step adds only its own files, and every
//! collector finds them: Cargo's `crates/*` glob, the crate files in
//! `docs/rust-crates.d/`, `crates/cbcli/build.rs` and each script's own
//! `# rust-tooling:` line. The test copies the real shared files into a
//! scratch repository, adds two synthetic steps on two branches and merges
//! them in both orders. A negative control appends to one shared list on
//! both branches and must conflict.
//!
//! Launcher (issue #304): a launcher on PATH finds the real checkout, so no
//! command or skill names a fixed checkout path.
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::OnceLock,
};

const CRATES_DIR: &str = "docs/rust-crates.d";
const SHIPPED: &str = "scripts/rust-shipped-crates.txt";

/// The checkout, with links resolved, as the launcher prints it.
fn root() -> PathBuf {
    fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()).unwrap()
}

fn text(root: &Path, path: &str) -> String {
    fs::read_to_string(root.join(path)).unwrap_or_else(|_| panic!("cannot read {path}"))
}

fn manifest(path: &Path) -> toml::Table {
    let source = fs::read_to_string(path).unwrap_or_else(|_| panic!("cannot read {path:?}"));
    toml::from_str(&source).unwrap_or_else(|_| panic!("cannot parse {path:?}"))
}

/// One compiled pattern for each call site: the scan reads many lines.
fn pattern(cell: &'static OnceLock<Regex>, source: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(source).unwrap())
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

/// The workspace members, with a `folder/*` member expanded the way Cargo
/// does: each folder that holds a manifest.
fn members(root: &Path) -> Vec<String> {
    let cargo = manifest(&root.join("Cargo.toml"));
    let listed = cargo
        .get("workspace")
        .and_then(|workspace| workspace.get("members"))
        .and_then(|members| members.as_array())
        .expect("the workspace lists its members");
    let mut found = Vec::new();
    for member in listed {
        let member = member.as_str().expect("a member is a string");
        let Some(folder) = member.strip_suffix("/*") else {
            assert!(
                !member.contains(['*', '?', '[']),
                "this check reads only a `folder/*` pattern, not {member}"
            );
            found.push(member.to_owned());
            continue;
        };
        assert!(
            !folder.contains(['*', '?', '[']),
            "this check reads only a `folder/*` pattern, not {member}"
        );
        let mut names: Vec<String> = fs::read_dir(root.join(folder))
            .map(|entries| {
                entries
                    .map(|entry| entry.unwrap().path())
                    .filter(|path| path.join("Cargo.toml").exists())
                    .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        found.extend(names.into_iter().map(|name| format!("{folder}/{name}")));
    }
    found
}

/// Crate path to its "Production use", from the crate files (name to text).
fn production_use(files: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, String> {
    static HEADING: OnceLock<Regex> = OnceLock::new();
    static FIELD: OnceLock<Regex> = OnceLock::new();
    let heading = pattern(&HEADING, r"(?m)^# `([^`]+)`\s*$");
    let field = pattern(&FIELD, r"(?m)^- \*\*Production use\*\*: (.+)$");
    let mut rows = BTreeMap::new();
    for (name, text) in files {
        let heads: Vec<&str> = heading
            .captures_iter(text)
            .map(|found| found.get(1).unwrap().as_str())
            .collect();
        let uses: Vec<&str> = field
            .captures_iter(text)
            .map(|found| found.get(1).unwrap().as_str())
            .collect();
        if heads.len() != 1 || uses.len() != 1 {
            return Err(format!(
                "{CRATES_DIR}/{name} needs one `# `path`` heading and one Production use"
            ));
        }
        let path = heads[0].trim_end_matches('/');
        if rows.contains_key(path) {
            return Err(format!("{path} has two files in {CRATES_DIR}"));
        }
        let folder = path.rsplit('/').next().unwrap();
        if *name != format!("{folder}.md") {
            return Err(format!("{CRATES_DIR}/{name} is not named after its folder"));
        }
        rows.insert(path.to_owned(), uses[0].trim().to_owned());
    }
    Ok(rows)
}

fn crate_files(root: &Path) -> BTreeMap<String, String> {
    let Ok(entries) = fs::read_dir(root.join(CRATES_DIR)) else {
        return BTreeMap::new();
    };
    entries
        .map(|entry| entry.unwrap().path())
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?.to_owned();
            (name.ends_with(".md") && name != "README.md")
                .then(|| (name, fs::read_to_string(&path).unwrap()))
        })
        .collect()
}

fn shipped_list(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .map(|line| line.trim().to_owned())
        .collect()
}

/// True for a use that starts with the word "none" alone or "none:".
fn not_shipped(production_use: &str) -> bool {
    production_use == "none" || production_use.starts_with("none:")
}

fn unlisted_shipped(rows: &BTreeMap<String, String>, shipped: &BTreeSet<String>) -> Vec<String> {
    rows.iter()
        .filter(|(member, production_use)| {
            !not_shipped(production_use) && !shipped.contains(*member)
        })
        .map(|(member, _)| member.clone())
        .collect()
}

fn rows() -> BTreeMap<String, String> {
    production_use(&crate_files(&root())).unwrap()
}

fn shipped() -> BTreeSet<String> {
    shipped_list(&text(&root(), SHIPPED))
}

/// A character that can continue a package name.
fn name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

/// True when `line` holds `name` with no name character before or after it.
fn names(line: &str, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(offset) = line[from..].find(name) {
        let at = from + offset;
        let before = line[..at].chars().next_back();
        let after = line[at + name.len()..].chars().next();
        if !before.is_some_and(name_char) && !after.is_some_and(name_char) {
            return true;
        }
        from = at + line[at..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// True when a line names an unlisted crate, or a `target/` path that is
/// not a listed crate's binary.
fn reaches_off_list(
    line: &str,
    unlisted: &BTreeSet<String>,
    shipped_bins: &BTreeSet<String>,
) -> bool {
    if unlisted.iter().any(|name| names(line, name)) {
        return true;
    }
    static TARGET: OnceLock<Regex> = OnceLock::new();
    let mut paths = pattern(&TARGET, r"target/(?:debug|release)(?:/[\w.-]+)?").find_iter(line);
    paths.any(|path| !shipped_bins.contains(path.as_str().rsplit('/').next().unwrap()))
}

/// True for a script under `scripts/` that marks itself Rust developer
/// tooling with its own `# rust-tooling:` line.
fn skipped(rel: &str, text: &str) -> bool {
    static MARK: OnceLock<Regex> = OnceLock::new();
    rel.starts_with("scripts/") && pattern(&MARK, r"(?m)^# rust-tooling: \S").is_match(text)
}

fn package_names() -> BTreeMap<String, String> {
    let root = root();
    members(&root)
        .into_iter()
        .map(|member| {
            let data = manifest(&root.join(&member).join("Cargo.toml"));
            let name = data["package"]["name"].as_str().unwrap().to_owned();
            (name, member)
        })
        .collect()
}

/// Binary names of the listed crates: each `[[bin]]` name, else the package
/// name.
fn shipped_bins(shipped: &BTreeSet<String>) -> BTreeSet<String> {
    let root = root();
    let mut bins = BTreeSet::new();
    for member in shipped {
        let data = manifest(&root.join(member).join("Cargo.toml"));
        let named: Vec<String> = data
            .get("bin")
            .and_then(|bin| bin.as_array())
            .map(|bins| {
                bins.iter()
                    .map(|bin| bin["name"].as_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        if named.is_empty() {
            bins.insert(data["package"]["name"].as_str().unwrap().to_owned());
        } else {
            bins.extend(named);
        }
    }
    bins
}

/// Every file under `folder`. A linked folder is not followed.
fn walk(folder: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        let Ok(kind) = fs::symlink_metadata(&path).map(|data| data.file_type()) else {
            continue;
        };
        if kind.is_dir() {
            walk(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

#[test]
fn every_crate_has_a_production_use_row() {
    let mut crates: Vec<String> = rows().into_keys().collect();
    let mut listed = members(&root());
    crates.sort();
    listed.sort();
    assert_eq!(crates, listed);
}

#[test]
fn a_crate_that_ships_is_on_the_rebuild_list() {
    assert_eq!(unlisted_shipped(&rows(), &shipped()), Vec::<String>::new());
}

#[test]
fn a_planted_shipped_crate_off_the_list_fails() {
    let rows: BTreeMap<String, String> = [
        ("crates/vault", "native vault for every read"),
        ("xtask", "none"),
    ]
    .into_iter()
    .map(|(member, production_use)| (member.to_owned(), production_use.to_owned()))
    .collect();
    assert_eq!(unlisted_shipped(&rows, &set(&[])), ["crates/vault"]);
    assert!(unlisted_shipped(&rows, &set(&["crates/vault"])).is_empty());
    let soon = BTreeMap::from([("x".to_owned(), "none yet, ships soon".to_owned())]);
    assert_eq!(unlisted_shipped(&soon, &set(&[])), ["x"]);
}

#[test]
fn the_rebuild_list_names_only_workspace_crates() {
    let listed: BTreeSet<String> = members(&root()).into_iter().collect();
    assert!(shipped().is_subset(&listed));
}

#[test]
fn setup_rebuilds_every_listed_crate() {
    assert!(text(&root(), "scripts/setup.sh").contains("bash scripts/build-native.sh"));
    let build = text(&root(), "scripts/build-native.sh");
    assert!(build.contains("done < scripts/rust-shipped-crates.txt"));
    assert!(build.contains(
        r#"cargo" build --release --locked --manifest-path "$crate/Cargo.toml" --target "$host""#
    ));
}

#[test]
fn a_crate_file_without_one_heading_and_one_use_is_refused() {
    let one = |name: &str, text: &str| {
        production_use(&BTreeMap::from([(name.to_owned(), text.to_owned())]))
    };
    assert!(one("vault.md", "- **Production use**: none\n").is_err());
    assert!(one("vault.md", "# `crates/vault/`\n").is_err());
    assert!(one(
        "other.md",
        "# `crates/vault/`\n\n- **Production use**: none\n"
    )
    .is_err());
    assert_eq!(
        one(
            "vault.md",
            "# `crates/vault/`\n\n- **Production use**: none: parity\n"
        ),
        Ok(BTreeMap::from([(
            "crates/vault".to_owned(),
            "none: parity".to_owned()
        )]))
    );
}

#[test]
fn a_glob_member_expands_to_each_folder_with_a_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(
        dir.join("Cargo.toml"),
        "[workspace]\nmembers = [\"tool\", \"crates/*\"]\n",
    )
    .unwrap();
    for name in ["b", "a"] {
        fs::create_dir_all(dir.join("crates").join(name)).unwrap();
        fs::write(dir.join("crates").join(name).join("Cargo.toml"), "").unwrap();
    }
    fs::create_dir(dir.join("crates/a/nested")).unwrap();
    fs::write(dir.join("crates/a/nested/Cargo.toml"), "").unwrap();
    assert_eq!(members(dir), ["tool", "crates/a", "crates/b"]);
}

#[test]
fn only_a_script_with_its_own_tooling_line_is_skipped() {
    assert!(skipped(
        "scripts/x.sh",
        "#!/bin/sh\n# rust-tooling: builds Rust on purpose.\n"
    ));
    assert!(!skipped(
        "scripts/x.sh",
        "#!/bin/sh\necho '# rust-tooling: no'\n"
    ));
    assert!(!skipped(
        "src/careerbrew/x.py",
        "# rust-tooling: builds Rust on purpose.\n"
    ));
    assert!(!skipped("scripts/x.sh", "#!/bin/sh\n# rust-tooling:\n"));
}

#[test]
fn a_target_path_is_allowed_only_for_a_listed_binary() {
    let native = set(&["careerbrew-native"]);
    let line = "x = 'target/release/careerbrew-native'";
    assert!(!reaches_off_list(line, &set(&[]), &native));
    assert!(reaches_off_list(line, &set(&[]), &set(&[])));
    assert!(reaches_off_list(
        "x = 'target/release/other-tool'",
        &set(&[]),
        &native
    ));
    assert!(reaches_off_list("x = 'target/debug'", &set(&[]), &native));
    assert!(reaches_off_list(
        "run purevec here",
        &set(&["purevec"]),
        &set(&[])
    ));
}

#[test]
fn a_package_name_does_not_match_a_longer_hyphenated_name() {
    let learn = set(&["careerbrew-learn"]);
    assert!(!reaches_off_list(
        "skills/careerbrew-learn-project",
        &learn,
        &set(&[])
    ));
    assert!(reaches_off_list(
        "cargo run -p careerbrew-learn",
        &learn,
        &set(&[])
    ));
}

#[test]
fn app_code_reaches_no_rust_binary_off_the_list() {
    let root = root();
    let shipped = shipped();
    let unlisted: BTreeSet<String> = package_names()
        .into_iter()
        .filter(|(_, member)| !shipped.contains(member))
        .map(|(name, _)| name)
        .collect();
    let bins = shipped_bins(&shipped);
    let mut hits = Vec::new();
    for top in ["src", "web/src", "commands", "scripts"] {
        let mut files = Vec::new();
        walk(&root.join(top), &mut files);
        files.sort();
        for path in files {
            let extension = path.extension().and_then(|extension| extension.to_str());
            if matches!(extension, Some("png" | "txt" | "pyc")) {
                continue;
            }
            let rel = path
                .strip_prefix(&root)
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned();
            let bytes = fs::read(&path).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            if skipped(&rel, &text) {
                continue;
            }
            for (number, line) in text.lines().enumerate() {
                if reaches_off_list(line, &unlisted, &bins) {
                    hits.push(format!("{rel}:{}", number + 1));
                }
            }
        }
    }
    assert!(
        hits.is_empty(),
        "app code reaches a Rust binary that setup never rebuilds: {hits:?}"
    );
}

// Issue #350: the files a step used to edit, plus the folders it now adds to.
const SHARED: &[&str] = &[
    ".gitignore",
    "Cargo.toml",
    "crates/cbcli/src/steps/mod.rs",
    "docs/rust-migration.md",
    "docs/rust-crates.d",
    "docs/plans/rust-inventory.d/README.md",
    "scripts/rust-shipped-crates.txt",
    "xtask/tests/rust_layout.rs",
];

fn git(repo: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(repo)
        .output()
        .unwrap()
}

fn ok(repo: &Path, args: &[&str]) -> String {
    let done = git(repo, args);
    assert!(
        done.status.success(),
        "git {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&done.stderr)
    );
    String::from_utf8(done.stdout).unwrap()
}

fn write(repo: &Path, rel: &str, text: &str) {
    let path = repo.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_tree(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

/// Everything a step that adds a crate, a native module and a script
/// writes.
fn add_step(repo: &Path, name: &str) {
    write(
        repo,
        &format!("crates/{name}/Cargo.toml"),
        &format!("[package]\nname = \"careerbrew-{name}\"\nversion = \"0.1.0\"\n"),
    );
    write(
        repo,
        &format!("crates/{name}/src/lib.rs"),
        "//! A synthetic step crate.\n",
    );
    write(
        repo,
        &format!("{CRATES_DIR}/{name}.md"),
        &format!(
            "# `crates/{name}/`\n\n- **Package**: `careerbrew-{name}`\n- **What it is**: the synthetic {name} component\n- **Production use**: none: component parity only\n"
        ),
    );
    write(
        repo,
        &format!("crates/cbcli/src/steps/{name}.rs"),
        &format!(
            "pub const COMMANDS: &[&str] = &[\"{name}.run\"];\n\npub const STEP: super::Step = super::Step {{\n    id: \"{name}\",\n    commands: COMMANDS,\n    run,\n}};\n"
        ),
    );
    write(
        repo,
        &format!("crates/cbcli/tests/step_{name}.rs"),
        &format!("// \"{name}.run\"\n"),
    );
    write(
        repo,
        &format!("docs/plans/rust-inventory.d/{name}.csv"),
        &format!("crates/{name}/src/lib.rs,port,{name},synthetic\n"),
    );
    write(
        repo,
        &format!("scripts/{name}-tool.sh"),
        "#!/usr/bin/env bash\n# rust-tooling: builds Rust on purpose.\ncargo build\n",
    );
}

/// A scratch repository with the real shared files in one base commit.
fn base(tmp: &Path) -> PathBuf {
    let root = root();
    let repo = tmp.join("repo");
    for rel in SHARED {
        let (from, to) = (root.join(rel), repo.join(rel));
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        if from.is_dir() {
            copy_tree(&from, &to);
        } else {
            fs::copy(&from, &to).unwrap_or_else(|_| panic!("cannot copy {rel}"));
        }
    }
    ok(&repo, &["init", "-q", "-b", "main"]);
    ok(&repo, &["config", "user.name", "test"]);
    ok(&repo, &["config", "user.email", "test@example.com"]);
    ok(&repo, &["add", "-A"]);
    ok(&repo, &["commit", "-qm", "base"]);
    repo
}

fn branch(repo: &Path, branch: &str, change: impl FnOnce()) {
    ok(repo, &["switch", "-q", "-c", branch, "main"]);
    change();
    // The root .gitignore is an allowlist: a step stages its own new files
    // by name with -f instead of adding allowlist lines.
    ok(repo, &["add", "-A", "-f"]);
    ok(repo, &["commit", "-qm", branch]);
    ok(repo, &["switch", "-q", "main"]);
}

/// Merges `first` then `second` into a fresh copy of main, and returns the
/// conflicted paths.
fn conflicts(repo: &Path, first: &str, second: &str) -> Vec<String> {
    let work = format!("try-{first}-{second}");
    ok(repo, &["switch", "-q", "-c", &work, "main"]);
    ok(repo, &["merge", "-q", "--no-edit", first]);
    let found = if git(repo, &["merge", "-q", "--no-edit", second])
        .status
        .success()
    {
        Vec::new()
    } else {
        ok(repo, &["diff", "--name-only", "--diff-filter=U"])
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    };
    git(repo, &["merge", "--abort"]);
    ok(repo, &["switch", "-q", "main"]);
    found
}

#[test]
fn two_step_branches_from_one_base_merge_with_no_conflict() {
    for (first, second) in [("step-a", "step-b"), ("step-b", "step-a")] {
        let tmp = tempfile::tempdir().unwrap();
        let repo = base(tmp.path());
        branch(&repo, "step-a", || add_step(&repo, "syna"));
        branch(&repo, "step-b", || add_step(&repo, "synb"));
        assert_eq!(conflicts(&repo, first, second), Vec::<String>::new());
    }
}

#[test]
fn a_step_adds_files_and_edits_none() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = base(tmp.path());
    branch(&repo, "step-a", || add_step(&repo, "syna"));
    let status = ok(&repo, &["diff", "--name-status", "main", "step-a"]);
    assert!(!status.trim().is_empty());
    assert!(
        status.lines().all(|line| line.starts_with("A\t")),
        "{status}"
    );
}

#[test]
fn every_collector_finds_a_new_step() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = base(tmp.path());
    add_step(&repo, "syna");
    assert!(members(&repo).contains(&"crates/syna".to_owned()));
    let uses = production_use(&crate_files(&repo)).unwrap();
    assert!(uses["crates/syna"].starts_with("none"));
    let script = "scripts/syna-tool.sh";
    assert!(skipped(script, &text(&repo, script)));
}

/// Negative control: the old layout conflicts, so the merge check can see
/// one.
#[test]
fn two_steps_that_append_to_one_shared_list_conflict() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = base(tmp.path());
    let module = "crates/cbcli/src/steps/mod.rs";
    let append = |name: &str| {
        let line = format!("{}pub mod {name};\n", text(&repo, module));
        fs::write(repo.join(module), line).unwrap();
    };
    branch(&repo, "step-a", || append("syna"));
    branch(&repo, "step-b", || append("synb"));
    assert_eq!(conflicts(&repo, "step-a", "step-b"), [module]);
    assert_eq!(conflicts(&repo, "step-b", "step-a"), [module]);
}

// Issue #304: the launcher.
fn install(home: &Path, checkout: &Path, extra: &[(&str, &str)]) -> Output {
    Command::new("bash")
        .arg(root().join("scripts/install-launcher.sh"))
        .arg(checkout)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("CAREERBREW_BIN_DIR", home.join("bin"))
        .envs(extra.iter().copied())
        .output()
        .unwrap()
}

fn stdout(done: &Output) -> String {
    String::from_utf8_lossy(&done.stdout).into_owned()
}

fn passed(done: &Output) {
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
}

#[test]
fn the_launcher_prints_its_checkout_and_runs_careerbrew_there() {
    let tmp = tempfile::tempdir().unwrap();
    let root = root();
    passed(&install(
        tmp.path(),
        &root,
        &[("CAREERBREW_LAUNCHER_FORCE", "1")],
    ));
    let launcher = tmp.path().join("bin/careerbrew");
    let mode = fs::metadata(&launcher).unwrap().permissions().mode();
    assert_ne!(mode & 0o111, 0, "the launcher can run");
    let place = Command::new(&launcher).arg("where").output().unwrap();
    assert_eq!(stdout(&place).trim(), root.to_str().unwrap());
    let source = fs::read_to_string(&launcher).unwrap();
    assert!(source.contains(r#"uv run --project "$root" careerbrew"#));
}

#[test]
fn the_console_script_prints_its_checkout_from_another_directory() {
    // Retired with Python (#304): it runs the Python console script.
    if careerbrew_xtask::project::retired_here() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = root();
    let data = tmp.path().join("data");
    let done = Command::new(root.join(".venv/bin/careerbrew"))
        .arg("where")
        .current_dir(tmp.path())
        .env("HOME", tmp.path())
        .env("CAREERBREW_HOME", &data)
        .output()
        .unwrap();
    passed(&done);
    assert_eq!(stdout(&done), format!("{}\n", root.to_str().unwrap()));
    assert!(!data.exists());

    // This is the installed-console gate. Native suites run without Python.
    legacy_list(&root);
    legacy_update(&root, tmp.path());
}

fn legacy(repo: &Path, home: &Path) -> Command {
    let data = home.join("data");
    write(&data, ".plaintext", "");
    write(&data, "settings.yaml", "timezone: Etc/UTC\n");
    let mut cmd = Command::new(repo.join(".venv/bin/careerbrew"));
    cmd.env_clear()
        .current_dir(home)
        .env("HOME", home)
        .env("CAREERBREW_HOME", data)
        .env("CAREERBREW_NATIVE", "off")
        .env("CAREERBREW_EVENTS", "off")
        .env("DO_NOT_TRACK", "1")
        .env("PATH", "/usr/bin:/bin");
    cmd
}

fn legacy_list(repo: &Path) {
    use careerbrew_setup::plugins::{python_form, Installed};
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let mut cmd = legacy(repo, home);
    let plugin = home.join("data/plugins/demo");
    write(
        &plugin,
        "careerbrew-plugin.yaml",
        "name: demo\nversion: 1.0.0\n",
    );
    let entry = serde_json::json!({"name":"demo","version":"1.0.0","exec_allowed":false});
    write(
        home,
        "data/plugins.lock.json",
        &serde_json::json!({"plugins":{"demo":entry}}).to_string(),
    );
    for file in ["setup.py", "sink.py", "collect.py", "parse.py"] {
        write(&plugin, file, "from careerbrew import paths\n");
    }
    // The checks job builds setup but skips the release executable. Serve the
    // real inventory through a stand-in that checks the console's arguments.
    let files = python_form(&[Installed {
        name: "demo".into(),
        root: plugin,
        entry,
        manifest: serde_json::json!({}),
    }])
    .uses;
    assert_eq!(files.len(), 4);
    let warnings: String = files
        .iter()
        .map(|(file, advice)| format!("python form: {file} -> use `{advice}`\n"))
        .collect();
    write(home, "warnings", &warnings);
    write(
        home,
        "program",
        "#!/bin/sh\n[ \"$*\" = 'plugin list' ] && [ \"$CAREERBREW_PYTHON_INVENTORY\" = 1 ] && echo 'python inventory v1' && cat \"$HOME/warnings\"\n",
    );
    let program = home.join("program");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let out = cmd
        .args(["plugin", "list"])
        .env("CAREERBREW_NATIVE_BIN", program)
        .output()
        .unwrap();
    passed(&out);
    assert_eq!(stdout(&out), warnings);
    write(home, "warnings", "");
    let clean = cmd.output().unwrap();
    assert!(clean.status.success() && clean.stdout.is_empty());
    write(home, "program", "#!/bin/sh\necho demo\n");
    let old = cmd.output().unwrap();
    passed(&old);
    assert!(stdout(&old).contains("list is incomplete"));
    let fallback = cmd
        .env("CAREERBREW_NATIVE_BIN", home.join("missing"))
        .output()
        .unwrap();
    passed(&fallback);
    let text = stdout(&fallback);
    assert!(
        text.contains("demo") && text.contains("list is incomplete"),
        "{text}"
    );
    fs::remove_file(home.join("data/plugins.lock.json")).unwrap();
    let empty = cmd.output().unwrap();
    passed(&empty);
    assert!(stdout(&empty).starts_with("no plugins installed\n"));
    assert!(!stdout(&empty).contains("incomplete"));
}

fn legacy_update(repo: &Path, home: &Path) {
    let mut cmd = legacy(repo, home);
    let root = home.join("checkout");
    copy_tree(&repo.join("src"), &root.join("src"));
    std::os::unix::fs::symlink(repo.join("config"), root.join("config")).unwrap();
    write(
        &root,
        "scripts/install-launcher.sh",
        &text(repo, "scripts/install-launcher.sh"),
    );
    write(&root, "Cargo.toml", "[workspace]\n");
    write(&root, "pyproject.toml", "");
    for (file, body) in [
        (
            "git",
            r#"case "$3 $4" in
  "rev-parse --show-toplevel") echo "$2" ;;
  "rev-list "*) echo '0 1' ;;
  "merge "*) cd "$2" && mv src gone && mv pyproject.toml old ;;
  "status "*|"diff "*) ;;
  *) echo synthetic ;;
esac"#,
        ),
        ("uv", "exit 1"),
        (
            "scripts/native-program.sh",
            r#"mkdir -p target/release
printf '%s\n' '#!/bin/sh' 'echo "$*" > refreshed' > target/release/careerbrew-native
chmod +x target/release/careerbrew-native"#,
        ),
    ] {
        let path = root.join(file);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let out = cmd
        .current_dir(&root)
        .env("PYTHONPATH", root.join("src"))
        .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
        .args(["day", "start", "--update-only", "--force", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["ok"], true);
    assert_eq!(result["updated"], true);
    assert!(root.join("gone").is_dir());
    assert!(home.join(".local/bin/careerbrew").is_file());
    assert_eq!(
        fs::read_to_string(root.join("refreshed")).unwrap(),
        "plugin refresh\n"
    );
}

#[test]
fn a_linked_worktree_does_not_take_over_the_launcher() {
    let tmp = tempfile::tempdir().unwrap();
    let other = tmp.path().join("wt");
    fs::create_dir(&other).unwrap();
    fs::write(other.join(".git"), "gitdir: /elsewhere/.git/worktrees/wt\n").unwrap();
    let done = install(tmp.path(), &other, &[]);
    passed(&done);
    assert!(!tmp.path().join("bin/careerbrew").exists());
    assert!(stdout(&done).contains("linked worktree"));
}

#[test]
fn a_careerbrew_file_it_did_not_write_is_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let mine = tmp.path().join("bin/careerbrew");
    fs::create_dir(tmp.path().join("bin")).unwrap();
    fs::write(&mine, "#!/bin/sh\necho mine\n").unwrap();
    let done = install(tmp.path(), &root(), &[("CAREERBREW_LAUNCHER_FORCE", "1")]);
    passed(&done);
    assert_eq!(fs::read_to_string(&mine).unwrap(), "#!/bin/sh\necho mine\n");
    assert!(stdout(&done).contains("kept"));
}

// #2245: the launcher's two modes, and one row for each start and switch.
#[test]
fn the_native_mode_starts_the_program_and_python_is_the_way_back() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let app = home.join("app");
    let program = app.join("target/release/careerbrew-native");
    let launcher = home.join("bin/careerbrew");
    let tools = home.join("tools");
    fs::create_dir_all(app.join("private")).unwrap();
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::create_dir(&tools).unwrap();
    let script = |path: &Path, body: &str| {
        fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    script(&tools.join("uv"), "echo python");
    let path = format!("{}:/usr/bin:/bin", tools.display());
    let switch = |flags: &[&str]| {
        Command::new("bash")
            .arg(root().join("scripts/install-launcher.sh"))
            .args(flags)
            .arg(&app)
            .env_clear()
            .env("PATH", &path)
            .env("HOME", &home)
            .env("CAREERBREW_BIN_DIR", home.join("bin"))
            .output()
            .unwrap()
    };
    let start = |word: &str| {
        let done = Command::new(&launcher)
            .arg(word)
            .env_clear()
            .env("PATH", &path)
            .env("HOME", &home)
            .output()
            .unwrap();
        passed(&done);
        stdout(&done)
    };
    let rows = || -> Vec<String> {
        fs::read_to_string(app.join("private/logs/events.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| line.split(", \"ts\"").next().unwrap().to_owned())
            .collect()
    };
    let row = |event: &str, way: &str| format!("{{\"event\": \"{event}\", \"status\": \"{way}\"");

    // No program: the switch is refused and nothing is written.
    assert_eq!(switch(&["--native"]).status.code(), Some(1));
    assert!(!launcher.exists());
    assert_eq!(switch(&["--nope"]).status.code(), Some(2));
    // A flag after the checkout would be ignored, so it is refused.
    let checkout = app.to_str().unwrap();
    assert_eq!(switch(&[checkout]).status.code(), Some(2));

    script(
        &program,
        r#"echo "native $1 $CAREERBREW_NATIVE_REPO ${COLUMNS:-none} ${PATH%%:*}""#,
    );
    passed(&switch(&["--native"]));
    let release = program.parent().unwrap().display();
    let app_path = app.display();
    assert_eq!(
        start("log"),
        format!("native log {app_path} none {release}\n")
    );
    assert_eq!(
        start("--help"),
        format!("native --help {app_path} 80 {release}\n")
    );
    // A rerun with no flag, as the daily refresh does it, keeps the mode.
    passed(&switch(&[]));
    start("log");
    // The kill switch, in any case; `~/` names the home folder.
    fs::create_dir_all(home.join("data/logs")).unwrap();
    let done = Command::new(&launcher)
        .arg("log")
        .env_clear()
        .env("PATH", &path)
        .env("HOME", &home)
        .env("CAREERBREW_NATIVE", " OFF ")
        .env("CAREERBREW_HOME", "~/data")
        .output()
        .unwrap();
    assert_eq!(stdout(&done), "python\n");
    let elsewhere = fs::read_to_string(home.join("data/logs/events.jsonl")).unwrap();
    assert!(elsewhere.starts_with(&row("cli.start", "python")));
    // A build that moved the program aside leaves Python answering.
    fs::remove_file(&program).unwrap();
    passed(&switch(&[]));
    assert_eq!(start("log"), "python\n");
    passed(&switch(&["--python"]));
    assert_eq!(start("log"), "python\n");
    assert_eq!(
        rows(),
        [
            row("cli.launcher", "native"),
            row("cli.start", "native"),
            row("cli.start", "native"),
            row("cli.start", "native"),
            row("cli.start", "python"),
            row("cli.launcher", "python"),
            row("cli.start", "python"),
        ]
    );
}

// #2245: only an explicit choice overrides the new default.
#[test]
fn an_update_preserves_explicit_choices_only() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let app = home.join("app");
    let program = app.join("target/release/careerbrew-native");
    let launcher = home.join("bin/careerbrew");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::create_dir_all(home.join("bin")).unwrap();
    fs::write(&program, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        &launcher,
        "#!/bin/sh\n# careerbrew launcher, written by scripts/install-launcher.sh\n\
         exec uv run careerbrew \"$@\"\n",
    )
    .unwrap();
    // The daily update runs the installer with no flag.
    let switch = |flags: &[&str]| {
        passed(
            &Command::new("bash")
                .arg(root().join("scripts/install-launcher.sh"))
                .args(flags)
                .arg(&app)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", &home)
                .env("CAREERBREW_BIN_DIR", home.join("bin"))
                .output()
                .unwrap(),
        );
        let written = fs::read_to_string(&launcher).unwrap();
        ["mode=", "chosen="].map(|key| {
            let line = written.lines().find(|line| line.starts_with(key));
            line.unwrap_or_default().to_owned()
        })
    };
    // Nobody chose: the launcher takes the default, and a rerun chooses nothing.
    assert_eq!(switch(&[]), ["mode=native", "chosen=no"]);
    assert_eq!(switch(&[]), ["mode=native", "chosen=no"]);
    assert_eq!(switch(&["--native"]), ["mode=native", "chosen=yes"]);
    assert_eq!(switch(&[]), ["mode=native", "chosen=yes"]);
    assert_eq!(switch(&["--python"]), ["mode=python", "chosen=yes"]);
    // A new default does not move a chosen `--python`.
    assert_eq!(switch(&[]), ["mode=python", "chosen=yes"]);
    // A Python launcher that nobody chose moves to the default.
    fs::write(
        &launcher,
        "#!/bin/sh\n# careerbrew launcher, written by scripts/install-launcher.sh\nmode=python\nchosen=no\n",
    )
    .unwrap();
    assert_eq!(switch(&[]), ["mode=native", "chosen=no"]);
    // A native launcher from before the mark was asked for.
    fs::write(
        &launcher,
        "#!/bin/sh\n# careerbrew launcher, written by scripts/install-launcher.sh\nmode=native\n",
    )
    .unwrap();
    assert_eq!(switch(&[]), ["mode=native", "chosen=yes"]);
}

#[test]
fn setup_installs_the_launcher() {
    assert!(text(&root(), "scripts/setup.sh").contains("scripts/install-launcher.sh"));
}

#[test]
fn no_command_or_skill_names_a_fixed_checkout_path() {
    let root = root();
    let mut files: Vec<PathBuf> = fs::read_dir(root.join("commands"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
        .collect();
    for entry in fs::read_dir(root.join("skills")).unwrap() {
        let skill = entry.unwrap().path().join("SKILL.md");
        if skill.is_file() {
            files.push(skill);
        }
    }
    let hits: Vec<String> = files
        .iter()
        .filter(|path| {
            fs::read_to_string(path)
                .unwrap()
                .contains("~/apps/careerbrew")
        })
        .map(|path| path.strip_prefix(&root).unwrap().display().to_string())
        .collect();
    assert!(
        hits.is_empty(),
        "use `careerbrew …` and `$(careerbrew where)` instead: {hits:?}"
    );
}

/// The source without its test modules. A `cfg(test)` on one constant or
/// statement hides nothing else. rustfmt puts a module's closing brace at the
/// indent of its attribute.
fn product_source(source: &str) -> String {
    let module = Regex::new(
        r"(?m)^([ \t]*)#\[cfg\(test\)\]\s*(?:#\[[^\n]*\]\s*)*(?:pub(?:\([a-z]+\))? )?mod \w+ \{",
    )
    .unwrap();
    let mut rest = source;
    let mut product = String::new();
    while let Some(found) = module.captures(rest) {
        let head = found.get(0).unwrap();
        product.push_str(&rest[..head.start()]);
        let body = &rest[head.end()..];
        let close = format!("\n{}}}", &found[1]);
        rest = match body.strip_prefix('}') {
            Some(after) => after,
            None => body.find(&close).map_or("", |at| &body[at + close.len()..]),
        };
    }
    product.push_str(rest);
    product
}

/// The files a product source embeds that end in `.py`. #304 deletes them,
/// so such an embed stops the build. Test modules are not product code.
fn embedded_python(source: &str) -> Vec<String> {
    Regex::new(r#"include(?:_str|_bytes)?!\s*\([^;]*?"([^"]*\.py)""#)
        .unwrap()
        .captures_iter(&product_source(source))
        .map(|found| found[1].to_owned())
        .collect()
}

#[test]
fn no_product_source_embeds_a_python_file() {
    let planted = "const A: &str = include_str!(\n    \"../x.py\"\n);";
    assert_eq!(embedded_python(planted), ["../x.py"]);
    let in_a_test = format!("#[cfg(test)]\nmod t {{\n    {planted}\n}}\n");
    assert!(embedded_python(&in_a_test).is_empty());
    for before in [
        "#[cfg(test)]\nconst ONLY_A_TEST: u8 = 1;\n",
        "#[cfg(test)]\nmod t {\n    fn f() {}\n}\n",
        "#[cfg(test)]\nmod empty {}\n",
    ] {
        let source = format!("{before}{planted}");
        assert_eq!(embedded_python(&source), ["../x.py"], "{before}");
    }
    let root = root();
    let mut sources = Vec::new();
    for member in members(&root) {
        walk(&root.join(member).join("src"), &mut sources);
    }
    assert!(!sources.is_empty());
    let found: Vec<String> = sources
        .iter()
        .filter(|path| path.extension().is_some_and(|kind| kind == "rs"))
        .filter(|path| !embedded_python(&fs::read_to_string(path).unwrap()).is_empty())
        .map(|path| path.display().to_string())
        .collect();
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn setup_doctor_and_ops_name_one_node_range() {
    let line = |path: &str, mark: &str| {
        let text = text(&root(), path);
        let line = text.lines().find(|line| line.contains(mark));
        line.unwrap_or_else(|| panic!("{path} has no {mark}"))
            .to_owned()
    };
    let range = line("scripts/doctor.sh", "node_requirement=");
    let range = range.split('"').nth(1).unwrap();
    line("scripts/setup.sh", &format!("install {range}, then rerun"));
    line(
        "crates/cbcli/src/steps/rust19ops.rs",
        &format!("const REQUIREMENT: &str = \"{range}\";"),
    );
}

#[test]
fn the_project_explainer_sources_exist_in_a_native_only_tree() {
    let dir = tempfile::tempdir().unwrap();
    let src = root();
    let example = "skills/careerbrew-project-explainer/references/example-careerbrew.md";
    for path in [
        example,
        "crates/cbcli/registry/registry.json",
        "crates/web/src/server.rs",
        "crates/projects/src/projects.rs",
        "crates/sources/src/connectors.rs",
        "crates/learn/src/explain.rs",
        "crates/vault/src/store.rs",
    ] {
        let into = dir.path().join(path);
        fs::create_dir_all(into.parent().unwrap()).unwrap();
        fs::copy(src.join(path), into).unwrap();
    }
    let example = text(dir.path(), example);
    assert!(!example.contains(".py"));
    let locators: Vec<_> = example
        .lines()
        .filter_map(|line| line.split('|').nth(3).map(str::trim))
        .filter(|path| path.starts_with("crates/"))
        .collect();
    assert_eq!(locators.len(), 6);
    for path in locators {
        assert!(dir.path().join(path).is_file(), "{path}");
    }
}
