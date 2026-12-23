//! One planted fault for each readiness check (`fixtures/readiness/faults.json`).
//!
//! `verdicts.json` holds the exit status and the answer of scripts/public-readiness.sh
//! (tests/oracles/record_readiness.py).
//! The script must still answer that while it exists, and `release-tree` must answer the same for each
//! ported check. A check in `UNPORTED` keeps the workflows on the script.

use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::OsString,
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output, Stdio},
};
use yaml_rust2::YamlLoader;

const TOOL: &str = env!("CARGO_BIN_EXE_release-tree");
const FAULTS: &str = include_str!("fixtures/readiness/faults.json");
const VERDICTS: &str = include_str!("fixtures/readiness/verdicts.json");
/// Surfaces with no Rust check yet. Remove a row only with its check.
const UNPORTED: [&str; 3] = ["S10", "S17", "S22"];
/// Cases where the Rust answer still differs: owner-mode S3 does not read the login name, and
/// there is no Rust dispatcher to turn a broken exclusion list into `error` lines.
const UNPORTED_CASES: [&str; 2] = ["s3-release-account", "broken-exclusion-list"];
const REVIEW: [&str; 7] = ["S4", "S5", "S6", "S7", "S8", "S9", "S18"];
const SIGNATURES: &str = "docs/proof/public-readiness.md";
const HEADER: &str = "# Public readiness review signatures

One line per review surface: `<surface> <reviewer> <date> <findings-left> <tree-hash>`.
`scripts/public-readiness.sh --tree-hash` prints the hash. No other text may follow this header.

";

