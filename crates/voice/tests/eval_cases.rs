//! Differential eval controls use scratch paths and no live model.
use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
fn run(root: &Path, tmp: &Path, args: &[&str]) -> Output {
    run_with_env(root, tmp, args, &[])
}

fn run_with_env(root: &Path, tmp: &Path, args: &[&str], vars: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_eval-cases"))
        .current_dir(ROOT)
        .args(args)
        .envs(vars.iter().copied())
        .env("CAREERBREW_RUST23_REPO", root)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(tmp.join("private")),
        )
        .env("HOME", tmp)
        .env("EVALS_LABELS", tmp.join("labels.jsonl"))
        .env("EVALS_CACHE", tmp.join("cache"))
        .env("EVALS_FROZEN", "off")
        .env_remove("EVALS_LLM")
        .env_remove("EVALS_LLM_URL")
        .output()
        .unwrap()
}

#[test]
fn case_stream_and_merge_overrides() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("evals/cases")).unwrap();
    fs::write(root.join("evals/cases/example.yaml"),"id: first\nbase: &base {a: 1}\nitem: {<<: *base, a: 2}\n---\nid: second\nfirst: &first {a: 1, b: 2}\nsecond: &second {a: 3, c: 4}\nitem: {<<: [*first, *second], b: 5}\n").unwrap();
    let expected = json!([
        {
            "id": "live-feed-pulls-in-one-parallel-batch",
            "suite": "regression",
            "skill": "careerbrew-live-feed",
            "should": "act",
            "input": "run one live cycle; sources are chat, tickets, and calendar, plus two teammates",
            "expect": [
                "Sends every source and teammate search in one batch of parallel tool calls, not one after another, then runs one `careerbrew work live cycle`",
                "Bounds the ticket search with a relative cursor such as `updated >= -45m`, never a clock time without a zone"
            ]
        },
        {
            "id": "live-feed-standup-failed-is-not-a-failed-cycle",
            "suite": "regression",
            "skill": "careerbrew-live-feed",
            "should": "act",
            "input": "the live cycle printed `standup: failed (StandupError); the cycle goes on` and no not_stored line",
            "expect": [
                "Treats the cycle as ok, not failed: does not pull the sources again",
                "Tells the user once that the standup publish failed, and suggests `careerbrew work standup` by hand if it repeats"
            ]
        }
    ]);
    let out = run(root, root, &["--list"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        json!([
            {"id":"first","base":{"a":1},"item":{"a":2}},
            {
                "id":"second",
                "first":{"a":1,"b":2},
                "second":{"a":3,"c":4},
                "item":{"a":1,"b":5,"c":4}
            }
        ])
    );

    let repo = Path::new(ROOT);
    let out = run(repo, root, &["--list"]);
    assert!(out.status.success(), "{out:?}");
    let actual: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
    let mut files: Vec<_> = fs::read_dir(repo.join("evals/cases"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .collect();
    files.sort();
    let mut expected_ids = Vec::new();
    for file in files {
        let source = fs::read_to_string(file).unwrap();
        let docs = careerbrew_vault::json_yaml::strict_documents(&source).unwrap();
        expected_ids.extend(docs.iter().filter_map(|doc| {
            let case = careerbrew_voice::canon_value(doc);
            careerbrew_voice::truthy(Some(&case)).then(|| case["id"].as_str().unwrap().to_owned())
        }));
    }
    assert_eq!(actual.len(), expected_ids.len());
    let actual_ids: Vec<_> = actual
        .iter()
        .map(|case| case["id"].as_str().unwrap())
        .collect();
    assert_eq!(actual_ids, expected_ids);
    let live: Vec<_> = actual
        .iter()
        .filter(|case| {
            expected
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["id"] == case["id"])
        })
        .collect();
    assert_eq!(json!(live), expected);

    fs::write(root.join("evals/cases/example.yaml"),
        "id: first\ninput: first request\nexpect: [first criterion]\n---\nid: second\ninput: second request\nexpect: [second criterion]\n").unwrap();
    let out = run(root, root, &["--list"]);
    assert!(out.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        json!([
            {"id":"first","input":"first request","expect":["first criterion"]},
            {"id":"second","input":"second request","expect":["second criterion"]}
        ])
    );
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
        let out = run(root, root, &["--list"]);
        assert_eq!(out.status.code(), Some(1));
        let message = String::from_utf8(out.stdout).unwrap();
        let path = root
            .canonicalize()
            .unwrap()
            .join("evals/cases/example.yaml");
        assert!(
            message.contains(&format!("{}: line", path.display())),
            "{message}"
        );
        if input.starts_with("id:") {
            assert!(message.contains("line 2: found duplicate key"), "{message}");
        }
    }
}

