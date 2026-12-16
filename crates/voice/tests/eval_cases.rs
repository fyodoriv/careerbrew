//! Differential eval controls use scratch paths and no live model.
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const SCRIPT: &str = r#"
import json,os,sys,runpy,subprocess
from pathlib import Path
from careerbrew import paths
runner=runpy.run_path("evals/run.py")
paths.REPO_ROOT=Path(os.environ["CAREERBREW_RUST23_REPO"]).resolve()
if sys.argv[1]=="--list":
    print(json.dumps(runner["load_cases"](),default=str))
elif sys.argv[1]=="--cli":
    import careerbrew.cli
    def fake(args):
        print(subprocess.check_output([sys.argv[2],*args],text=True),end="")
    careerbrew.cli.main=fake
    sys.exit(runner["run_all"]())
else:
    sys.exit(runner["main"](sys.argv[1:]))
"#;

fn run(root: &Path, tmp: &Path, args: &[&str]) -> [Output; 2] {
    let mut python = Command::new(Path::new(ROOT).join(".venv/bin/python"));
    python.args(["-c", SCRIPT]);
    [python, Command::new(env!("CARGO_BIN_EXE_eval-cases"))].map(|mut cmd| {
        cmd.current_dir(ROOT)
            .args(args)
            .env("CAREERBREW_RUST23_REPO", root)
            .env("CAREERBREW_HOME", tmp.join("private"))
            .env("HOME", tmp)
            .env("EVALS_LABELS", tmp.join("labels.jsonl"))
            .env("EVALS_CACHE", tmp.join("cache"))
            .env_remove("EVALS_LLM")
            .env_remove("EVALS_LLM_URL")
            .output()
            .unwrap()
    })
}

#[test]
fn case_stream_and_merge_overrides() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("evals/cases")).unwrap();
    fs::write(root.join("evals/cases/example.yaml"),"id: first\nbase: &base {a: 1}\nitem: {<<: *base, a: 2}\n---\nid: second\nfirst: &first {a: 1, b: 2}\nsecond: &second {a: 3, c: 4}\nitem: {<<: [*first, *second], b: 5}\n").unwrap();
    for repo in [root, Path::new(ROOT)] {
        let [a, b] = run(repo, root, &["--list"]).map(|out| {
            assert!(out.status.success(), "{out:?}");
            serde_json::from_slice::<Value>(&out.stdout).unwrap()
        });
        assert_eq!(a, b);
    }
}

#[test]
fn duplicate_keys_nested_merges_and_unsafe_tags() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("evals/cases")).unwrap();
    for input in [
        "id: first\nid: second\n",
        "expect: [first]\nexpect: [second]\n",
        "metadata:\n  k: first\n  k: second\n",
        "base: &base {a: 1}\nitem: {<<: *base, a: 2, a: 3}\n",
        "item: !!python/object/apply:os.system ['unused']\n",
    ] {
        fs::write(root.join("evals/cases/example.yaml"), input).unwrap();
        let [a, b] = run(root, root, &["--list"]);
        assert!(!a.status.success() && !b.status.success());
        let message = String::from_utf8(b.stdout).unwrap();
        assert!(message.contains("example.yaml: line"), "{message}");
        if input.starts_with("id:") {
            assert!(message.contains("line 2: found duplicate key"), "{message}");
        }
    }
}

#[test]
fn label_and_agreement_refusals() {
    let tmp = tempfile::tempdir().unwrap();
    for args in [
        &["show", "no-such-case"][..],
        &["agreement"],
        &["label", "start-session-proposes-one-step", "pass"],
    ] {
        let [a, b] = run(Path::new(ROOT), tmp.path(), args);
        assert_eq!(
            a.status.code(),
            Some(match args[0] {
                "show" => 2,
                "agreement" => 0,
                _ => 1,
            })
        );
        assert_eq!(a, b);
    }
    fs::write(tmp.path().join("labels.jsonl"), "{}\n").unwrap();
    let [a, b] = run(Path::new(ROOT), tmp.path(), &["agreement"]);
    assert_eq!(a, b);
}