type Verdict = (String, u64, String);
type Surfaces = BTreeMap<String, Verdict>;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn joined(value: &Value) -> String {
    match value.as_array() {
        Some(parts) => parts.iter().map(|p| p.as_str().unwrap()).collect(),
        None => value.as_str().unwrap().to_owned(),
    }
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    let mode = if text.starts_with("#!") { 0o755 } else { 0o644 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

struct Repo {
    _tmp: tempfile::TempDir,
    root: std::path::PathBuf,
    env: BTreeMap<OsString, OsString>,
    planted: Vec<String>,
    release: bool,
}

impl Repo {
    fn build(spec: &Value, case: &Value) -> Self {
        let dir = tempfile::tempdir().unwrap();
        // macOS puts temporary folders behind a link, and the tools report real paths.
        let tmp = dir.path().canonicalize().unwrap();
        let release = case["release"].as_bool().unwrap_or(false);
        let mut vars: BTreeMap<OsString, OsString> = env::vars_os()
            .filter(|(key, _)| {
                let key = key.to_string_lossy();
                !["GIT_", "OSS_READINESS", "PUBLIC_READINESS"]
                    .iter()
                    .any(|p| key.starts_with(p))
                    && !["BASH_ENV", "ENV", "CAREERBREW_HOME"].contains(&key.as_ref())
            })
            .collect();
        let (mut files, mut outside) = (BTreeMap::new(), BTreeMap::new());
        let mut layers = vec![spec];
        if release {
            layers.push(&spec["owner"]);
        }
        layers.push(case);
        for layer in layers {
            for (name, target) in [("repo", &mut files), ("outside", &mut outside)] {
                for (path, text) in layer[name].as_object().into_iter().flatten() {
                    target.insert(path.clone(), joined(text));
                }
            }
            for (key, value) in layer["env"].as_object().into_iter().flatten() {
                match value.as_str() {
                    Some(v) => {
                        let v = v.replace("{tmp}", tmp.to_str().unwrap());
                        vars.insert(key.into(), v.into())
                    }
                    None => vars.remove(&OsString::from(key)),
                };
            }
        }
        for name in ["public-readiness.sh", "public-readiness.py"] {
            let text = fs::read_to_string(root().join("scripts").join(name)).unwrap();
            files.insert(format!("scripts/{name}"), text);
        }
        files.insert(SIGNATURES.into(), HEADER.into());
        let repo = tmp.join("repo");
        for (name, text) in &files {
            put(&repo.join(name), text);
        }
        for (name, text) in &outside {
            put(&tmp.join(name), text);
        }
        vars.insert("GIT_CONFIG_GLOBAL".into(), "/dev/null".into());
        vars.insert("GIT_CONFIG_NOSYSTEM".into(), "1".into());
        // The interpreter of this checkout has a TOML reader; an old system python3 may not.
        let mut path = vec![root().join(".venv/bin")];
        if release {
            path.insert(0, tmp.join("dotfiles/bin"));
        }
        path.extend(env::split_paths(&env::var_os("PATH").unwrap()));
        vars.insert("PATH".into(), env::join_paths(path).unwrap());
        let planted = spec["planted"].as_array().unwrap();
        let this = Self {
            _tmp: dir,
            root: repo,
            env: vars,
            planted: planted.iter().map(joined).collect(),
            release,
        };
        this.git(&["init", "-q", "--template="]);
        put(&this.root.join(".git/info/exclude"), ".venv/\n");
        if release {
            this.git(&[
                "config",
                "core.hooksPath",
                tmp.join("hooks").to_str().unwrap(),
            ]);
        }
        this.commit();
        if release {
            this.sign(case);
        }
        this
    }

    fn output(&self, program: &str, args: &[&str], input: &str) -> Output {
        let mut child = Command::new(program)
            .current_dir(&self.root)
            .env_clear()
            .envs(&self.env)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A command that reads no input may close the pipe first.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        child.wait_with_output().unwrap()
    }

    /// The exit status and standard output of a readiness tool. Neither stream may hold a planted word.
    fn checked(&self, program: &str, args: &[&str], input: &str) -> (i32, String) {
        let out = self.output(program, args, input);
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let both = format!("{stdout}{}", String::from_utf8_lossy(&out.stderr)).to_lowercase();
        for planted in &self.planted {
            assert!(!both.contains(planted), "{args:?}: planted text in output");
        }
        let code = out.status.code().expect("a signal ended the tool");
        (code, stdout)
    }

    fn git(&self, args: &[&str]) {
        let identity = [
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
        ];
        let out = self.output("git", &[&identity[..], args].concat(), "");
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", "fixture"]);
    }

    fn sign(&self, case: &Value) {
        let (code, tree) = self.checked(TOOL, &["--tree-hash"], "");
        assert_eq!(code, 0, "--tree-hash: exit status");
        let mut body = String::from(HEADER);
        for sid in REVIEW {
            let left = match case["sign"].get(sid) {
                Some(value) => value.as_u64(),
                None => Some(0),
            };
            if let Some(left) = left {
                body += &format!("{sid} judge-1 2026-11-10 {left} {}\n", tree.trim());
            }
        }
        put(&self.root.join(SIGNATURES), &body);
        self.commit();
    }

    fn script(&self) -> (i32, Surfaces) {
        let mut args = vec!["scripts/public-readiness.sh"];
        if self.release {
            args.push("--release");
        }
        let (code, stdout) = self.checked("bash", &args, "");
        let lines: Vec<_> = stdout.lines().collect();
        let (_summary, surfaces) = lines.split_last().unwrap();
        assert_eq!(surfaces.len(), 22, "{stdout}");
        let surfaces = surfaces
            .iter()
            .map(|line| {
                let cells: Vec<_> = line.splitn(5, ' ').collect();
                let note = cells[4]
                    .strip_suffix(')')
                    .and_then(|label| label.rsplit_once(" ("))
                    .map_or("", |(_, note)| note);
                let count = cells[3].parse().unwrap();
                (cells[0].into(), (cells[2].into(), count, note.into()))
            })
            .collect();
        (code, surfaces)
    }

    fn native(&self, action: &str) -> Surfaces {
        let input = if action == "--pattern-check" {
            "plumbago"
        } else {
            ""
        };
        let (code, stdout) = self.checked(TOOL, &[action], input);
        let answer: Surfaces =
            serde_json::from_str(&stdout).unwrap_or_else(|_| panic!("{action}: no answer"));
        // The audit lets an unsigned review through. Every other action passes only a `pass`.
        let blocked = answer.values().any(|(status, _, _)| match action {
            "--audit" => status == "fail" || status == "error",
            _ => status != "pass",
        });
        assert_eq!(code, i32::from(blocked), "{action}: exit status");
        answer
    }
}

/// The `release-tree` action that answers one surface in one mode.
fn action(sid: &str, release: bool) -> Option<&'static str> {
    match sid {
        "S7" if release => Some("--review-status"),
        "S3" | "S7" | "S11" | "S13" | "S21" => Some("--audit"),
        "S1" if release => Some("--pattern-check"),
        "S2" | "S14" if release => Some("--owner-guards"),
        "S4" | "S5" | "S6" | "S8" | "S9" | "S18" if release => Some("--review-status"),
        "S16" | "S20" if release => Some("--owner-words"),
        _ => None,
    }
}

/// Each case: the exit status of the script, then the recorded surfaces.
fn verdicts() -> BTreeMap<String, (i32, Surfaces)> {
    serde_json::from_str(VERDICTS).unwrap()
}

#[test]
fn every_planted_fault_gets_the_recorded_answer_from_the_script_and_from_rust() {
    let spec: Value = serde_json::from_str(FAULTS).unwrap();
    let recorded = verdicts();
    let cases = spec["cases"].as_array().unwrap();
    assert_eq!(cases.len(), recorded.len(), "record the answers again");
    for case in cases {
        let id = case["id"].as_str().unwrap();
        let repo = Repo::build(&spec, case);
        let (code, script) = repo.script();
        let (want_code, wanted) = &recorded[id];
        assert_eq!(code, *want_code, "{id}: the exit status of the script");
        let mut answers = BTreeMap::new();
        for (sid, want) in wanted {
            assert_eq!(&script[sid], want, "{id} {sid}: the script");
            if UNPORTED_CASES.contains(&id) {
                continue;
            }
            let Some(action) = action(sid, repo.release) else {
                continue;
            };
            let answer = answers.entry(action).or_insert_with(|| repo.native(action));
            assert_eq!(&answer[sid], want, "{id} {sid}: {action}");
        }
        if id == "s3-release-account" {
            // Delete this with the case's `UNPORTED_CASES` row when Rust reads the login name.
            assert_ne!(repo.native("--audit")["S3"], wanted["S3"]);
        }
    }
}

#[test]
fn each_check_has_a_fault_and_the_workflows_keep_the_script_while_a_check_is_missing() {
    let caught: BTreeSet<String> = verdicts()
        .iter()
        .filter(|(id, _)| *id != "broken-exclusion-list")
        .flat_map(|(_, (_, surfaces))| surfaces)
        .filter(|(_, (status, _, _))| status == "fail")
        .map(|(sid, _)| sid.clone())
        .collect();
    // S12, S15 and S19 are release-day rows: the script has no check for them.
    let want: BTreeSet<String> = (1..=22)
        .filter(|n| ![12, 15, 19].contains(n))
        .map(|n| format!("S{n}"))
        .collect();
    assert_eq!(caught, want);
    for sid in &want {
        let ported = action(sid, true).is_some() || action(sid, false).is_some();
        assert_ne!(ported, UNPORTED.contains(&sid.as_str()), "{sid}");
    }
    // The release step runs only when a release is needed. No other condition may skip either step.
    for (name, job, command, when) in [
        (
            "public-readiness.yml",
            "public-readiness",
            "scripts/public-readiness.sh --released",
            None,
        ),
        (
            "release-on-need.yml",
            "release",
            r#"scripts/public-readiness.sh --released --tree "$SHA""#,
            Some("steps.plan.outputs.needed == 'true'"),
        ),
    ] {
        let workflow = fs::read_to_string(root().join(".github/workflows").join(name)).unwrap();
        // Read the parsed steps: the same text in a comment or a step name must not count.
        let yaml = YamlLoader::load_from_str(&workflow).unwrap();
        let steps = yaml[0]["jobs"][job]["steps"].as_vec().unwrap();
        let step = steps
            .iter()
            .find(|step| step["run"].as_str() == Some(command))
            .unwrap_or_else(|| {
                panic!("{name} left the script while {UNPORTED:?} have no Rust check")
            });
        match when {
            Some(when) => assert_eq!(step["if"].as_str(), Some(when), "{name}: if"),
            None => assert!(step["if"].is_badvalue(), "{name}: the step has an if"),
        }
        assert!(
            step["continue-on-error"].is_badvalue(),
            "{name}: the step may fail without failing the job"
        );
    }
}

#[test]
fn no_git_child_inherits_the_private_pattern() {
    let spec: Value = serde_json::from_str(FAULTS).unwrap();
    let cases = spec["cases"].as_array().unwrap();
    let case = cases.iter().find(|c| c["id"] == "clean-release").unwrap();
    let mut repo = Repo::build(&spec, case);
    let keys = [
        concat!("OSS_READINESS_", "INTERNAL_PATTERN"),
        "PUBLIC_READINESS_PATTERN",
        "PUBLIC_READINESS_PATTERN_FD",
        "PUBLIC_READINESS_PATTERN_FILE",
    ];
    // A `git` that writes down each call and any pattern variable, then runs the real one.
    let tmp = repo.root.parent().unwrap().to_path_buf();
    let log = tmp.join("git-calls");
    let mut path: Vec<_> = env::split_paths(&repo.env[&OsString::from("PATH")]).collect();
    let real = path.iter().map(|d| d.join("git")).find(|p| p.is_file());
    let seen: String = keys.iter().map(|k| format!("${{{k}+{k}}}")).collect();
    put(
        &tmp.join("spy/git"),
        &format!(
            "#!/bin/sh\necho \"$1 {seen}\" >>'{}'\nexec '{}' \"$@\"\n",
            log.display(),
            real.unwrap().display()
        ),
    );
    path.insert(0, tmp.join("spy"));
    repo.env
        .insert("PATH".into(), env::join_paths(path).unwrap());
    for key in keys {
        repo.env.insert(key.into(), "plumbago".into());
    }
    for action in [
        "--release-tree-id",
        "--pattern-check",
        "--owner-guards",
        "--owner-words",
    ] {
        let (code, _) = repo.checked(TOOL, &[action], "zzzabsent");
        assert_eq!(code, 0, "{action}: exit status");
    }
    let calls = fs::read_to_string(log).unwrap();
    let mut names = BTreeSet::new();
    for call in calls.lines() {
        let (name, inherited) = call.split_once(' ').unwrap();
        assert_eq!(inherited, "", "git {name} inherited a pattern variable");
        names.insert(name);
    }
    for name in ["cat-file", "diff", "grep", "log", "read-tree", "write-tree"] {
        assert!(names.contains(name), "git {name} did not run");
    }
}