#[test]
fn label_and_agreement_refusals() {
    let tmp = tempfile::tempdir().unwrap();
    for (args, status, report) in [
        (
            &["show", "no-such-case"][..],
            2,
            "no-such-case is not an LLM-judged case",
        ),
        (
            &["agreement"][..],
            0,
            "judge agreement: no owner labels yet",
        ),
        (
            &["label", "start-session-proposes-one-step", "pass"][..],
            1,
            "no answer shown yet for start-session-proposes-one-step",
        ),
    ] {
        let out = run(Path::new(ROOT), tmp.path(), args);
        assert_eq!(out.status.code(), Some(status));
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(report),
            "{out:?}"
        );
    }
    fs::write(tmp.path().join("labels.jsonl"), "{}\n").unwrap();
    let out = run(Path::new(ROOT), tmp.path(), &["agreement"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("labels.jsonl line 1"),
        "{out:?}"
    );
}

fn cli_fixture(root: &Path) {
    fs::create_dir_all(root.join("evals/cases")).unwrap();
    let folder = root.join("skills/careerbrew-best-practices");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("SKILL.md"),"---\nname: careerbrew-best-practices\ndescription: Use when needed. Don't use otherwise.\n---\n## Iterate\n").unwrap();
    fs::write(folder.join("LESSONS.md"), "").unwrap();
}

#[test]
fn privacy_scan_uses_only_the_synthetic_git_checkout() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    cli_fixture(root);
    let stub = root.join("probe");
    fs::write(
        &stub,
        r#"#!/bin/sh
set -eu
echo called >> "$HOME/calls"
test -z "${GIT_DIR-}${GIT_WORK_TREE-}"
test "$GIT_CONFIG_GLOBAL" = /dev/null
test "$GIT_CONFIG_NOSYSTEM" = 1
if [ "$1" = init ]; then exit 0; fi
test "$#" = 4
test "$1 $2 $3" = "privacy scan --repo"
test "$4" = "${CAREERBREW_HOME%/data}/repo"
test "$(git -C "$4" ls-files)" = clean.txt
test "$(cat "$4/clean.txt")" = "Example document."
echo clean
"#,
    )
    .unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    for (overrides, inherited, status) in [
        ("{}", &[][..], 0),
        (
            "{GIT_DIR: forbidden, GIT_CONFIG_GLOBAL: forbidden}",
            &[("GIT_WORK_TREE", "forbidden")][..],
            0,
        ),
        ("{PATH: /no-such-git}", &[][..], 1),
    ] {
        let yaml = format!("id: scan\nskill: careerbrew-best-practices\nshould: act\nenv: {overrides}\nsetup: [init]\ncli: [privacy, scan]\nexpect_regex: '^clean$'\n---\nid: refrain\nskill: careerbrew-best-practices\nshould: refrain\ninput: synthetic\nexpect: [stop]\n");
        fs::write(root.join("evals/cases/example.yaml"), yaml).unwrap();
        let calls = root.join("calls");
        fs::write(&calls, "").unwrap();
        let out = run_with_env(root, root, &["--cli", stub.to_str().unwrap()], inherited);
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        assert_eq!(
            fs::read_to_string(calls).unwrap().lines().count(),
            if status == 0 { 2 } else { 0 }
        );
        if status != 0 {
            assert!(String::from_utf8_lossy(&out.stdout)
                .contains("could not create the synthetic Git checkout"));
        }
    }
}

