//! Read the real workflow matrices. Test their shell expressions in scratch repos.
use super::*;
use regex::Regex;

const PART: &str = "./.github/workflows/gate-part.yml";
const OS: [(&str, &str, &str); 2] = [
    ("ci.yml", "linux", "ubuntu-24.04"),
    ("macos-nightly.yml", "macos", "macos-15"),
];

fn workflow(name: &str) -> Yaml {
    yaml(&fs::read_to_string(root().join(".github/workflows").join(name)).unwrap())
}

fn text(v: &Yaml) -> &str {
    v.as_str().unwrap()
}

fn triggers(w: &Yaml) -> BTreeSet<&str> {
    match &w["on"] {
        Yaml::String(s) => BTreeSet::from([s.as_str()]),
        Yaml::Array(a) => a.iter().map(text).collect(),
        Yaml::Hash(h) => h.keys().map(text).collect(),
        other => panic!("unexpected workflow trigger {other:?}"),
    }
}

fn mentions_mac(v: &Yaml) -> bool {
    match v {
        Yaml::String(s) => s.to_ascii_lowercase().contains("macos"),
        Yaml::Array(a) => a.iter().any(mentions_mac),
        Yaml::Hash(h) => h.iter().any(|(k, v)| mentions_mac(k) || mentions_mac(v)),
        _ => false,
    }
}

fn named(job: &Yaml) -> bool {
    ["runs-on", "strategy", "with"]
        .iter()
        .any(|k| mentions_mac(&job[*k]))
}

fn unsafe_runner(job: &Yaml) -> bool {
    if named(job) {
        return true;
    }
    let Some(uses) = job["uses"].as_str() else {
        return false;
    };
    // A remote reusable workflow can pick a runner we cannot inspect.
    let Some(name) = uses.strip_prefix("./.github/workflows/") else {
        return true;
    };
    assert!(!name.contains('/'));
    let called = workflow(name);
    called["jobs"].as_hash().unwrap().values().any(|j| {
        !j["runs-on"]
            .as_str()
            .is_some_and(|s| s.starts_with("${{ inputs."))
            && (mentions_mac(&j["runs-on"]) || mentions_mac(&j["strategy"]))
    })
}

fn unsafe_jobs(w: &Yaml) -> Vec<&str> {
    if !triggers(w)
        .iter()
        .any(|&s| matches!(s, "pull_request" | "push" | "merge_group"))
    {
        return vec![];
    }
    w["jobs"]
        .as_hash()
        .unwrap()
        .iter()
        .filter(|(_, j)| unsafe_runner(j))
        .map(|(k, _)| text(k))
        .collect()
}

fn mac_jobs(w: &Yaml) -> Vec<&Yaml> {
    w["jobs"]
        .as_hash()
        .unwrap()
        .values()
        .filter(|job| {
            named(job)
                || (job["strategy"]["matrix"].as_str().is_some()
                    && job["runs-on"]
                        .as_str()
                        .is_some_and(|r| r.contains("matrix.")))
        })
        .collect()
}

fn slot_problems(w: &Yaml) -> Vec<&'static str> {
    let jobs = mac_jobs(w);
    let mut problems = vec![];
    if jobs.is_empty() {
        return problems;
    }
    let group = w["concurrency"]["group"].as_str().unwrap_or_default();
    if w["concurrency"]["cancel-in-progress"] != Yaml::Boolean(true)
        || !group.contains("github.ref")
        || group.contains("run_id")
    {
        problems.push("cancel older run on this ref");
    }
    if let Some(times) = w["on"]["schedule"].as_vec() {
        for time in times {
            let mut cron = text(&time["cron"]).split_whitespace();
            let minute = cron.next().unwrap().parse::<u32>();
            if cron.next() != Some("7") || !minute.is_ok_and(|m| m % 2 == 1) {
                problems.push("use an odd minute at 07 UTC");
            }
        }
    }
    let bound = Regex::new(r"^\$\{\{ inputs\.\w+ && 2 \|\| \d+ \}\}$").unwrap();
    for j in jobs {
        if j["strategy"].is_badvalue() {
            continue;
        }
        let limit = &j["strategy"]["max-parallel"];
        if !limit.as_i64().is_some_and(|n| n <= 2)
            && !limit.as_str().is_some_and(|s| bound.is_match(s))
        {
            problems.push("limit to two macOS slots");
        }
    }
    problems
}