#[test]
fn synthetic_cli_setup_safety_and_failure_output() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("evals/cases")).unwrap();
    let folder = root.join("skills/careerbrew-best-practices");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("SKILL.md"),"---\nname: careerbrew-best-practices\ndescription: Use when needed. Don't use otherwise.\n---\n## Iterate\n").unwrap();
    fs::write(folder.join("LESSONS.md"), "").unwrap();
    let stub = root.join("stub");
    fs::write(&stub,"#!/bin/sh\nset -eu\ntest \"$CAREERBREW_EVENTS\" = off\ntest \"$CAREERBREW_LLM\" = off\nif [ \"$1\" = init ]; then mkdir \"$CAREERBREW_HOME\"; else test -d \"$CAREERBREW_HOME\"; fi\necho \"$1\"\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    let base="id: action\nskill: careerbrew-best-practices\nshould: act\nsetup: [init]\ncli: [run]\nexpect_regex: 'init\\s+run'\n---\nid: refrain\nskill: careerbrew-best-practices\nshould: refrain\ninput: synthetic\nexpect: [stop]\n";
    for fault in [
        "",
        "pattern",
        "HOME",
        "EVENTS",
        "LLM",
        "KEY_FILE",
        "BACKUP_DIRS",
        "PAIR_KEY_FILE",
    ] {
        let yaml = match fault {
            "" => base.to_owned(),
            "pattern" => base.replace("init\\s+run", "absent"),
            key => format!("env: {{CAREERBREW_{key}: blocked}}\n{base}"),
        };
        fs::write(root.join("evals/cases/example.yaml"), yaml).unwrap();
        let [a, b] = run(root, root, &["--cli", stub.to_str().unwrap()]);
        assert_eq!(a.status.code(), Some(i32::from(!fault.is_empty())), "{a:?}");
        assert_eq!(a, b, "{fault}");
    }
    for (pattern, text, expected) in [
        (r"^\[\]$", "[]\\n", 0),
        (r"^\[\]$", "[]", 0),
        (r"^\[\]$", "[]\\n\\n", 1),
        (r"^\[\]$", "[]\\nextra", 1),
        (r"^cost\$$", "cost$\\n", 0),
        (r"^cost\$", "cost\\n", 1),
    ] {
        let yaml = base
            .replace("setup: [init]\n", "")
            .replace(r"init\s+run", pattern);
        fs::write(root.join("evals/cases/example.yaml"), yaml).unwrap();
        fs::write(&stub, format!("#!/bin/sh\nprintf '{text}'\n")).unwrap();
        let [a, b] = run(root, root, &["--cli", stub.to_str().unwrap()]);
        assert_eq!(a.status.code(), Some(expected), "{pattern} {text:?}");
        assert_eq!(b, a, "{pattern} {text:?}");
    }
}

#[test]
fn shown_answer_label_and_cached_agreement() {
    use careerbrew_voice::http::Fixture;
    use serde_json::json;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut python = Command::new(Path::new(ROOT).join(".venv/bin/python"));
    python.args(["-c", SCRIPT]);
    let id = "start-session-proposes-one-step";
    let [a, b] = [python, Command::new(env!("CARGO_BIN_EXE_eval-cases"))].map(|mut base| {
        let replies = [
            "synthetic answer",
            r#"{"verdict":"PASS","evidence":"fixture"}"#,
            r#"{"verdict":"FAIL","evidence":"fixture"}"#,
        ]
        .map(|content| {
            (
                200u16,
                json!({"choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":content}}]})
                    .to_string()
                    .into_bytes(),
            )
        });
        let server = Fixture::start(replies.to_vec()).unwrap();
        let labels = root.join("labels.jsonl");
        let cache = root.join("cache");
        base.current_dir(ROOT)
            .env("CAREERBREW_RUST23_REPO", ROOT)
            .env("HOME", root)
            .env("CAREERBREW_HOME", root.join("private"))
            .env("CAREERBREW_NOW", "2026-10-22T10:00")
            .env("EVALS_LABELS", &labels)
            .env("EVALS_CACHE", &cache)
            .env("EVALS_LLM_URL", server.url());
        let mut results = vec![];
        for args in [
            &["show", id][..],
            &["label", id, "pass"],
            &["agreement"],
            &["agreement"],
        ] {
            let mut cmd = Command::new(base.get_program());
            cmd.args(base.get_args()).args(args).current_dir(ROOT);
            for (key, value) in base.get_envs() {
                cmd.env(key, value.unwrap());
            }
            let out = cmd.output().unwrap();
            assert!(out.status.success(), "{out:?}");
            results.push(out);
        }
        assert_eq!(server.seen().len(), 3);
        let row: Value = serde_json::from_slice(&fs::read(&labels).unwrap()).unwrap();
        fs::remove_file(labels).unwrap();
        fs::remove_dir_all(cache).unwrap();
        (results, row)
    });
    assert_eq!(a, b);
}