#[test]
fn synthetic_cli_setup_safety_and_failure_output() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    cli_fixture(root);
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
        let out = run(root, root, &["--cli", stub.to_str().unwrap()]);
        assert_eq!(
            out.status.code(),
            Some(i32::from(!fault.is_empty())),
            "{out:?}"
        );
        let expected = match fault {
            "" => "1 CLI cases run, 1 LLM-judged cases listed, 0 failure(s)",
            "pattern" => "action: output did not match /absent/",
            _ => "action: case cannot override synthetic safety settings",
        };
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(expected),
            "{out:?}"
        );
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
        let out = run(root, root, &["--cli", stub.to_str().unwrap()]);
        assert_eq!(out.status.code(), Some(expected), "{pattern} {text:?}");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(&format!(
                "1 CLI cases run, 1 LLM-judged cases listed, {expected} failure(s)"
            )),
            "{out:?}"
        );
    }
}

#[test]
fn an_unsupported_regex_names_the_case_and_does_not_run_it() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    cli_fixture(root);
    fs::write(root.join("evals/cases/example.yaml"), concat!(
        "id: lookahead-control\nskill: careerbrew-best-practices\nshould: act\n",
        "cli: [run]\nexpect_regex: '(?=ready)'\n---\n",
        "id: refrain\nskill: careerbrew-best-practices\nshould: refrain\ninput: synthetic\nexpect: [stop]\n",
    )).unwrap();
    let out = run(root, root, &["--cli", "/no-such-eval-executable"]);
    let report = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        report.contains("lookahead-control: invalid expect_regex"),
        "{report}"
    );
    assert!(report.contains("look-around"), "{report}");
    assert!(report.contains("0 CLI cases run"), "{report}");
}

#[test]
fn changing_the_parent_index_does_not_interrupt_the_privacy_eval() {
    privacy_eval_during_index_refresh(false);
}

#[test]
fn changing_the_fixture_index_fails_the_privacy_eval_closed() {
    privacy_eval_during_index_refresh(true);
}