fn assert_linux(w: &Yaml) {
    assert_eq!(w["on"]["pull_request"], yaml("branches: [main]"));
    assert_eq!(w["on"]["push"]["branches"], yaml("[main]"));
    assert_eq!(w["concurrency"]["cancel-in-progress"], Yaml::Boolean(true));
    assert!(text(&w["concurrency"]["group"]).contains("github.event.pull_request.number"));
    for job in w["jobs"].as_hash().unwrap().values() {
        let runner = match job["uses"].as_str() {
            Some("./.github/workflows/public-readiness.yml") => {
                let called = workflow("public-readiness.yml");
                assert_eq!(called["jobs"].as_hash().unwrap().len(), 1);
                called["jobs"]["public-readiness"]["runs-on"].clone()
            }
            Some(PART) => {
                let called = workflow("gate-part.yml");
                assert_eq!(called["jobs"].as_hash().unwrap().len(), 1);
                let part = &called["jobs"]["part"];
                assert_eq!(text(&part["runs-on"]), "${{ inputs.os }}");
                assert!(part["strategy"].is_badvalue());
                job["with"]["os"].clone()
            }
            None => job["runs-on"].clone(),
            Some(other) => panic!("unexpected workflow {other}"),
        };
        assert_eq!(text(&runner), "ubuntu-24.04");
    }
}

#[test]
fn no_pr_or_push_job_names_a_macos_runner() {
    let mut seen = BTreeSet::new();
    for file in inputs::files() {
        let Some(name) = file.strip_prefix(".github/workflows/") else {
            continue;
        };
        if name.contains('/') || !(name.ends_with(".yml") || name.ends_with(".yaml")) {
            continue;
        }
        let w = workflow(name);
        assert!(
            unsafe_jobs(&w).is_empty(),
            "{name} requests macOS on a push or PR"
        );
        assert_eq!(slot_problems(&w), Vec::<&str>::new(), "{name}");
        if !mac_jobs(&w).is_empty() {
            seen.insert(name.to_owned());
        }
        if triggers(&w).contains("pull_request") {
            assert_linux(&w);
        }
    }
    for name in [
        "macos-nightly.yml",
        "noise-floor.yml",
        "migration-measure.yml",
    ] {
        assert!(seen.contains(name));
    }
    let nightly = workflow("macos-nightly.yml");
    assert_eq!(
        triggers(&nightly),
        BTreeSet::from(["schedule", "workflow_dispatch"])
    );
    assert_eq!(
        nightly["concurrency"]["cancel-in-progress"],
        Yaml::Boolean(true)
    );
    assert_eq!(
        workflow("release-on-need.yml")["concurrency"]["cancel-in-progress"],
        Yaml::Boolean(false)
    );
}

#[test]
fn runner_detection_covers_matrices_and_reusable_workflows() {
    for s in [
        "on: [pull_request]\njobs:\n  a:\n    runs-on: macos-15",
        "on:\n  push:\n    branches: [main]\njobs:\n  a:\n    runs-on: [self-hosted, macOS]",
        "on: merge_group\njobs:\n  a:\n    strategy:\n      matrix:\n        os: [ubuntu-24.04, macos-latest]\n    runs-on: ${{ matrix.os }}",
        "on: push\njobs:\n  a:\n    uses: ./.github/workflows/gate-part.yml\n    with:\n      os: macos-15",
        "on: pull_request\njobs:\n  a:\n    uses: someone/repo/.github/workflows/x.yml@0123456789abcdef0123456789abcdef01234567",
    ]{assert_eq!(unsafe_jobs(&yaml(s)),["a"]);}
    for s in [
        "on: pull_request\njobs:\n  a:\n    uses: ./.github/workflows/gate-part.yml\n    with:\n      os: ubuntu-24.04",
        "on:\n  schedule:\n    - cron: '0 0 * * *'\n  workflow_dispatch:\njobs:\n  a:\n    runs-on: macos-15",
    ]{assert!(unsafe_jobs(&yaml(s)).is_empty());}
}

