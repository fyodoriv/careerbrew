//! Gate selection and runner policy. Each case owns its scratch scripts and logs.
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output, Stdio},
    time::Duration,
};
use tempfile::{tempdir, TempDir};
use wait_timeout::ChildExt;
use yaml_rust2::{Yaml, YamlLoader};

#[path = "gate_selection/inputs.rs"]
mod inputs;
#[path = "gate_selection/workflows.rs"]
mod workflows;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn yaml(text: &str) -> Yaml {
    let mut docs = YamlLoader::load_from_str(text).unwrap();
    assert_eq!(docs.len(), 1);
    docs.pop().unwrap()
}

fn executable(file: &Path, body: &str) {
    fs::write(file, body).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

fn command(dir: &Path, name: &str) -> Command {
    let mut cmd = Command::new(name);
    cmd.current_dir(dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir)
        .env("LC_ALL", "C");
    cmd
}

fn run(cmd: &mut Command, seconds: u64) -> Output {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if child
        .wait_timeout(Duration::from_secs(seconds))
        .unwrap()
        .is_none()
    {
        let _ = child.kill();
        child.wait().unwrap();
        panic!("timeout running {cmd:?}");
    }
    child.wait_with_output().unwrap()
}

fn success(out: Output) -> String {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn fixture() -> TempDir {
    let dir = tempdir().unwrap();
    let repo = dir.path();
    fs::create_dir(repo.join("scripts")).unwrap();
    for name in ["scripts/check.sh", "scripts/e2e.sh"] {
        fs::copy(root().join(name), repo.join(name)).unwrap();
    }
    executable(&repo.join("scripts/input-key.sh"), "#!/bin/sh\necho key\n");
    executable(
        &repo.join("scripts/check-docs.sh"),
        "#!/bin/sh\necho docs >> ran\n",
    );
    success(command(repo, "git").args(["init", "-q"]).output().unwrap());
    dir
}

#[test]
fn gate_calls_queue_once_and_queries_never_queue() {
    for (script, args, error) in [
        ("check", vec!["fast"], "web/node_modules is missing"),
        ("e2e", vec![], "no tests/e2e"),
    ] {
        for queue in ["available", "held", "absent", "query"] {
            let dir = tempdir().unwrap();
            let repo = dir.path();
            fs::create_dir(repo.join("gate scripts")).unwrap();
            let entry = repo.join(format!("gate scripts/{script}.sh"));
            fs::copy(root().join(format!("scripts/{script}.sh")), &entry).unwrap();
            fs::create_dir(repo.join("web")).unwrap();
            fs::write(repo.join("web/package.json"), "").unwrap();
            let log = repo.join("calls");
            if queue != "absent" {
                executable(
                    &repo.join("heavy-run"),
                    r#"#!/bin/sh
printf "%s\n" "$@" >> "$QUEUE_LOG"
export HEAVY_RUN_HELD=1
exec "$@"
"#,
                );
            }
            let mut cmd = command(repo, entry.to_str().unwrap());
            cmd.env("PATH", format!("{}:/usr/bin:/bin", repo.display()))
                .env("QUEUE_LOG", &log);
            if queue == "held" {
                cmd.env("HEAVY_RUN_HELD", "1");
            }
            if queue == "query" {
                assert!(success(run(cmd.arg("--help"), 5)).contains("Usage"));
                if script == "check" {
                    let text = success(run(
                        command(repo, entry.to_str().unwrap())
                            .env("PATH", format!("{}:/usr/bin:/bin", repo.display()))
                            .env("QUEUE_LOG", &log)
                            .args(["inputs", "unit"]),
                        5,
                    ));
                    assert!(text.contains("unit\t"));
                }
            } else {
                let out = run(cmd.args(&args), 5);
                assert_eq!(out.status.code(), Some(1), "{out:?}");
                assert!(
                    String::from_utf8_lossy(&out.stderr).contains(error),
                    "{out:?}"
                );
            }
            if queue == "available" {
                let expected = std::iter::once(entry.to_str().unwrap())
                    .chain(args.iter().copied())
                    .collect::<Vec<_>>();
                assert_eq!(
                    fs::read_to_string(log).unwrap().lines().collect::<Vec<_>>(),
                    expected
                );
            } else {
                assert!(!log.exists());
            }
        }
    }
}

#[test]
fn step_filter_runs_only_known_names_and_stops_at_children() {
    let dir = fixture();
    let repo = dir.path();
    let check = |steps: &str| {
        run(
            command(repo, "bash")
                .arg("scripts/check.sh")
                .env("CHECK_STEPS", steps)
                .env("NO_CACHE", "1")
                .env("CHECK_OFFLINE", "1"),
            60,
        )
    };
    let out = check("docs");
    assert!(!String::from_utf8_lossy(&out.stderr).contains("learnings"));
    let stdout = success(out);
    assert!(stdout.contains("check.sh: steps docs passed") && !stdout.contains("learnings"));
    assert_eq!(fs::read_to_string(repo.join("ran")).unwrap(), "docs\n");
    let bad = check("docs unti");
    assert_eq!(bad.status.code(), Some(1));
    let err = String::from_utf8_lossy(&bad.stderr);
    assert!(err.contains("unti") && err.contains("did not run"));
    executable(
        &repo.join("scripts/check-docs.sh"),
        "#!/bin/sh\necho \"${CHECK_STEPS-unset}\" > ran\n",
    );
    success(check("docs"));
    assert_eq!(fs::read_to_string(repo.join("ran")).unwrap(), "unset\n");
}

fn shard(stories: &[(&str, &str)], share: &str) -> Vec<String> {
    let dir = fixture();
    let repo = dir.path();
    fs::create_dir_all(repo.join("tests/e2e")).unwrap();
    for (name, head) in stories {
        fs::write(repo.join(format!("tests/e2e/us-{name}.sh")),format!("#!/bin/sh\n{head}\ntest \"${{E2E_SHARD-unset}}\" = unset || exit 3\necho {name} >> ran\n")).unwrap();
    }
    let out = run(
        command(repo, "bash")
            .arg("scripts/e2e.sh")
            .env("E2E_JOBS", "2")
            .env("E2E_SHARD", share),
        60,
    );
    if ["0/2", "3/2", "2", "a/b", "1/0"].contains(&share) {
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("E2E_SHARD") && err.contains("i/n"));
        return vec![];
    }
    success(out);
    assert!(!repo.join(".metrics/e2e-results.json").exists());
    let mut ran: Vec<_> = fs::read_to_string(repo.join("ran"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    ran.sort();
    ran
}

#[test]
fn shards_split_weight_once_and_reject_malformed_requests() {
    let stories = [
        ("01-heavy", "# e2e: weight: 600"),
        ("02-a", ""),
        ("03-b", "# e2e: weight: 40"),
        ("04-c", ""),
        ("05-d", "# e2e: weight: 90"),
    ];
    for n in 1..=3 {
        let mut ran: Vec<_> = (1..=n)
            .flat_map(|i| shard(&stories, &format!("{i}/{n}")))
            .collect();
        ran.sort();
        assert_eq!(ran, stories.map(|(name, _)| name));
    }
    assert_eq!(shard(&stories, "1/2"), ["01-heavy"]);
    assert_eq!(shard(&stories, "2/2"), ["02-a", "03-b", "04-c", "05-d"]);
    for bad in ["0/2", "3/2", "2", "a/b", "1/0"] {
        shard(&stories, bad);
    }
}

#[test]
fn actual_story_weight_comments_parse_with_trailing_notes() {
    let numbers = regex::Regex::new(r"\d+").unwrap();
    let mut shapes = BTreeSet::new();
    let mut count = 0;
    for file in inputs::files() {
        if file.starts_with("tests/e2e/us-") && file.ends_with(".sh") {
            let body = fs::read_to_string(root().join(file)).unwrap();
            if body.contains("# e2e: weight:") {
                shapes.insert(
                    numbers
                        .replace_all(body.lines().nth(1).unwrap(), "N")
                        .into_owned(),
                );
                count += 1;
            }
        }
    }
    assert!(count >= 10);
    assert_eq!(shapes.len(), 1);
    let body = fs::read_to_string(root().join("tests/e2e/us-72-every-control.sh")).unwrap();
    assert_eq!(
        shard(
            &[
                ("01-a", ""),
                ("02-b", ""),
                ("72-heavy", body.lines().nth(1).unwrap())
            ],
            "1/2"
        ),
        ["72-heavy"]
    );
}