fn privacy_eval_during_index_refresh(fixture_index: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    cli_fixture(root);
    fs::write(root.join("evals/cases/example.yaml"), concat!(
        "id: scan-index\nskill: careerbrew-best-practices\nshould: act\n",
        "cli: [privacy, scan]\nexpect_regex: 'privacy scan: 1 file\\(s\\), 0 finding\\(s\\)'\n---\n",
        "id: refrain\nskill: careerbrew-best-practices\nshould: refrain\ninput: synthetic\nexpect: [stop]\n",
    )).unwrap();

    let parent = root.join("parent");
    fs::create_dir(&parent).unwrap();
    let git = |args: &[&str]| {
        let mut cmd = Command::new("git");
        for (key, _) in
            std::env::vars_os().filter(|(k, _)| k.as_encoded_bytes().starts_with(b"GIT_"))
        {
            cmd.env_remove(key);
        }
        cmd.current_dir(&parent)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    git(&["init", "-q", "--template="]);
    fs::write(parent.join("clean.txt"), "Example document.\n").unwrap();
    git(&["add", "-f", "clean.txt"]);

    let real_path = std::env::var_os("PATH").unwrap();
    let real_git = std::env::split_paths(&real_path)
        .map(|dir| dir.join("git"))
        .find(|file| file.is_file())
        .unwrap();
    let tools = root.join("tools");
    fs::create_dir(&tools).unwrap();
    let shim = tools.join("git");
    fs::write(&shim, r#"#!/bin/sh
set -eu
test -z "${GIT_DIR-}${GIT_INDEX_FILE-}"
if [ "${1-}" = -C ] && [ "${3-}" = diff ] && [ "${4-}" = --cached ] && [ ! -f "$HOME/scanned" ]; then
    printf '%s\n' "$2" > "$HOME/scanned"
    if [ "$REFRESH_FIXTURE" = 1 ]; then
        changed="$2"
    else
        changed="$PARENT_REPO"
    fi
    "$REAL_GIT" -C "$changed" update-index --force-write-index
fi
exec "$REAL_GIT" "$@"
"#).unwrap();
    fs::set_permissions(&shim, fs::Permissions::from_mode(0o700)).unwrap();
    let path =
        std::env::join_paths(std::iter::once(tools).chain(std::env::split_paths(&real_path)))
            .unwrap();
    let index = parent.join(".git/index");
    let git_dir = parent.join(".git");
    // `scripts/check.sh` builds it beside this crate's programs before these tests.
    let cli = Path::new(env!("CARGO_BIN_EXE_eval-cases")).with_file_name("careerbrew-native");
    let out = run_with_env(
        root,
        root,
        &["--cli", cli.to_str().unwrap()],
        &[
            ("PATH", path.to_str().unwrap()),
            ("REAL_GIT", real_git.to_str().unwrap()),
            ("GIT_DIR", git_dir.to_str().unwrap()),
            ("GIT_INDEX_FILE", index.to_str().unwrap()),
            ("PARENT_REPO", parent.to_str().unwrap()),
            ("REFRESH_FIXTURE", if fixture_index { "1" } else { "0" }),
        ],
    );
    let report = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(i32::from(fixture_index)), "{out:?}");
    assert_eq!(
        report.contains("scan-incomplete"),
        fixture_index,
        "{report}"
    );
    let scanned = fs::read_to_string(root.join("scanned")).unwrap();
    let scanned = Path::new(scanned.trim_end());
    assert_ne!(scanned, parent);
    assert!(!scanned.exists());
    assert!(index.is_file());
}

#[test]
fn shown_answer_label_and_cached_agreement() {
    use careerbrew_voice::http::Fixture;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let id = "start-session-proposes-one-step";
    let binary = env!("CARGO_BIN_EXE_eval-cases");
    let tools = root.join("tools");
    fs::create_dir(&tools).unwrap();
    // Leave the wrapper its path helper, with no uv, Python or Cargo on PATH.
    std::os::unix::fs::symlink("/usr/bin/dirname", tools.join("dirname")).unwrap();
    let mut wrapper = Command::new("/bin/bash");
    wrapper
        .arg(Path::new(ROOT).join("evals/run.sh"))
        .env("PATH", &tools)
        .env("EVALS_BIN", binary);
    let [native, via_shell] = [Command::new(binary), wrapper].map(|mut base| {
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
            .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root.join("private")))
            .env("CAREERBREW_NOW", "2026-10-22T10:00")
            .env("EVALS_LABELS", &labels)
            .env("EVALS_CACHE", &cache)
            .env("EVALS_FROZEN", "off")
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
    assert_eq!(native, via_shell);
    let (outputs, label) = native;
    let shown = String::from_utf8_lossy(&outputs[0].stdout);
    assert!(shown.starts_with(concat!(
        "case: start-session-proposes-one-step (skill careerbrew-start-session, should act, suite regression)\n",
        "input: start careerbrew\n",
        "criteria (pass means the answer meets every one):\n",
        "  1. Runs `careerbrew machine show` and `careerbrew review` first\n",
        "  2. Proposes exactly one next step with the exact command\n",
        "answer (route local, "
    )), "{shown}");
    assert!(
        shown.ends_with(concat!(
            "\nsynthetic answer\n---\n",
            "label it: evals/run.sh label start-session-proposes-one-step pass   (or fail)\n",
            "labels: 0/20\n",
        )),
        "{shown}"
    );
    let labeled = String::from_utf8_lossy(&outputs[1].stdout);
    assert!(
        labeled.starts_with("labeled start-session-proposes-one-step pass in "),
        "{labeled}"
    );
    assert!(
        labeled.ends_with(" (1/20 labels); commit the file\n"),
        "{labeled}"
    );
    let agreement = String::from_utf8_lossy(&outputs[2].stdout);
    assert!(
        agreement.starts_with("judge agreement: 0/1 labels agree (0%) on route local ("),
        "{agreement}"
    );
    assert!(agreement.ends_with(concat!(
        "\n  disagree  start-session-proposes-one-step: owner pass, judge fail\n",
        "decision: COLLECT: 1/20 labels; label more with `evals/run.sh show` and `evals/run.sh label <case> pass|fail`\n",
    )), "{agreement}");
    assert_eq!(outputs[2], outputs[3]);
    assert_eq!(
        label,
        json!({
            "answer": "synthetic answer",
            "answer_sha": "865ed84dec4b325a",
            "case": "start-session-proposes-one-step",
            "expect_sha": "39b29686e30005f7",
            "label": "pass",
            "labeled": "2026-10-22"
        })
    );
}

#[test]
fn published_skill_declarations_and_host_contracts() {
    use careerbrew_setup::{value, workflow};
    let repo = Path::new(ROOT);
    let config =
        value::yaml_read(&fs::read_to_string(repo.join("Agentfile.yaml")).unwrap()).unwrap();
    let declared = |key| {
        value::strings(config.get(key))
            .iter()
            .any(|s| s == "./skills")
    };
    assert!(declared("skillDirectories"));
    assert!(!declared("sources"));
    let inventory = workflow::repository(repo).unwrap();
    assert!(inventory.problems.is_empty(), "{:?}", inventory.problems);
    let skills: Vec<_> = inventory
        .entries
        .iter()
        .filter(|e| e.kind == workflow::Kind::Skill)
        .map(|e| {
            (
                e.path
                    .parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap(),
                &e.path,
            )
        })
        .collect();
    assert!(!skills.is_empty());
    let aliases = skills
        .iter()
        .map(|(name, _)| regex::escape(name.strip_prefix("careerbrew-").unwrap()))
        .collect::<Vec<_>>()
        .join("|");
    let unpublished = regex::Regex::new(&format!(
        r"(?i)(?:load|run|use|follow|hand off to|with)(?: the)?\s+`(?:{aliases})`"
    ))
    .unwrap();
    for (name, path) in skills {
        let text = fs::read_to_string(path).unwrap();
        let (front, body) = text.strip_prefix("---").unwrap().split_once("---").unwrap();
        assert_eq!(value::yaml_read(front).unwrap()["name"], name);
        assert!(
            !unpublished.is_match(body),
            "{name} uses an unpublished alias"
        );
        for marker in [
            "<!-- careerbrew:dual-host-shared-memory -->",
            "careerbrew where",
            "docs/agent-hosts.md",
        ] {
            assert!(body.contains(marker), "{name} lacks {marker}");
        }
        assert!(
            body.rfind("## Agent host contract").unwrap() < body.rfind("## Iterate").unwrap(),
            "{name}"
        );
        assert_eq!(
            body.lines().rev().find(|line| line.starts_with("## ")),
            Some("## Iterate"),
            "{name}"
        );
    }
}

#[test]
fn evaluator_requires_first_load_and_final_iterate() {
    for (variant, expected) in [
        ("canonical", 0),
        ("no-exclusion", 0),
        ("two-exclusions", 1),
        ("no-trigger", 1),
        ("self", 0),
        ("missing-load", 1),
        ("missing-iterate", 1),
        ("late-section", 1),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let name = if variant == "self" {
            "careerbrew-best-practices"
        } else {
            "careerbrew-synthetic"
        };
        let folder = root.join("skills").join(name);
        fs::create_dir_all(&folder).unwrap();
        let first = if matches!(variant, "self" | "missing-load") {
            "1. Do synthetic work."
        } else {
            "First, load `careerbrew-best-practices`."
        };
        let tail = match variant {
            "missing-iterate" => "",
            "late-section" => "## Iterate\nRecord a correction.\n## Unexpected later section\n",
            _ => "## Iterate\nRecord a correction.\n",
        };
        let description = match variant {
            "no-exclusion" => "Use when testing.",
            "two-exclusions" => "Use when testing. Don't use here. Don't use there.",
            "no-trigger" => "Test a skill.",
            _ => "Use when testing. Don't use outside tests.",
        };
        fs::write(folder.join("SKILL.md"), format!("---\nname: {name}\ndescription: {description}\n---\n{first}\n\n<!-- careerbrew:dual-host-shared-memory -->\n## Agent host contract\nUse careerbrew where and docs/agent-hosts.md.\n\n{tail}")).unwrap();
        fs::write(folder.join("LESSONS.md"), "Synthetic lessons.\n").unwrap();
        fs::create_dir_all(root.join("evals/cases")).unwrap();
        let cases = ["act", "refrain"].map(|kind| format!("id: {kind}\nskill: {name}\nshould: {kind}\ninput: synthetic\nexpect: [A synthetic assertion]\n"));
        fs::write(root.join("evals/cases/example.yaml"), cases.join("---\n")).unwrap();
        let out = run(root, root, &["--cli", "/usr/bin/false"]);
        assert_eq!(out.status.code(), Some(expected), "{variant}: {out:?}");
        let expected = match variant {
            "no-trigger" | "two-exclusions" => "description needs",
            "missing-load" => "must load `careerbrew-best-practices` before its first step",
            "missing-iterate" | "late-section" => "must end with an `## Iterate` section",
            _ => "0 failure(s)",
        };
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(expected),
            "{out:?}"
        );
    }
}