#[test]
fn slot_limits_detect_unbounded_or_overlapping_runs() {
    let mac = "jobs:\n  a:\n    runs-on: macos-15";
    let manual = "on: workflow_dispatch";
    let limit = "concurrency:\n  group: x-${{ github.ref }}\n  cancel-in-progress: true";
    let cron = |spec: &str| format!("on:\n  schedule:\n    - cron: '{spec} * * *'");
    let matrix="jobs:\n  a:\n    strategy:\n      matrix:\n        os: [macos-15]\n    runs-on: ${{ matrix.os }}";
    let dynamic="jobs:\n  a:\n    strategy:\n      max-parallel: 3\n      matrix: ${{ fromJSON(needs.p.outputs.m) }}\n    runs-on: ${{ matrix.os }}";
    for s in [
        format!("{manual}\n{mac}"),
        format!(
            "{manual}\n{}\n{mac}",
            limit.replace("github.ref", "github.run_id")
        ),
        format!(
            "{manual}\n{}\n{mac}",
            limit.replace("github.ref", "github.ref }}-${{ github.run_id")
        ),
        format!("{}\n{limit}\n{mac}", cron("0 7")),
        format!("{}\n{limit}\n{mac}", cron("23 4")),
        format!("{manual}\n{limit}\n{matrix}"),
        format!("{manual}\n{limit}\n{dynamic}"),
    ] {
        assert_eq!(slot_problems(&yaml(&s)).len(), 1, "{s}");
    }
    let bounded = matrix
        .replace(
            "matrix:",
            "max-parallel: ${{ inputs.macos && 2 || 256 }}\n      matrix:",
        )
        .replace("[macos-15]", "[ubuntu-24.04, macos-15]");
    assert!(slot_problems(&yaml(&format!(
        "{}\n  workflow_dispatch:\n{limit}\n{bounded}",
        cron("23 7")
    )))
    .is_empty());
    assert!(slot_problems(&yaml(&format!(
        "{}\n{}",
        cron("0 4"),
        mac.replace("macos-15", "ubuntu-24.04")
    )))
    .is_empty());
}

#[test]
fn every_step_shard_and_cargo_selection_runs_once_per_os() {
    let script = fs::read_to_string(root().join("scripts/check.sh")).unwrap();
    let step = Regex::new(r"(?:^|[^\w#-])step ([a-z0-9-]+) ").unwrap();
    let mut expected = BTreeSet::new();
    for line in script.lines() {
        for caps in step.captures_iter(line.split('#').next().unwrap()) {
            if &caps[1] != "evals" {
                expected.insert(caps[1].to_owned());
            }
        }
    }
    for (name, os, label) in OS {
        let w = workflow(name);
        let job = &w["jobs"][os];
        assert_eq!(text(&job["uses"]), PART);
        assert_eq!(text(&job["with"]["os"]), label);
        assert_eq!(
            text(&job["with"]["rust_group"]),
            "${{ matrix.part.rust_group || '' }}"
        );
        let mut seen = BTreeSet::from(["e2e".to_owned()]);
        let mut shards = vec![];
        let mut groups = vec![];
        for part in job["strategy"]["matrix"]["part"].as_vec().unwrap() {
            let names: Vec<_> = text(&part["steps"]).split_whitespace().collect();
            if names.contains(&"e2e") {
                assert_eq!(names, ["e2e"]);
                shards.push(text(&part["shard"]).to_owned());
                continue;
            }
            if names.contains(&"rust-test") {
                groups.push(text(&part["rust_group"]));
            }
            if names == ["rust-test"] && text(&part["name"]) != "native" {
                continue;
            }
            for s in names {
                assert!(seen.insert(s.to_owned()), "duplicate step {s}");
            }
        }
        assert_eq!(seen, expected);
        let n = shards.len();
        assert!(n > 0);
        shards.sort();
        let mut required: Vec<_> = (1..=n).map(|i| format!("{i}/{n}")).collect();
        required.sort();
        assert_eq!(shards, required);
        assert_eq!(groups.len(), if os == "linux" { 3 } else { 2 });
        let dir = fixture();
        let repo = dir.path();
        fs::write(repo.join("Cargo.toml"), "").unwrap();
        executable(
            &repo.join("cargo"),
            "#!/bin/sh\n[ \"$1\" != test ] || echo \"$*\" >> ran\n",
        );
        for group in groups {
            success(run(
                command(repo, "bash")
                    .arg("scripts/check.sh")
                    .env("PATH", format!("{}:/usr/bin:/bin", repo.display()))
                    .env("CHECK_STEPS", "rust-test")
                    .env("CHECK_EVALS", "0")
                    .env("RUST_TEST_GROUP", group),
                60,
            ));
        }
        let log = fs::read_to_string(repo.join("ran")).unwrap();
        let mut ran: Vec<_> = log.lines().collect();
        ran.sort();
        assert_eq!(
            ran,
            [
                "test --workspace --exclude careerbrew-xtask -- --skip new_user",
                "test --workspace --exclude careerbrew-xtask -- new_user",
                "test -p careerbrew-xtask",
            ]
        );
    }
}