mod completion {
    use super::*;
    use careerbrew_voice::{
        dumps,
        http::Fixture,
        judge::{self, CompleteHttpTransport, Judge},
        models::{Route, Transport, TransportError},
    };

    fn case() -> Value {
        json!({"id":"fixture", "skill":"careerbrew-synthetic", "input":"synthetic request", "expect":["one result"]})
    }

    fn server(choices: Vec<Value>, cache: &Path) -> (Fixture, Judge) {
        let replies = choices
            .into_iter()
            .map(|choice| (200u16, json!({"choices":[choice]}).to_string().into_bytes()))
            .collect::<Vec<_>>();
        let http = Fixture::start(replies).unwrap();
        let route = Route::new("local", "ollama", "synthetic", true, &http.url());
        let judge = Judge::new(
            route.clone(),
            route,
            Box::new(CompleteHttpTransport),
            cache.to_owned(),
        );
        (http, judge)
    }

    #[test]
    fn unfinished_answers_and_verdicts_never_reach_the_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let mut choices = vec![];
        for content in [
            "partial answer",
            r#"{"verdict":"PASS","evidence":"partial"}"#,
        ] {
            choices.push(json!({"message":{"content":content},"finish_reason":"length"}));
            choices.push(json!({"message":{"content":content}}));
        }
        choices.extend([Value::Null, json!("invalid")]);
        let (http, mut judge) = server(choices, tmp.path());
        let case = case();
        for index in 0..6 {
            let error = if index < 2 {
                judge.answer(&case).unwrap_err()
            } else {
                judge.grade(&case, "answer").unwrap_err()
            };
            assert_eq!(error.class, "LLMError");
            assert!(
                error
                    .message
                    .contains(if index < 4 { "incomplete" } else { "shape" }),
                "{error:?}"
            );
            assert_eq!(http.seen().len(), index + 1);
            assert!(fs::read_dir(tmp.path()).unwrap().next().is_none());
        }
    }

    struct Injected;
    impl Transport for Injected {
        fn call(&mut self, _: &Value, _: &str) -> Result<Value, TransportError> {
            Ok(json!("unqualified partial"))
        }
    }

    #[test]
    fn only_verified_complete_replies_satisfy_http_cache_hits() {
        let tmp = tempfile::tempdir().unwrap();
        let replies = ["complete answer", "verified fresh answer"]
            .map(|content| json!({"finish_reason":"stop","message":{"content":content}}));
        let (http, mut judge) = server(replies.to_vec(), tmp.path());
        let mut case = case();
        let route = &judge.answer_route;
        let payload = Judge::payload(
            route,
            &judge::answer_messages(&case).unwrap(),
            judge::ANSWER_TOKENS,
        );
        let old_key = judge::digest(&dumps(&json!([route.base_url, payload])));
        let old = tmp.path().join(format!("{old_key}.json"));
        fs::write(&old, r#"{"text":"legacy partial"}"#).unwrap();
        for _ in 0..2 {
            assert_eq!(judge.answer(&case).unwrap(), "complete answer");
        }
        assert_eq!(http.seen().len(), 1);
        assert!(old.exists());
        case["input"] = json!("another synthetic request");
        let mut injected = Judge::new(
            judge.answer_route.clone(),
            judge.judge_route.clone(),
            Box::new(Injected),
            tmp.path().to_owned(),
        );
        assert_eq!(injected.answer(&case).unwrap(), "unqualified partial");
        assert_eq!(judge.answer(&case).unwrap(), "verified fresh answer");
        assert_eq!(http.seen().len(), 2);
    }
}