fn summary(job: &Yaml) -> &str {
    assert!(text(&job["if"]).contains("!cancelled()"));
    let script = text(&job["steps"].as_vec().unwrap().last().unwrap()["run"]);
    assert!(script.contains("= success ]"));
    script
}

#[test]
fn required_check_waits_for_all_selected_parts() {
    let ci = workflow("ci.yml");
    let jobs = &ci["jobs"];
    let linux = &jobs["gate-linux"];
    assert_eq!(text(&linux["name"]), "local-gate");
    assert_eq!(linux["needs"], yaml("[readiness, linux]"));
    assert!(text(&jobs["linux"]["if"]).contains("needs.readiness.outputs.docs_only == 'false'"));
    let nightly = workflow("macos-nightly.yml");
    let mac = &nightly["jobs"]["nightly-macos"];
    assert_eq!(text(&mac["name"]), "nightly (macos-15)");
    assert_eq!(text(&mac["needs"]), "macos");
    summary(mac);
    let script = summary(linux);
    let dir = tempdir().unwrap();
    for ready in ["success", "failure", "skipped"] {
        for docs in ["true", "false", ""] {
            for result in ["success", "skipped", "failure", "cancelled"] {
                let out = run(
                    command(dir.path(), "bash")
                        .args(["-ec", script])
                        .env("EVENT", "pull_request")
                        .env("READY", ready)
                        .env("DOCS", docs)
                        .env("RESULT", result),
                    5,
                );
                let expected = ready == "success"
                    && matches!((docs, result), ("true", "skipped") | ("false", "success"));
                assert_eq!(
                    out.status.success(),
                    expected,
                    "{ready}/{docs}/{result}: {out:?}"
                );
            }
        }
    }
}

#[test]
fn readiness_uses_whole_paths_even_with_newlines() {
    let ci = workflow("ci.yml");
    assert_eq!(
        text(&ci["jobs"]["readiness"]["uses"]),
        "./.github/workflows/public-readiness.yml"
    );
    let w = workflow("public-readiness.yml");
    let step = w["jobs"]["public-readiness"]["steps"]
        .as_vec()
        .unwrap()
        .iter()
        .find(|s| s["id"].as_str() == Some("paths"))
        .unwrap();
    let dir = tempdir().unwrap();
    let repo = dir.path();
    let git = |args: &[&str]| success(run(command(repo, "git").args(args), 10));
    git(&["init", "-q"]);
    let base = git(&["mktree"]);
    let output = repo.join("output");
    for (name, expected) in [
        ("README.md", "true"),
        ("docs/nested/guide.md", "true"),
        ("code\nREADME.md", "false"),
    ] {
        let path = repo.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "").unwrap();
        git(&["add", name]);
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-qm",
            "fixture",
        ]);
        success(run(
            command(repo, "bash")
                .args(["-ec", text(&step["run"])])
                .env("BASE", base.trim())
                .env("GITHUB_OUTPUT", &output)
                .env("RUNNER_TEMP", repo),
            10,
        ));
        assert_eq!(
            fs::read_to_string(&output).unwrap().lines().last().unwrap(),
            format!("docs_only={expected}")
        );
    }
}
