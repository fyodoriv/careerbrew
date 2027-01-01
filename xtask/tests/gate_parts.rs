//! The hosted gate runs in parallel parts (docs/ci.md, "Parallel parts").
//! `CHECK_STEPS` makes scripts/check.sh run only the steps it names, and
//! `E2E_SHARD=i/n` makes scripts/e2e.sh run one share of the story files.
//! These tests prove that the parts of the workflow together run every gate
//! step and every story file exactly once, so a split can never drop a check.

use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs};
use yaml_rust2::{Yaml, YamlLoader};

const CI: &str = "ci.yml";
const NIGHTLY: &str = "macos-nightly.yml";
/// A run on one of these events must never wait for a macOS runner (#880).
const PR_PATH: [&str; 3] = ["pull_request", "push", "merge_group"];
// The account's repos share 5 macOS slots (issue #1030). Each repo starts its
// scheduled macOS runs in its own UTC hour: agentbrew 05, careerbrew 07,
// dotfiles 09.
const MACOS_START_HOUR: &str = "7";
const MACOS_MAX_SLOTS: i64 = 2;
const HEAVY: [&str; 9] = [
    "checks",
    "e2e-1",
    "e2e-2",
    "native",
    "native-cli-1",
    "native-cli-2",
    "native-cli-replay",
    "native-cli-census",
    "xtask",
];
/// The jobs that one `part=native-cli` dispatch starts without `suites`.
const NATIVE_CLI: [&str; 3] = ["native-cli-1", "native-cli-2", "native-cli-replay"];
/// The full damaged-file suite: the schedule of `main` and `part=broken-inputs` only.
const BROKEN_INPUTS: [&str; 6] = [
    "broken-inputs-1",
    "broken-inputs-2",
    "broken-inputs-3",
    "broken-inputs-4",
    "broken-inputs-5",
    "broken-inputs-6",
];
const OSES: [&str; 2] = ["linux", "macos"];

// ---------- reading workflows ----------

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn yaml(text: &str) -> Yaml {
    YamlLoader::load_from_str(text).unwrap().remove(0)
}

fn workflow(name: &str) -> Yaml {
    yaml(&fs::read_to_string(root().join(".github/workflows").join(name)).unwrap())
}

/// A called workflow, named as `uses` names it.
fn called(uses: &str) -> Yaml {
    yaml(&fs::read_to_string(root().join(uses)).unwrap())
}

fn workflows() -> Vec<(String, Yaml)> {
    let mut names: Vec<String> = fs::read_dir(root().join(".github/workflows"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".yml") || n.ends_with(".yaml"))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|n| (n.clone(), workflow(&n)))
        .collect()
}

fn text(node: &Yaml) -> &str {
    node.as_str().unwrap_or_else(|| panic!("no text: {node:?}"))
}

fn list(node: &Yaml) -> &[Yaml] {
    node.as_vec().map_or(&[], Vec::as_slice)
}

fn keys(node: &Yaml) -> Vec<String> {
    node.as_hash()
        .map(|h| h.keys().map(|k| text(k).to_owned()).collect())
        .unwrap_or_default()
}

fn values(node: &Yaml) -> Vec<&Yaml> {
    node.as_hash()
        .map(|h| h.values().collect())
        .unwrap_or_default()
}

fn words(node: &Yaml) -> Vec<String> {
    list(node).iter().map(|v| text(v).to_owned()).collect()
}

fn to_json(node: &Yaml) -> Value {
    match node {
        Yaml::String(s) => json!(s),
        Yaml::Boolean(b) => json!(b),
        Yaml::Integer(n) => json!(n),
        Yaml::Array(items) => Value::Array(items.iter().map(to_json).collect()),
        Yaml::Hash(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (text(k).to_owned(), to_json(v)))
                .collect::<Map<_, _>>(),
        ),
        _ => Value::Null,
    }
}

/// Every string inside a YAML value: a runner label may hide in a list, a
/// matrix, or a `with` input.
fn strings(node: &Yaml) -> Vec<String> {
    match node {
        Yaml::String(s) => vec![s.clone()],
        Yaml::Hash(map) => map
            .iter()
            .flat_map(|(k, v)| strings(k).into_iter().chain(strings(v)))
            .collect(),
        Yaml::Array(items) => items.iter().flat_map(strings).collect(),
        _ => Vec::new(),
    }
}

fn triggers(flow: &Yaml) -> BTreeSet<String> {
    match &flow["on"] {
        Yaml::String(one) => BTreeSet::from([one.clone()]),
        list @ Yaml::Array(_) => words(list).into_iter().collect(),
        other => keys(other).into_iter().collect(),
    }
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// The part matrix of each OS: Linux in the pull-request workflow, macOS in
/// the nightly one.
fn part_jobs(os: &str) -> (&'static str, &'static [&'static str]) {
    if os == "linux" {
        (CI, &["linux", "broken-inputs", "linux-rust"])
    } else {
        (NIGHTLY, &["macos"])
    }
}

fn parts(os: &str) -> Vec<Yaml> {
    let (file, names) = part_jobs(os);
    let flow = workflow(file);
    names
        .iter()
        .flat_map(|name| list(&flow["jobs"][*name]["strategy"]["matrix"]["part"]).to_vec())
        .collect()
}

fn part_name(part: &Yaml) -> String {
    text(&part["name"]).to_owned()
}

fn part_steps(part: &Yaml) -> Vec<&str> {
    text(&part["steps"]).split_whitespace().collect()
}

fn named_step<'a>(job: &'a Yaml, key: &str, value: &str) -> &'a Yaml {
    list(&job["steps"])
        .iter()
        .find(|s| s[key].as_str() == Some(value))
        .unwrap_or_else(|| panic!("no step with {key} {value}"))
}

fn ci_step(job: &str, name: &str) -> Yaml {
    named_step(&workflow(CI)["jobs"][job], "name", name).clone()
}

#[test]
fn only_a_failed_checkout_gets_one_fresh_retry() {
    let flow = workflow("gate-part.yml");
    let job = &flow["jobs"]["part"];
    let first = named_step(job, "id", "checkout");
    let discard = named_step(job, "id", "discard");
    let retry = named_step(job, "id", "retry");
    assert_eq!(first["continue-on-error"].as_bool(), Some(true));
    assert!(text(&first["uses"]).starts_with("actions/checkout@"));
    assert_eq!(first["uses"], retry["uses"]);
    let attempts = list(&job["steps"])
        .iter()
        .filter(|s| s["uses"] == first["uses"]);
    assert_eq!(attempts.count(), 2);
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("checkout");
    write(&repo.join(".git/HEAD"), "partial");
    write(&repo.join("file"), "partial");
    let vars = [("RUNNER_TEMP", temp.path().to_str().unwrap())];
    assert!(bash(text(&discard["run"]), &repo, &vars).status.success());
    assert!(fs::read_dir(&repo).unwrap().next().is_none());
    for (step, minutes) in [(first, 3), (retry, 25)] {
        assert_eq!(step["timeout-minutes"].as_i64(), Some(minutes));
        assert_eq!(step["with"]["fetch-depth"].as_i64(), Some(0));
        assert_eq!(step["with"]["persist-credentials"].as_bool(), Some(false));
    }
    for (outcome, cancelled, expected) in [
        ("success", false, false),
        ("failure", false, true),
        ("failure", true, false),
    ] {
        let mut ctx = json!({"cancelled": cancelled, "steps": {"checkout": {"outcome": outcome}}});
        let clear = truthy(&expr(text(&discard["if"]), &ctx));
        assert_eq!(clear, expected);
        ctx["steps"]["discard"]["outcome"] = json!(if clear { "success" } else { "skipped" });
        assert_eq!(truthy(&expr(text(&retry["if"]), &ctx)), expected);
    }
}

#[test]
fn checkout_verification_requires_success_the_event_sha_and_full_history() {
    let flow = workflow("gate-part.yml");
    let job = &flow["jobs"]["part"];
    let verify = named_step(job, "id", "verified");
    assert_eq!(&list(&job["steps"])[3], verify);
    assert_ne!(verify["continue-on-error"].as_bool(), Some(true));
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init"]);
    write(&repo.join("file"), "one");
    git(repo, &["add", "file"]);
    git(repo, &["commit", "-m", "one"]);
    let head = git(repo, &["rev-parse", "HEAD"]);
    let accepts = |first: &str, retry: &str, sha: &str| {
        let ctx = json!({"steps": {"checkout": {"outcome": first}, "retry": {"outcome": retry}}});
        let ok = expr(text(&verify["env"]["CHECKED_OUT"]), &ctx);
        bash(
            text(&verify["run"]),
            repo,
            &[("CHECKED_OUT", &ok.to_string()), ("GITHUB_SHA", sha)],
        )
        .status
        .success()
    };
    assert!(accepts("success", "skipped", &head));
    assert!(accepts("failure", "success", &head));
    assert!(!accepts("failure", "failure", &head));
    assert!(!accepts("success", "skipped", "wrong"));
    write(&repo.join(".git/shallow"), &format!("{head}\n"));
    assert!(!accepts("success", "skipped", &head));
}

// ---------- macOS runners ----------

/// The ids of jobs that could ask for a macOS runner on a pull request, push
/// or merge group.
fn macos_on_pr_path(flow: &Yaml) -> Vec<String> {
    if !triggers(flow).iter().any(|t| PR_PATH.contains(&t.as_str())) {
        return Vec::new();
    }
    let mut bad = Vec::new();
    for name in keys(&flow["jobs"]) {
        let job = &flow["jobs"][name.as_str()];
        // The runner, the matrix that may feed it, and the inputs of a
        // called workflow.
        let mut seen: Vec<String> = ["runs-on", "strategy", "with"]
            .iter()
            .flat_map(|k| strings(&job[*k]))
            .collect();
        let uses = job["uses"].as_str().unwrap_or("");
        if uses.starts_with("./") {
            for inner in values(&called(uses)["jobs"]) {
                // The called workflow takes its runner from an input
                // (checked above) or names one itself.
                let runner = &inner["runs-on"];
                if !runner
                    .as_str()
                    .is_some_and(|r| r.starts_with("${{ inputs."))
                {
                    seen.extend(strings(runner));
                    seen.extend(strings(&inner["strategy"]));
                }
            }
        }
        // A remote reusable workflow's runner cannot be checked: refused.
        if seen.iter().any(|s| s.to_lowercase().contains("macos"))
            || (!uses.is_empty() && !uses.starts_with("./"))
        {
            bad.push(name);
        }
    }
    bad
}

#[test]
fn no_pr_or_push_job_names_a_macos_runner() {
    // CI is Linux only (issue #880): the account has 5 macOS slots, and PR
    // runs queued for hours behind them.
    for (name, flow) in workflows() {
        assert!(
            macos_on_pr_path(&flow).is_empty(),
            "{name} runs macOS on a pull request or push"
        );
    }
}

#[test]
fn the_macos_check_catches_every_way_to_ask_for_a_mac() {
    for case in [
        "on: [pull_request]\njobs:\n  a:\n    runs-on: macos-15\n",
        "on:\n  push:\n    branches: [main]\njobs:\n  a:\n    runs-on: [self-hosted, macOS]\n",
        "on: merge_group\njobs:\n  a:\n    strategy:\n      matrix:\n        os: [ubuntu-24.04, macos-latest]\n    runs-on: ${{ matrix.os }}\n",
        "on: push\njobs:\n  a:\n    uses: ./.github/workflows/gate-part.yml\n    with:\n      os: macos-15\n",
        "on: pull_request\njobs:\n  a:\n    uses: someone/repo/.github/workflows/x.yml@0123456789abcdef0123456789abcdef01234567\n",
    ] {
        assert_eq!(macos_on_pr_path(&yaml(case)), ["a"], "{case}");
    }
}

#[test]
fn the_macos_check_leaves_linux_and_nightly_jobs_alone() {
    let linux = "on: pull_request\njobs:\n  a:\n    uses: ./.github/workflows/gate-part.yml\n    with:\n      os: ubuntu-24.04\n";
    let nightly = "on:\n  schedule:\n    - cron: '0 0 * * *'\n  workflow_dispatch:\njobs:\n  a:\n    runs-on: macos-15\n";
    assert!(macos_on_pr_path(&yaml(linux)).is_empty());
    assert!(macos_on_pr_path(&yaml(nightly)).is_empty());
}

#[test]
fn the_nightly_macos_workflow_never_runs_on_a_pull_request_or_push() {
    let flow = workflow(NIGHTLY);
    assert_eq!(triggers(&flow), set(&["schedule", "workflow_dispatch"]));
    assert_eq!(
        flow["concurrency"]["cancel-in-progress"].as_bool(),
        Some(true)
    );
}

/// Jobs that may take a macOS slot: a named macOS runner, or a runner from a
/// matrix built at run time.
fn macos_jobs(flow: &Yaml) -> Vec<String> {
    keys(&flow["jobs"])
        .into_iter()
        .filter(|name| {
            let job = &flow["jobs"][name.as_str()];
            let dynamic = job["strategy"]["matrix"].as_str().is_some()
                && strings(&job["runs-on"])
                    .iter()
                    .any(|s| s.contains("matrix."));
            dynamic
                || ["runs-on", "strategy", "with"]
                    .iter()
                    .flat_map(|k| strings(&job[*k]))
                    .any(|s| s.to_lowercase().contains("macos"))
        })
        .collect()
}

/// Why a workflow with a macOS job could crowd the 5 shared slots; empty when
/// it cannot.
fn macos_slot_problems(flow: &Yaml) -> Vec<String> {
    let jobs = macos_jobs(flow);
    if jobs.is_empty() {
        return Vec::new();
    }
    let mut problems = Vec::new();
    let group = flow["concurrency"]["group"].as_str().unwrap_or("");
    // A workflow that only dispatch starts may let its running build finish (#3311): the group
    // still runs one build per ref, and a newer run replaces the one that waits.
    let dispatch_only = flow["on"]
        .as_hash()
        .is_some_and(|on| on.len() == 1 && !flow["on"]["workflow_dispatch"].is_badvalue());
    let cancel = flow["concurrency"]["cancel-in-progress"].as_bool();
    if cancel != Some(true) && !(dispatch_only && cancel == Some(false))
        || !group.contains("github.ref")
        || group.contains("run_id")
    {
        problems.push("concurrency: a newer run of the same ref must cancel the older one".into());
    }
    for entry in list(&flow["on"]["schedule"]) {
        let mut fields = text(&entry["cron"]).split_whitespace();
        let (minute, hour) = (fields.next().unwrap(), fields.next().unwrap());
        if hour != MACOS_START_HOUR || minute.parse::<u32>().map_or(true, |m| m % 2 == 0) {
            problems.push(format!(
                "schedule {minute} {hour}: start at an odd minute of 07"
            ));
        }
    }
    let input = Regex::new(r"^\$\{\{ inputs\.\w+ && 2 \|\| \d+ \}\}$").unwrap();
    for name in jobs {
        let strategy = &flow["jobs"][name.as_str()]["strategy"];
        if strategy.is_badvalue() {
            continue;
        }
        let limit = &strategy["max-parallel"];
        let bounded = limit.as_i64().is_some_and(|n| n <= MACOS_MAX_SLOTS)
            || limit.as_str().is_some_and(|s| input.is_match(s));
        if !bounded {
            problems.push(format!(
                "{name}: max-parallel must keep one run at 2 macOS slots"
            ));
        }
    }
    problems
}

#[test]
fn every_macos_workflow_stays_inside_its_share_of_the_slots() {
    let mut seen = BTreeSet::new();
    for (name, flow) in workflows() {
        assert_eq!(macos_slot_problems(&flow), Vec::<String>::new(), "{name}");
        if !macos_jobs(&flow).is_empty() {
            seen.insert(name);
        }
    }
    assert!(seen.contains(NIGHTLY), "{seen:?}");
}

#[test]
fn the_slot_check_catches_each_way_to_crowd_the_macos_slots() {
    for case in [
        "on: workflow_dispatch\njobs:\n  a:\n    runs-on: macos-15\n",
        "on: workflow_dispatch\nconcurrency:\n  group: x-${{ github.run_id }}\n  cancel-in-progress: true\njobs:\n  a:\n    runs-on: macos-15\n",
        "on: workflow_dispatch\nconcurrency:\n  group: x-${{ github.ref }}-${{ github.run_id }}\n  cancel-in-progress: true\njobs:\n  a:\n    runs-on: macos-15\n",
        "on:\n  schedule:\n    - cron: '0 7 * * *'\nconcurrency:\n  group: x-${{ github.ref }}\n  cancel-in-progress: true\njobs:\n  a:\n    runs-on: macos-15\n",
        "on:\n  schedule:\n    - cron: '23 4 * * *'\nconcurrency:\n  group: x-${{ github.ref }}\n  cancel-in-progress: true\njobs:\n  a:\n    runs-on: macos-15\n",
        "on: workflow_dispatch\nconcurrency:\n  group: x-${{ github.ref }}\n  cancel-in-progress: true\njobs:\n  a:\n    strategy:\n      matrix:\n        os: [macos-15]\n    runs-on: ${{ matrix.os }}\n",
        "on: workflow_dispatch\nconcurrency:\n  group: x-${{ github.ref }}\n  cancel-in-progress: true\njobs:\n  a:\n    strategy:\n      max-parallel: 3\n      matrix: ${{ fromJSON(needs.p.outputs.m) }}\n    runs-on: ${{ matrix.os }}\n",
    ] {
        assert_eq!(macos_slot_problems(&yaml(case)).len(), 1, "{case}");
    }
}

#[test]
fn the_slot_check_accepts_a_bounded_run_and_ignores_linux() {
    let bounded = "on:\n  schedule:\n    - cron: '23 7 * * *'\n  workflow_dispatch:\nconcurrency:\n  group: x-${{ github.ref }}\n  cancel-in-progress: true\njobs:\n  a:\n    strategy:\n      max-parallel: ${{ inputs.macos && 2 || 256 }}\n      matrix:\n        os: [ubuntu-24.04, macos-15]\n    runs-on: ${{ matrix.os }}\n";
    let linux =
        "on:\n  schedule:\n    - cron: '0 4 * * *'\njobs:\n  a:\n    runs-on: ubuntu-24.04\n";
    // Dispatch only, and the running build finishes: the shape of `release-program.yml`.
    let finishes = "on:\n  workflow_dispatch:\nconcurrency:\n  group: x-${{ github.ref }}\n  cancel-in-progress: false\njobs:\n  a:\n    runs-on: macos-15\n";
    assert!(macos_slot_problems(&yaml(finishes)).is_empty());
    let scheduled = finishes.replace(
        "  workflow_dispatch:\n",
        "  workflow_dispatch:\n  schedule:\n    - cron: '23 7 * * *'\n",
    );
    assert_eq!(macos_slot_problems(&yaml(&scheduled)).len(), 1);
    assert!(macos_slot_problems(&yaml(bounded)).is_empty());
    assert!(macos_slot_problems(&yaml(linux)).is_empty());
}

// ---------- the shape of the workflows ----------

#[test]
fn a_release_run_queues_and_is_never_cancelled_halfway() {
    let release = workflow("release-on-need.yml");
    assert_eq!(
        release["concurrency"]["cancel-in-progress"].as_bool(),
        Some(false)
    );
}

#[test]
fn push_ci_replaces_pending_runs_and_lets_running_runs_finish() {
    let concurrency = &workflow(CI)["concurrency"];
    assert_eq!(
        text(&concurrency["group"]),
        "ci-${{ github.event_name }}-${{ github.event_name == 'push' && github.ref || github.event.pull_request.number || github.run_id }}"
    );
    assert_eq!(
        text(&concurrency["cancel-in-progress"]),
        "${{ github.event_name == 'pull_request' }}"
    );
}

#[test]
fn pr_jobs_use_linux_only_and_cancel_superseded_runs() {
    for (name, flow) in workflows() {
        if !triggers(&flow).contains("pull_request") {
            continue;
        }
        let mut pull = json!({"branches": ["main"]});
        if name == CI {
            pull["types"] = json!(["opened", "synchronize", "reopened", "ready_for_review"]);
        }
        assert_eq!(to_json(&flow["on"]["pull_request"]), pull, "{name}");
        assert_eq!(words(&flow["on"]["push"]["branches"]), ["main"], "{name}");
        if name != CI {
            assert_eq!(
                flow["concurrency"]["cancel-in-progress"].as_bool(),
                Some(true),
                "{name}"
            );
        }
        assert!(
            text(&flow["concurrency"]["group"]).contains("github.event.pull_request.number"),
            "{name}"
        );
        for job in values(&flow["jobs"]) {
            let runner = match job["uses"].as_str() {
                None => text(&job["runs-on"]).to_owned(),
                Some(uses) => {
                    let inner = called(uses);
                    if uses == "./.github/workflows/public-readiness.yml" {
                        assert_eq!(keys(&inner["jobs"]), ["public-readiness"]);
                        text(&inner["jobs"]["public-readiness"]["runs-on"]).to_owned()
                    } else {
                        assert_eq!(uses, "./.github/workflows/gate-part.yml");
                        assert_eq!(keys(&inner["jobs"]), ["part"]);
                        let part = &inner["jobs"]["part"];
                        assert_eq!(text(&part["runs-on"]), "${{ inputs.os }}");
                        assert!(part["strategy"].is_badvalue());
                        text(&job["with"]["os"]).to_owned()
                    }
                }
            };
            assert_eq!(runner, "ubuntu-24.04", "{name}");
        }
    }
}

#[test]
fn both_oses_run_their_parts_through_the_one_part_workflow() {
    for os in OSES {
        let (file, names) = part_jobs(os);
        let flow = workflow(file);
        for name in names {
            let job = &flow["jobs"][*name];
            let runner = if os == "linux" {
                "ubuntu-24.04"
            } else {
                "macos-15"
            };
            assert_eq!(text(&job["with"]["os"]), runner);
            assert_eq!(text(&job["uses"]), "./.github/workflows/gate-part.yml");
        }
    }
}

#[test]
fn linux_reuses_compiled_dependencies_with_a_manual_control() {
    let flow = workflow(CI);
    assert_eq!(
        flow["on"]["workflow_dispatch"]["inputs"]["rust_cache"]["default"].as_bool(),
        Some(true)
    );
    let linux = &flow["jobs"]["linux"];
    let cached = text(&linux["with"]["rust_cache"]);
    assert_eq!(
        cached,
        text(&flow["jobs"]["linux-rust"]["with"]["rust_cache"])
    );
    assert_eq!(
        cached,
        "${{ github.event_name != 'workflow_dispatch' || inputs.rust_cache == true }}"
    );
    let part = called(text(&linux["uses"]));
    assert_eq!(
        part["on"]["workflow_call"]["inputs"]["rust_cache"]["default"].as_bool(),
        Some(false)
    );
    let cache = named_step(
        &part["jobs"]["part"],
        "name",
        "Cache compiled Rust dependencies",
    );
    assert_eq!(
        text(&cache["if"]),
        "${{ (inputs.rust_cache || inputs.pr_suites) && !inputs.cold }}"
    );
    assert_eq!(
        cache["with"]["cache-workspace-crates"].as_bool(),
        Some(false)
    );
    assert_eq!(text(&cache["with"]["env-vars"]), "ImageOS ImageVersion");
    // The CLI test shares use one key; the replay part reads it and saves nothing.
    assert_eq!(
        text(&cache["with"]["key"]),
        "${{ (inputs.rust_group == 'cli-replay' || inputs.rust_group == 'broken-inputs' || inputs.pr_suites) && 'rust-test-cli-nextest-' || \
         format('{0}-{1}-{2}', inputs.steps, inputs.rust_group, inputs.rust_group != 'cli-nextest' && inputs.shard || '') }}"
    );
    assert_eq!(
        text(&cache["with"]["save-if"]),
        "${{ inputs.rust_group != 'cli-replay' && inputs.rust_group != 'broken-inputs' && github.ref == format('refs/heads/{0}', github.event.repository.default_branch) }}"
    );
}

#[test]
fn a_draft_job_runs_the_suites_its_pull_request_names() {
    let flow = workflow(CI);
    assert_eq!(
        flow["jobs"]["quick"]["with"]["pr_suites"].as_bool(),
        Some(true)
    );
    // Only the draft job reads the pull request text.
    for (name, job) in flow["jobs"].as_hash().unwrap() {
        assert!(
            text(name) == "quick" || job["with"]["pr_suites"].is_badvalue(),
            "{name:?}"
        );
    }
    let part = called(text(&flow["jobs"]["quick"]["uses"]));
    assert_eq!(
        part["on"]["workflow_call"]["inputs"]["pr_suites"]["default"].as_bool(),
        Some(false)
    );
    assert_eq!(text(&part["permissions"]["contents"]), "read");
    let job = &part["jobs"]["part"];
    let read = named_step(job, "id", "pr");
    assert_eq!(text(&read["if"]), "inputs.pr_suites");
    assert_eq!(
        text(&read["run"]).trim_end(),
        "names=\"$(scripts/native-suites.sh pr-line)\"\necho \"suites=$names\" >> \"$GITHUB_OUTPUT\""
    );
    assert_eq!(
        text(&read["env"]["PR_BODY"]),
        "${{ github.event.pull_request.body }}"
    );
    // Untrusted text reaches a shell only as a variable.
    for step in list(&job["steps"]) {
        let run = step["run"].as_str().unwrap_or("");
        assert!(!run.contains("github.event.pull_request"), "{run}");
        assert!(!run.contains("steps.pr."), "{run}");
    }
    let names: Vec<&str> = list(&job["steps"])
        .iter()
        .filter_map(|step| step["name"].as_str())
        .collect();
    let at = |wanted: &str| names.iter().position(|name| *name == wanted).unwrap();
    let tests = "Tests of the suites named in the pull request";
    assert!(at("Suites named in the pull request") < at("Setup (scripts/setup.sh)"));
    assert!(at("Gate part (scripts/check.sh)") < at(tests));
    let tests = named_step(job, "name", tests);
    assert_eq!(text(&tests["if"]), "steps.pr.outputs.suites != ''");
    assert_eq!(text(&tests["run"]), "scripts/check.sh");
    assert_eq!(text(&tests["env"]["CHECK_STEPS"]), "rust-test");
    assert_eq!(text(&tests["env"]["RUST_TEST_GROUP"]), "cli-nextest");
    assert_eq!(
        text(&tests["env"]["NATIVE_SUITES"]),
        "${{ steps.pr.outputs.suites }}"
    );
    for step in [
        "Install nextest (pinned release, checked SHA-256)",
        "Require plain replay to refuse on CI",
        "Replay recorded Rust steps without Python or a virtual environment",
    ] {
        let condition = text(&named_step(job, "name", step)["if"]);
        assert!(
            condition.contains("steps.pr.outputs.suites != ''"),
            "{step}"
        );
    }
}

#[test]
fn a_draft_job_lints_the_changed_crates_after_its_suites() {
    let part = workflow("gate-part.yml");
    let steps = list(&part["jobs"]["part"]["steps"]);
    let at = |name: &str| {
        steps
            .iter()
            .position(|step| step["name"].as_str() == Some(name))
            .unwrap()
    };
    let lint = at("Clippy for the changed crates");
    assert!(at("Tests of the suites named in the pull request") < lint);
    assert_eq!(text(&steps[lint]["if"]), "inputs.pr_suites");
    assert_eq!(text(&steps[lint]["run"]), "scripts/clippy-changed.sh");
}

/// The arguments the draft lint gives Cargo for a branch that changes `files`.
fn linted(files: &[&str]) -> String {
    let (_temp, repo) = check_repo();
    executable(
        &repo.join("scripts/clippy-changed.sh"),
        &fs::read_to_string(root().join("scripts/clippy-changed.sh")).unwrap(),
    );
    executable(&repo.join("cargo"), "#!/bin/sh\necho \"$*\" >> ran\n");
    for (dir, name) in [("crates/day", "sample-day"), ("xtask", "sample-xtask")] {
        write(
            &repo.join(dir).join("Cargo.toml"),
            &format!("[package]\nname = \"{name}\"\n[[bin]]\nname = \"other\"\n"),
        );
    }
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "base"]);
    git(&repo, &["branch", "base"]);
    for file in files {
        write(&repo.join(file), "changed\n// more\n");
    }
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "change", "--allow-empty"]);
    let out = Command::new("scripts/clippy-changed.sh")
        .arg("base")
        .current_dir(&repo)
        .env("PATH", format!("{}:/usr/bin:/bin", repo.display()))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    fs::read_to_string(repo.join("ran")).unwrap_or_default()
}

#[test]
fn the_draft_lint_covers_each_changed_crate_once() {
    let rest = "--all-targets -- -D warnings\n";
    assert_eq!(
        linted(&[
            "crates/day/src/a.rs",
            "crates/day/tests/b.rs",
            "xtask/src/c.rs"
        ]),
        format!("clippy --locked -p sample-day -p sample-xtask {rest}")
    );
    assert_eq!(linted(&["docs/a.md", "crates/gone/src/a.rs"]), "");
    assert_eq!(
        linted(&["Cargo.lock", "crates/day/src/a.rs"]),
        format!("clippy --locked --workspace {rest}")
    );
}

#[test]
fn cargo_and_playwright_restore_on_prs_but_save_only_on_the_default_branch() {
    for (file, job, cache_id) in [
        ("gate-part.yml", "part", "cargo-cache"),
        ("gate-part.yml", "part", "playwright-cache"),
        ("public-readiness.yml", "public-readiness", "cargo-cache"),
    ] {
        let flow = workflow(file);
        let job = &flow["jobs"][job];
        let restore = named_step(job, "id", cache_id);
        let key = format!("${{{{ steps.{cache_id}.outputs.cache-primary-key }}}}");
        let save = list(&job["steps"])
            .iter()
            .find(|s| {
                s["uses"]
                    .as_str()
                    .is_some_and(|u| u.starts_with("actions/cache/save@"))
                    && s["with"]["key"].as_str() == Some(key.as_str())
            })
            .unwrap();
        assert!(text(&restore["uses"]).starts_with("actions/cache/restore@"));
        assert!(!restore["if"].as_str().unwrap_or("").contains("github.ref"));
        let condition = text(&save["if"]);
        for wanted in [
            "github.ref == format('refs/heads/{0}', github.event.repository.default_branch)"
                .to_owned(),
            format!("steps.{cache_id}.outputs.cache-primary-key != ''"),
            format!("steps.{cache_id}.outputs.cache-hit != 'true'"),
        ] {
            assert!(condition.contains(&wanted), "{file} {cache_id}: {wanted}");
        }
        assert!(
            !restore["with"]["path"].is_badvalue(),
            "{file} {cache_id}: path"
        );
        assert_eq!(
            to_json(&save["with"]["path"]),
            to_json(&restore["with"]["path"])
        );
    }
}

#[test]
fn only_linux_browser_jobs_build_a_disposable_cli() {
    let flow = workflow("gate-part.yml");
    let job = &flow["jobs"]["part"];
    let profile = named_step(job, "name", "Configure the disposable Linux browser CLI");
    let setup = named_step(job, "id", "setup");
    let steps = list(&job["steps"]);
    let index = |step: &Yaml| steps.iter().position(|item| item == step).unwrap();
    assert!(index(profile) < index(setup));
    assert!(text(&profile["run"]).contains(".github/browser-cargo.toml"));
    assert_eq!(text(&flow["env"]["E2E_JOBS"]), "2");
    for (os, steps, browser) in [
        ("ubuntu-24.04", "e2e", true),
        ("ubuntu-24.04", "rust-test", false),
        ("macos-15", "e2e", false),
    ] {
        let ctx = json!({"inputs":{"steps":steps, "os":os}});
        assert_eq!(truthy(&expr(text(&profile["if"]), &ctx)), browser);
    }
    let config = fs::read_to_string(root().join(".github/browser-cargo.toml")).unwrap();
    let settings: toml::Value = toml::from_str(&config).unwrap();
    let packages = settings["profile"]["release"]["package"]
        .as_table()
        .unwrap();
    assert_eq!(
        packages["careerbrew-cli"]["opt-level"].as_integer(),
        Some(0)
    );
    assert!(!packages.contains_key("careerbrew-setup"));
    // Cargo only warns about a name that no crate has any more.
    for name in packages.keys() {
        let folder = name.strip_prefix("careerbrew-").unwrap();
        let folder = if folder == "cli" { "cbcli" } else { folder };
        let manifest =
            fs::read_to_string(root().join("crates").join(folder).join("Cargo.toml")).unwrap();
        assert!(manifest.contains(&format!("name = \"{name}\"")), "{name}");
    }
}

#[test]
fn only_parts_that_run_no_stories_skip_the_release_build() {
    let skipping = |os: &str| -> BTreeSet<String> {
        parts(os)
            .iter()
            .filter(|p| p["skip_release"].as_bool() == Some(true))
            .map(part_name)
            .collect()
    };
    assert_eq!(
        skipping("linux"),
        set(&[
            "checks",
            "native",
            "native-cli-1",
            "native-cli-2",
            "native-cli-census",
            "xtask",
            "broken-inputs-1",
            "broken-inputs-2",
            "broken-inputs-3",
            "broken-inputs-4",
            "broken-inputs-5",
            "broken-inputs-6",
        ])
    );
    assert_eq!(skipping("macos"), set(&["native-2"]));
    let flag = "${{ matrix.part.skip_release == true }}";
    for name in ["linux", "linux-rust"] {
        let job = &workflow(CI)["jobs"][name];
        assert_eq!(text(&job["with"]["skip_release"]), flag);
    }
    let job = &workflow(CI)["jobs"]["linux-rust"];
    let nightly = &workflow(NIGHTLY)["jobs"]["macos"];
    assert_eq!(text(&nightly["with"]["skip_release"]), flag);
    let flow = called(text(&job["uses"]));
    assert_eq!(
        flow["on"]["workflow_call"]["inputs"]["skip_release"]["default"].as_bool(),
        Some(false)
    );
    let setup = named_step(&flow["jobs"]["part"], "name", "Setup (scripts/setup.sh)");
    assert_eq!(
        text(&setup["env"]["SETUP_SKIP_RELEASE"]),
        "${{ inputs.skip_release && '1' || '0' }}"
    );
}

/// Every step name in scripts/check.sh, once each.
fn gate_steps() -> BTreeSet<String> {
    let body = fs::read_to_string(root().join("scripts/check.sh")).unwrap();
    let code: Vec<&str> = body
        .lines()
        .map(|line| line.split('#').next().unwrap_or(""))
        .collect();
    let code = code.join("\n");
    Regex::new(r"step ([a-z0-9-]+) ")
        .unwrap()
        .captures_iter(&code)
        .filter(|c| {
            let before = code[..c.get(0).unwrap().start()].chars().next_back();
            !before.is_some_and(|b| b.is_alphanumeric() || "_#-".contains(b))
        })
        .map(|c| c[1].to_owned())
        .collect()
}

#[test]
fn the_parts_run_every_gate_step_exactly_once() {
    // The JavaScript-only steps (a root package.json) never run here; evals
    // run only with CHECK_EVALS=1.
    let mut expected = gate_steps();
    expected.remove("evals");
    expected.remove("unit");
    for os in OSES {
        let mut seen: Vec<String> = Vec::new();
        for part in parts(os) {
            let names = part_steps(&part);
            if names.contains(&"e2e") {
                // e2e runs in every e2e shard; the shards split its stories.
                assert_eq!(names, ["e2e"], "an e2e part runs only e2e");
                continue;
            }
            // The Rust selection test checks the extra parts.
            if names == ["rust-test"] && part_name(&part) != "native" {
                continue;
            }
            seen.extend(names.iter().map(|n| (*n).to_owned()));
        }
        seen.push("e2e".into());
        let unique: BTreeSet<String> = seen.iter().cloned().collect();
        assert_eq!(seen.len(), unique.len(), "{os}: a step runs in two parts");
        assert_eq!(unique, expected, "{os}");
    }
}

#[test]
fn the_e2e_parts_name_every_shard_once() {
    for os in OSES {
        let mut shards: Vec<String> = parts(os)
            .iter()
            .filter(|p| part_steps(p).contains(&"e2e"))
            .map(|p| text(&p["shard"]).to_owned())
            .collect();
        shards.sort();
        let totals: BTreeSet<&str> = shards
            .iter()
            .map(|s| s.split_once('/').unwrap().1)
            .collect();
        assert_eq!(totals.len(), 1, "{shards:?}");
        let n: usize = totals.into_iter().next().unwrap().parse().unwrap();
        let wanted: Vec<String> = (1..=n).map(|i| format!("{i}/{n}")).collect();
        assert_eq!(shards, wanted);
    }
}

#[test]
fn each_os_has_one_required_check_name_that_waits_for_all_its_parts() {
    let ci = workflow(CI);
    let nightly = workflow(NIGHTLY);
    let linux = &ci["jobs"]["gate-linux"];
    let macos = &nightly["jobs"]["nightly-macos"];
    assert_eq!(
        words(&linux["needs"]),
        ["classify", "readiness", "marker", "linux", "linux-rust"]
    );
    assert_eq!(text(&macos["name"]), "nightly (macos-15)");
    assert_eq!(words(&macos["needs"]), ["macos", "transport-repeat"]);
    assert!(text(&linux["if"]).contains("always()"));
    assert!(text(&macos["if"]).contains("!cancelled()"));
    for (job, verdict) in [
        (linux, "= success ]"),
        (macos, "scripts/nightly-verdict.sh"),
    ] {
        assert!(list(&job["steps"])
            .iter()
            .any(|s| s["run"].as_str().unwrap_or("").contains(verdict)));
    }
    for name in ["linux", "linux-rust"] {
        let condition = text(&ci["jobs"][name]["if"]);
        assert!(condition.contains("github.event_name != 'pull_request'"));
        assert!(condition.contains("needs.classify.result == 'success'"));
        assert!(condition.contains("needs.classify.outputs.docs_only == 'false'"));
        assert_eq!(
            condition.contains("needs.classify.outputs.web_only == 'false'"),
            name == "linux-rust"
        );
    }
    let names = |job: &str| -> BTreeSet<String> {
        list(&ci["jobs"][job]["strategy"]["matrix"]["part"])
            .iter()
            .map(part_name)
            .collect()
    };
    assert_eq!(names("linux"), set(&["checks", "e2e-1", "e2e-2"]));
    let mut rust = set(&["native", "native-cli-census", "xtask"]);
    rust.extend(set(&NATIVE_CLI));
    assert_eq!(names("linux-rust"), rust);
    assert_eq!(names("broken-inputs"), set(&BROKEN_INPUTS));
}

// ---------- the shell of the workflow steps ----------

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn write(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn executable(path: &Path, body: &str) {
    write(path, body);
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn bash(script: &str, dir: &Path, vars: &[(&str, &str)]) -> Output {
    Command::new("bash")
        .args(["-ec", script])
        .current_dir(dir)
        .envs(vars.iter().copied())
        .output()
        .unwrap()
}

#[test]
fn pr_diff_classifies_both_sides_of_every_path() {
    type Case = (&'static [&'static str], &'static [&'static str], [bool; 2]);
    let cases: [Case; 10] = [
        (&[], &[], [false, false]),
        (&[], &["README.md", "docs/nested/guide.md"], [true, false]),
        (&[], &["code\nREADME.md"], [false, false]),
        (
            &[],
            &["web/src/app.ts", "web/code\nsrc/cli.rs"],
            [false, true],
        ),
        (&[], &["src/code\nweb/app.ts"], [false, false]),
        (&[], &["README.md", "web/src/app.ts"], [false, false]),
        (&[], &["src/cli.rs", "web/src/app.ts"], [false, false]),
        (&["outside.ts"], &["web/app.ts"], [false, false]),
        (&["web/app.ts"], &["outside.ts"], [false, false]),
        (&["web/app.ts"], &[], [false, true]),
    ];
    let ci = workflow(CI);
    let job = &ci["jobs"]["classify"];
    for flag in ["docs_only", "web_only"] {
        assert_eq!(
            text(&job["outputs"][flag]),
            format!("${{{{ steps.paths.outputs.{flag} }}}}")
        );
    }
    let paths = text(&named_step(job, "id", "paths")["run"]);
    for (before, after, [docs, web]) in cases {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        git(dir, &["init", "-q"]);
        let commit = |files: &[&str]| {
            for name in files {
                write(&dir.join(name), "test data");
            }
            git(dir, &["add", "-A"]);
            git(dir, &["commit", "--allow-empty", "-qm", "fixture"]);
        };
        commit(before);
        let base = git(dir, &["rev-parse", "HEAD"]);
        for name in before {
            fs::remove_file(dir.join(name)).unwrap();
        }
        commit(after);
        let output = dir.join("output");
        let target = output.to_str().unwrap();
        let temp_dir = dir.to_str().unwrap();
        let mut vars = vec![
            ("BASE", base.as_str()),
            ("GITHUB_OUTPUT", target),
            ("RUNNER_TEMP", temp_dir),
        ];
        let got = bash(paths, dir, &vars);
        assert!(got.status.success(), "{after:?}: {got:?}");
        assert_eq!(
            fs::read_to_string(&output).unwrap(),
            format!("docs_only={docs}\nweb_only={web}\n"),
            "{before:?} {after:?}"
        );
        fs::remove_file(&output).unwrap();
        vars[0].1 = "missing-tree";
        assert!(!bash(paths, dir, &vars).status.success());
        assert!(!output.exists());
    }
}

fn summary_passes(vars: &[(&str, &str)]) -> bool {
    let step = ci_step("gate-linux", "Require the selected checks");
    bash(text(&step["run"]), root(), vars).status.success()
}

#[test]
fn classified_pr_selects_parts_before_readiness_finishes() {
    let ci = workflow(CI);
    let jobs = &ci["jobs"];
    let call = &jobs["readiness"];
    assert_eq!(text(&call["needs"]), "classify");
    let flow = called(text(&call["uses"]));
    let job = &flow["jobs"]["public-readiness"];
    let docs = named_step(job, "name", "Documentation and safety checks");
    for (docs_only, web_only, linux, rust) in [
        ("true", "false", false, false),
        ("false", "true", true, false),
        ("false", "false", true, true),
    ] {
        let mut context = json!({
            "github": {"event_name": "pull_request", "event": {"pull_request": {"draft": false}}},
            "needs": {"classify": {"result": "success", "outputs": {
                "docs_only": docs_only, "web_only": web_only
            }}},
        });
        for (name, selected) in [("linux", linux), ("linux-rust", rust)] {
            assert_eq!(
                truthy(&expr(text(&jobs[name]["if"]), &context)),
                selected,
                "{name}"
            );
        }
        let input = expr(text(&call["with"]["docs_only"]), &context);
        context["inputs"] = json!({"docs_only": input});
        assert_eq!(
            truthy(&expr(text(&docs["if"]), &context)),
            docs_only == "true"
        );
    }
}

#[test]
fn ready_pr_without_classification_skips_both_matrices_and_fails_the_gate() {
    let ci = workflow(CI);
    let jobs = &ci["jobs"];
    let summary = &jobs["gate-linux"];
    let step = named_step(summary, "name", "Require the selected checks");
    let vars = [
        ("EVENT", "pull_request"),
        ("READY", "skipped"),
        ("DOCS", ""),
        ("WEB", ""),
        ("RESULT", "skipped"),
        ("RUST_RESULT", "skipped"),
    ];
    for result in ["failure", "cancelled", "skipped"] {
        let context = json!({
            "github": {"event_name": "pull_request", "event": {"pull_request": {"draft": false}}},
            "cancelled": result == "cancelled",
            "needs": {
                "classify": {"result": result, "outputs": {}},
                "readiness": {"result": "skipped"},
                "linux": {"result": "skipped"},
                "linux-rust": {"result": "skipped"},
            },
        });
        for name in ["linux", "linux-rust"] {
            assert!(
                !truthy(&expr(text(&jobs[name]["if"]), &context)),
                "{result} {name}"
            );
        }
        assert!(truthy(&expr(text(&summary["if"]), &context)), "{result}");
        assert_eq!(expr(text(&summary["name"]), &context), "local-gate");
        for (name, expected) in vars {
            let value = expr(text(&step["env"][name]), &context);
            assert_eq!(
                value.as_str().unwrap_or_default(),
                expected,
                "{result} {name}"
            );
        }
        assert!(!summary_passes(&vars), "{result}");
    }
}

#[test]
fn ready_pr_requires_readiness_even_with_two_green_matrices() {
    let ci = workflow(CI);
    let jobs = &ci["jobs"];
    for name in ["linux", "linux-rust"] {
        assert_eq!(words(&jobs[name]["needs"]), ["classify", "marker"]);
    }
    let summary = &jobs["gate-linux"];
    assert!(words(&summary["needs"]).contains(&"readiness".to_owned()));
    let step = ci_step("gate-linux", "Require the selected checks");
    assert_eq!(text(&step["env"]["READY"]), "${{ needs.readiness.result }}");
    for ready in ["failure", "cancelled", "skipped"] {
        let context = json!({
            "github": {"event_name": "pull_request", "event": {"pull_request": {"draft": false}}},
            "cancelled": ready == "cancelled",
            "needs": {
                "readiness": {"result": ready},
                "linux": {"result": "success"},
                "linux-rust": {"result": "success"},
            },
        });
        assert!(truthy(&expr(text(&summary["if"]), &context)), "{ready}");
        assert_eq!(expr(text(&summary["name"]), &context), "local-gate");
        assert!(
            !summary_passes(&[
                ("EVENT", "pull_request"),
                ("READY", ready),
                ("DOCS", "false"),
                ("WEB", "false"),
                ("RESULT", "success"),
                ("RUST_RESULT", "success"),
            ]),
            "{ready}"
        );
    }
}

#[test]
fn required_linux_summary_checks_the_selected_parts() {
    // event, readiness, docs only, web only, checks, rust, passes
    for (event, ready, docs, web, checks, rust, passes) in [
        (
            "pull_request",
            "success",
            "true",
            "false",
            "skipped",
            "skipped",
            true,
        ),
        (
            "pull_request",
            "success",
            "false",
            "true",
            "success",
            "skipped",
            true,
        ),
        (
            "pull_request",
            "success",
            "false",
            "false",
            "success",
            "success",
            true,
        ),
        (
            "pull_request",
            "failure",
            "true",
            "false",
            "skipped",
            "skipped",
            false,
        ),
        (
            "pull_request",
            "skipped",
            "false",
            "false",
            "success",
            "success",
            false,
        ),
        (
            "pull_request",
            "success",
            "",
            "",
            "skipped",
            "skipped",
            false,
        ),
        (
            "pull_request",
            "success",
            "false",
            "",
            "success",
            "skipped",
            false,
        ),
        (
            "pull_request",
            "success",
            "true",
            "true",
            "skipped",
            "skipped",
            false,
        ),
        (
            "pull_request",
            "success",
            "false",
            "false",
            "success",
            "skipped",
            false,
        ),
        (
            "pull_request",
            "success",
            "false",
            "false",
            "success",
            "failure",
            false,
        ),
        (
            "pull_request",
            "success",
            "false",
            "true",
            "failure",
            "skipped",
            false,
        ),
        (
            "pull_request",
            "success",
            "false",
            "true",
            "cancelled",
            "skipped",
            false,
        ),
        ("push", "skipped", "", "", "success", "success", true),
        ("push", "skipped", "", "", "success", "skipped", false),
        ("schedule", "skipped", "", "", "success", "success", true),
        (
            "workflow_dispatch",
            "skipped",
            "",
            "",
            "success",
            "success",
            true,
        ),
    ] {
        let got = summary_passes(&[
            ("EVENT", event),
            ("GATED", ""),
            ("READY", ready),
            ("DOCS", docs),
            ("WEB", web),
            ("RESULT", checks),
            ("RUST_RESULT", rust),
        ]);
        assert_eq!(got, passes, "{event} {ready} {docs} {web} {checks} {rust}");
    }
}

// ---------- which jobs each event runs ----------

/// The subset of a GitHub expression that ci.yml uses. A missing property is
/// null, which equals "" as in Actions; `&&` and `||` return values.
struct Expr<'a> {
    tokens: Vec<String>,
    at: usize,
    context: &'a Value,
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

impl Expr<'_> {
    fn take(&mut self, token: &str) -> bool {
        let found = self.tokens.get(self.at).is_some_and(|t| t == token);
        self.at += usize::from(found);
        found
    }

    fn or(&mut self) -> Value {
        let mut left = self.and();
        while self.take("||") {
            let right = self.and();
            if !truthy(&left) {
                left = right;
            }
        }
        left
    }

    fn and(&mut self) -> Value {
        let mut left = self.compare();
        while self.take("&&") {
            let right = self.compare();
            if truthy(&left) {
                left = right;
            }
        }
        left
    }

    fn compare(&mut self) -> Value {
        let left = self.unary();
        let negate = if self.take("==") {
            false
        } else if self.take("!=") {
            true
        } else {
            return left;
        };
        let right = self.unary();
        let same = match (&left, &right) {
            (Value::Null, Value::String(s)) | (Value::String(s), Value::Null) => s.is_empty(),
            _ => left == right,
        };
        Value::Bool(same != negate)
    }

    fn unary(&mut self) -> Value {
        if self.take("!") {
            let value = self.unary();
            return Value::Bool(!truthy(&value));
        }
        if self.take("(") {
            let value = self.or();
            assert!(self.take(")"), "{:?}", self.tokens);
            return value;
        }
        let token = self.tokens[self.at].clone();
        self.at += 1;
        if let Some(quoted) = token.strip_prefix('\'') {
            return json!(quoted.trim_end_matches('\''));
        }
        match token.as_str() {
            "true" => json!(true),
            "false" => json!(false),
            "always" | "cancelled" => {
                assert!(self.take("(") && self.take(")"));
                json!(token == "always" || self.context["cancelled"] == true)
            }
            path => path
                .split('.')
                .fold(self.context, |node, key| &node[key])
                .clone(),
        }
    }
}

fn expr(source: &str, context: &Value) -> Value {
    let source = source.trim();
    let source = source.strip_prefix("${{").unwrap_or(source);
    let source = source.strip_suffix("}}").unwrap_or(source);
    let token = Regex::new(r"'[^']*'|\|\||&&|==|!=|!|\(|\)|[A-Za-z0-9_.-]+").unwrap();
    let mut parsed = Expr {
        tokens: token
            .find_iter(source)
            .map(|m| m.as_str().to_owned())
            .collect(),
        at: 0,
        context,
    };
    let value = parsed.or();
    assert_eq!(parsed.at, parsed.tokens.len(), "{source}");
    value
}

/// The part jobs one run starts, and the name of its summary check (None: no
/// summary).
fn run_of(
    event: &str,
    draft: Option<bool>,
    part: Option<&str>,
    hit: Option<&str>,
) -> (BTreeSet<String>, Option<String>) {
    let ci = workflow(CI);
    let jobs = &ci["jobs"];
    let part_flow = workflow("gate-part.yml");
    let typed = &part_flow["on"]["workflow_call"]["inputs"];
    let pull = draft.map_or(json!({}), |d| json!({"draft": d}));
    let event_context = json!({"github": {"event_name": event, "event": {"pull_request": pull}}});
    let classify = truthy(&expr(text(&jobs["classify"]["if"]), &event_context));
    let classification = if classify {
        json!({"result": "success", "outputs": {"docs_only": "false", "web_only": "false"}})
    } else {
        json!({"result": "skipped"})
    };
    let mut context = json!({
        "github": {"event_name": event, "event": {"pull_request": pull}},
        "inputs": part.map_or(json!({}), |p| json!({"part": p})),
        "needs": {
            "classify": classification,
            "marker": {"outputs": hit.map_or(json!({}), |h| json!({"hit": h}))},
        },
    });
    let holds = |node: &Yaml, context: &Value| truthy(&expr(text(node), context));
    let mut started = BTreeSet::new();
    if classify {
        started.insert("classify".to_owned());
    }
    for name in [
        "readiness",
        "quick",
        "restic",
        "record-steps",
        "proof",
        "story-trace",
    ] {
        if holds(&jobs[name]["if"], &context) {
            started.insert(name.to_owned());
        }
    }
    for name in ["linux", "broken-inputs", "linux-rust"] {
        if !holds(&jobs[name]["if"], &context) {
            continue;
        }
        for entry in list(&jobs[name]["strategy"]["matrix"]["part"]) {
            context["matrix"] = json!({"part": to_json(entry)});
            // GitHub refuses an empty value for a true-or-false input: the part
            // then fails without a job or a log, and local-gate is red.
            for (key, input) in jobs[name]["with"].as_hash().unwrap() {
                let key = text(key);
                if typed[key]["type"].as_str() == Some("boolean") && input.as_str().is_some() {
                    let value = expr(text(input), &context);
                    assert!(
                        value.is_boolean(),
                        "{event}: {} {key} is {value}",
                        part_name(entry)
                    );
                }
            }
            let selected = &jobs[name]["with"]["selected"];
            if selected.is_badvalue() || holds(selected, &context) {
                assert!(
                    started.insert(part_name(entry)),
                    "duplicate {}",
                    part_name(entry)
                );
                if let Some(selector) = jobs[name]["with"]["partner"].as_str() {
                    let partner = expr(selector, &context);
                    if let Some(name) = partner.as_str().filter(|s| !s.is_empty()) {
                        assert!(started.insert(name.into()), "duplicate {name}");
                    }
                }
            }
        }
    }
    let summary = &jobs["gate-linux"];
    if !holds(&summary["if"], &context) {
        return (started, None);
    }
    let name = text(&summary["name"]);
    let name = if name.contains("${{") {
        expr(name, &context).as_str().unwrap().to_owned()
    } else {
        name.to_owned()
    };
    (started, Some(name))
}

fn whole_gate() -> (BTreeSet<String>, Option<String>) {
    (set(&HEAVY), Some("local-gate".into()))
}

#[test]
fn a_draft_runs_only_the_quick_job_and_cannot_report_the_required_check() {
    assert_eq!(
        run_of("pull_request", Some(true), None, None),
        (set(&["quick"]), None)
    );
    let ci = workflow(CI);
    // Even if GitHub listed the skipped summary, its name on a draft is not
    // the required one.
    let draft = json!({"github": {"event_name": "pull_request", "event": {"pull_request": {"draft": true}}}});
    assert_ne!(
        expr(text(&ci["jobs"]["gate-linux"]["name"]), &draft),
        json!("local-gate")
    );
    assert!(values(&ci["jobs"])
        .iter()
        .all(|job| job["name"].as_str() != Some("local-gate")));
    assert_eq!(
        text(&ci["jobs"]["quick"]["with"]["steps"])
            .split_whitespace()
            .collect::<Vec<_>>(),
        [
            "docs",
            "leaks",
            "format",
            "lint",
            "handover-ledger",
            "unit-test-map",
            "release-additions",
            "rust-fmt",
            "rust-inventory"
        ]
    );
}

#[test]
fn ready_for_review_starts_the_whole_gate() {
    assert!(words(&workflow(CI)["on"]["pull_request"]["types"])
        .contains(&"ready_for_review".to_owned()));
    let (mut jobs, check) = whole_gate();
    jobs.extend(set(&["classify", "readiness"]));
    assert_eq!(
        run_of("pull_request", Some(false), None, None),
        (jobs, check)
    );
}

#[test]
fn full_gates_include_the_settings_census_and_nightly_adds_damaged_files() {
    let mut nightly = set(&HEAVY);
    nightly.extend(set(&BROKEN_INPUTS));
    assert_eq!(
        run_of("schedule", None, None, None),
        (nightly, Some("local-gate".into()))
    );
    for (event, draft, part) in [
        ("pull_request", Some(false), None),
        ("push", None, None),
        ("workflow_dispatch", None, Some("all")),
    ] {
        let (mut jobs, check) = whole_gate();
        if event == "pull_request" {
            jobs.extend(set(&["classify", "readiness"]));
        }
        assert_eq!(run_of(event, draft, part, None), (jobs, check), "{event}");
    }
}

#[test]
fn readiness_still_runs_for_main_and_by_hand() {
    let flow = workflow("public-readiness.yml");
    let on = triggers(&flow);
    assert_eq!(words(&flow["on"]["push"]["branches"]), ["main"]);
    let job = &flow["jobs"]["public-readiness"];
    assert!(job["if"].is_badvalue());
    assert!(job["needs"].is_badvalue());
    for event in ["push", "workflow_dispatch", "workflow_call"] {
        assert!(on.contains(event), "{event}");
    }
}

#[test]
fn a_one_part_dispatch_runs_that_part_and_no_local_gate() {
    let options = [
        "all",
        "checks",
        "e2e",
        "native",
        "native-cli",
        "native-cli-census",
        "broken-inputs",
        "xtask",
        "restic",
        "transport-repeat",
        "record-steps",
        "proof",
        "batch",
        "story-trace",
    ];
    for part in &options[1..] {
        let expected = match *part {
            "e2e" => set(&["e2e-1", "e2e-2"]),
            // No suite names is a quick run: one job.
            "native-cli" => set(&["native-cli-1"]),
            "broken-inputs" => set(&BROKEN_INPUTS),
            // The repeats are no gate part: the dispatch starts none of them.
            "transport-repeat" | "batch" => BTreeSet::new(),
            other => set(&[other]),
        };
        assert_eq!(
            run_of("workflow_dispatch", None, Some(part), None),
            (expected, None),
            "{part}"
        );
    }
    let ci = workflow(CI);
    assert_eq!(
        words(&ci["on"]["workflow_dispatch"]["inputs"]["part"]["options"]),
        options
    );
    let part = workflow("gate-part.yml");
    assert_eq!(text(&part["jobs"]["part"]["if"]), "inputs.selected");
}

fn ends_with_replay_check(steps: &[Yaml]) -> bool {
    steps.last().is_some_and(|step| {
        step["if"].as_str()
            == Some(
                "always() && (steps.rust-replay.outcome == 'failure' || steps.yaml-replay.outcome == 'failure')",
            )
            && step["run"].as_str() == Some("exit 1")
            && step["continue-on-error"].is_badvalue()
    })
}

#[test]
fn replay_failures_allow_cli_tests_and_fail_the_part_at_the_end() {
    let workflow = workflow("gate-part.yml");
    let steps = list(&workflow["jobs"]["part"]["steps"]);
    let position = |key: &str, value: &str| {
        steps
            .iter()
            .position(|step| step[key].as_str() == Some(value))
            .unwrap_or_else(|| panic!("missing workflow step {key}={value}"))
    };
    let plain = position("name", "Require plain replay to refuse on CI");
    let rust = position("id", "rust-replay");
    let yaml = position("id", "yaml-replay");
    let gate = position("name", "Gate part (scripts/check.sh)");

    assert!(plain < rust && rust < yaml && yaml < gate && gate < steps.len() - 1);
    let cli_only = Some(
        "inputs.rust_group == 'cli-replay' || inputs.suites != '' || steps.pr.outputs.suites != ''",
    );
    assert_eq!(steps[plain]["if"].as_str(), cli_only);
    assert!(steps[plain]["continue-on-error"].is_badvalue());
    let guard = text(&steps[plain]["run"]);
    assert!(guard.contains("CI=true scripts/step-oracle.sh replay 2>"));
    assert!(guard.contains("$status != 2") && guard.contains("CI replay requires --trace"));
    assert!(guard.contains("exit 1"));
    for (step, condition, command) in [
        (
            &steps[rust],
            cli_only,
            r#"bash scripts/no-python.sh replay scripts/step-oracle.sh replay --trace ${names[@]+"${names[@]}"}"#,
        ),
        (
            &steps[yaml],
            Some(
                "inputs.rust_group == 'cli-replay' || contains(inputs.suites, 'pyyaml_emitter') || contains(steps.quick.outputs.suites, 'pyyaml_emitter') || contains(steps.pr.outputs.suites, 'pyyaml_emitter')",
            ),
            "scripts/yaml-oracle.sh replay",
        ),
    ] {
        assert_eq!(step["if"].as_str(), condition);
        assert_eq!(step["continue-on-error"].as_bool(), Some(true));
        assert!(text(&step["run"]).lines().any(|line| line == command));
    }
    // The replay part needs no setup and runs no gate step.
    let setup = position("name", "Setup (scripts/setup.sh)");
    assert_eq!(
        steps[setup]["if"].as_str(),
        Some("inputs.rust_group != 'cli-replay' && inputs.rust_group != 'broken-inputs' && (success() || (!cancelled() && inputs.partner == 'native' && steps.lefthook.outcome == 'success'))")
    );
    assert_eq!(
        steps[gate]["if"].as_str(),
        Some("inputs.rust_group != 'cli-replay' && !inputs.skip_native && (success() || (!cancelled() && inputs.partner == 'native' && steps.setup.outcome == 'success'))")
    );
    let cache = position("name", "Expose the restored cache at the default uv path");
    assert!(text(&steps[cache]["if"]).contains("inputs.rust_group != 'broken-inputs'"));
    assert!(steps[gate]["continue-on-error"].is_badvalue());
    assert!(ends_with_replay_check(steps));
    assert!(!ends_with_replay_check(&steps[..steps.len() - 1]));
}

#[test]
fn only_a_native_cli_dispatch_can_be_short() {
    let ci = workflow(CI);
    let suites = text(&ci["jobs"]["linux-rust"]["with"]["suites"]);
    for (part, named, expected) in [
        (Some("native-cli"), "parity cli", "parity cli"),
        (Some("native-cli"), "", "quick"),
        (Some("native-cli"), "quick", "quick"),
        (Some("native-cli"), "all", ""),
        (Some("all"), "parity", ""),
        (Some("xtask"), "parity", ""),
        (None, "parity", ""),
    ] {
        let mut inputs = json!({"suites": named});
        if let Some(part) = part {
            inputs["part"] = json!(part);
        }
        let got = expr(suites, &json!({"inputs": inputs}));
        assert_eq!(got.as_str(), Some(expected), "{part:?} {named}");
    }
    assert!(ci["jobs"]["linux"]["with"]["suites"].is_badvalue());
}

#[test]
fn only_an_e2e_dispatch_can_name_stories() {
    let ci = workflow(CI);
    let job = &ci["jobs"]["linux"];
    let story = "us-62-notifications";
    for (part, named, expected) in [
        (Some("e2e"), story, story),
        (Some("e2e"), "", ""),
        (Some("e2e"), "all", ""),
        (Some("all"), story, ""),
        (Some("native-cli"), story, ""),
        (None, story, ""),
    ] {
        let mut inputs = json!({"suites": named});
        if let Some(part) = part {
            inputs["part"] = json!(part);
        }
        let got = expr(text(&job["with"]["stories"]), &json!({"inputs": inputs}));
        assert_eq!(got.as_str(), Some(expected), "{part:?} {named}");
    }
    assert!(ci["jobs"]["linux-rust"]["with"]["stories"].is_badvalue());
}

#[test]
fn a_short_e2e_run_starts_one_job() {
    let ci = workflow(CI);
    let job = &ci["jobs"]["linux"];
    let started = |suites: &str| -> Vec<String> {
        list(&job["strategy"]["matrix"]["part"])
            .iter()
            .filter(|part| {
                let context = json!({
                    "inputs": {"part": "e2e", "suites": suites},
                    "matrix": {"part": to_json(part)},
                });
                truthy(&expr(text(&job["with"]["selected"]), &context))
            })
            .map(part_name)
            .collect()
    };
    assert_eq!(started("us-62-notifications"), ["e2e-1"]);
    for whole in ["", "all"] {
        assert_eq!(started(whole), ["e2e-1"], "{whole}");
    }
}

#[test]
fn the_story_names_are_checked_before_setup_and_never_pasted_into_a_script() {
    let part = workflow("gate-part.yml");
    let steps = list(&part["jobs"]["part"]["steps"]);
    let at = |name: &str| {
        steps
            .iter()
            .position(|step| step["name"].as_str() == Some(name))
            .unwrap()
    };
    let check = &steps[at("Check the story names")];
    assert!(at("Check the story names") < at("Setup (scripts/setup.sh)"));
    assert_eq!(text(&check["run"]), "scripts/e2e.sh check \"$STORIES\"");
    assert_eq!(text(&check["env"]["STORIES"]), "${{ inputs.stories }}");
    for flow in [workflow(CI), part] {
        for job in values(&flow["jobs"]) {
            for step in job["steps"].as_vec().into_iter().flatten() {
                let script = step["run"].as_str().unwrap_or_default();
                assert!(
                    !script.contains("inputs.suites") && !script.contains("inputs.stories"),
                    "{script}"
                );
            }
        }
    }
}

#[test]
fn a_short_native_cli_run_starts_one_job() {
    let ci = workflow(CI);
    let job = &ci["jobs"]["linux-rust"];
    let started = |suites: &str| -> Vec<String> {
        list(&job["strategy"]["matrix"]["part"])
            .iter()
            .filter(|part| {
                let context = json!({
                    "inputs": {"part": "native-cli", "suites": suites},
                    "matrix": {"part": to_json(part)},
                });
                truthy(&expr(text(&job["with"]["selected"]), &context))
            })
            .map(part_name)
            .collect()
    };
    for short in ["parity cli", "", "quick"] {
        assert_eq!(started(short), ["native-cli-1"], "{short}");
    }
    assert_eq!(
        started("all"),
        ["native-cli-replay", "native-cli-1", "native-cli-2"]
    );
}

#[test]
fn the_replay_part_saves_no_shared_cache() {
    // It runs no setup, so what it downloads is only a part of each cache.
    let flow = workflow("gate-part.yml");
    let steps = list(&flow["jobs"]["part"]["steps"]);
    let uv = steps
        .iter()
        .find(|s| {
            s["uses"]
                .as_str()
                .is_some_and(|u| u.starts_with("astral-sh/setup-uv@"))
        })
        .unwrap();
    assert!(text(&uv["with"]["enable-cache"]).contains("inputs.rust_group != 'cli-replay'"));
    assert_eq!(text(&uv["if"]), "inputs.rust_group != 'broken-inputs'");
    let save = named_step(&flow["jobs"]["part"], "name", "Save locked Cargo downloads");
    assert!(text(&save["if"]).starts_with("inputs.rust_group != 'cli-replay' &&"));
}

#[test]
fn linux_runs_the_python_guard_by_default() {
    let flow = workflow(CI);
    let jobs = &flow["jobs"];
    assert_eq!(jobs["linux-rust"]["with"]["rehearse"].as_bool(), Some(true));
    assert_eq!(
        text(&jobs["linux"]["with"]["rehearse"]),
        "${{ matrix.part.steps == 'e2e' || (inputs.rehearse == true && inputs.part == 'checks') }}"
    );
    let part = workflow("gate-part.yml");
    let gate = named_step(
        &part["jobs"]["part"],
        "name",
        "Gate part (scripts/check.sh)",
    );
    assert_eq!(text(&gate["env"]["REHEARSE"]), "${{ inputs.rehearse }}");
    assert!(text(&gate["run"]).contains("exec bash scripts/no-python.sh gate"));
    let steps = list(&part["jobs"]["part"]["steps"]);
    let guarded: Vec<_> = steps
        .iter()
        .filter(|step| {
            step["if"].as_str().is_some_and(|condition| {
                condition.contains("xtask-nextest")
                    && condition.starts_with("(inputs.rust_group == 'xtask' ")
            }) || step["id"].as_str() == Some("yaml-replay")
        })
        .collect();
    assert_eq!(guarded.len(), 5);
    for step in guarded {
        assert_eq!(
            text(&step["shell"]),
            "bash scripts/no-python.sh replay bash -e {0}"
        );
        assert_eq!(text(&step["env"]["REHEARSE"]), "${{ inputs.rehearse }}");
    }
}

#[test]
fn the_cli_test_shares_name_every_share_once() {
    let shares: Vec<String> = parts("linux")
        .iter()
        .filter(|p| p["rust_group"].as_str() == Some("cli-nextest"))
        .map(|p| text(&p["shard"]).to_owned())
        .collect();
    assert_eq!(shares, ["1/2", "2/2"]);
    let damaged: Vec<String> = parts("linux")
        .iter()
        .filter(|p| p["rust_group"].as_str() == Some("broken-inputs"))
        .map(|p| text(&p["shard"]).to_owned())
        .collect();
    assert_eq!(damaged, ["1/6", "2/6", "3/6", "4/6", "5/6", "6/6"]);
    // Each job must get its own share. A fixed value would leave half of the tests unrun.
    let flow = workflow("gate-part.yml");
    let gate = named_step(
        &flow["jobs"]["part"],
        "name",
        "Gate part (scripts/check.sh)",
    );
    assert_eq!(
        text(&gate["env"]["NATIVE_SHARD"]),
        "${{ (inputs.rust_group == 'cli-nextest' || inputs.rust_group == 'broken-inputs') && inputs.shard || '' }}"
    );
}

#[test]
fn a_wrong_cli_share_fails_before_any_test() {
    let (_temp, repo) = check_repo();
    write(&repo.join("Cargo.toml"), "");
    executable(
        &repo.join("cargo"),
        "#!/bin/sh\ncase \"$1 $2\" in \"test \"*|\"nextest run\") echo \"$*\" >> ran ;; esac\n",
    );
    for share in ["0/2", "3/2", "2", "1/2 "] {
        let status = gate_command(&repo)
            .env("PATH", format!("{}:/usr/bin:/bin", repo.display()))
            .env("CHECK_STEPS", "rust-test")
            .env("CHECK_EVALS", "0")
            .env("RUST_TEST_GROUP", "cli-nextest")
            .env("NATIVE_SHARD", share)
            .status()
            .unwrap();
        assert!(!status.success(), "{share}");
        assert!(!repo.join("ran").exists(), "{share}");
    }
}

/// The script and synthetic test programs of careerbrew-cli.
fn with_suites(repo: &Path, suites: &[(&str, &str)]) {
    executable(
        &repo.join("scripts/native-suites.sh"),
        &fs::read_to_string(root().join("scripts/native-suites.sh")).unwrap(),
    );
    fs::create_dir_all(repo.join("crates/cbcli/tests")).unwrap();
    for (name, body) in suites {
        write(&repo.join(format!("crates/cbcli/tests/{name}.rs")), body);
    }
}

#[test]
fn a_share_skips_exactly_the_suites_the_replay_job_runs() {
    let (_temp, repo) = check_repo();
    write(&repo.join("Cargo.toml"), "");
    executable(
        &repo.join("cargo"),
        "#!/bin/sh\ncase \"$1 $2\" in \"test \"*|\"nextest run\") echo \"$*\" >> ran ;; esac\n",
    );
    let share = |repo: &Path| {
        gate_command(repo)
            .env("PATH", format!("{}:/usr/bin:/bin", repo.display()))
            .env("CHECK_STEPS", "rust-test")
            .env("CHECK_EVALS", "0")
            .env("RUST_TEST_GROUP", "cli-nextest")
            .env("NATIVE_SHARD", "2/2")
            .status()
            .unwrap()
    };
    // No list: the share must not run as if every suite were covered elsewhere.
    with_suites(&repo, &[("plain", "mod common;\n")]);
    assert!(!share(&repo).success());
    assert!(!repo.join("ran").exists());
    with_suites(
        &repo,
        &[
            ("step_a", "mod oracle;\n"),
            ("step_b", "  mod oracle ;\n"),
            // A live comparison, also split over lines, keeps a suite in the shares.
            ("step_live", "mod oracle;\nif common::repo().join(\".venv/bin/python\").is_file() {}\n"),
            ("step_split", "mod oracle;\nif common::repo()\n    .join(\".venv/bin/python\")\n    .is_file() {}\n"),
        ],
    );
    assert!(share(&repo).success());
    assert_eq!(
        lines(&repo.join("ran")),
        ["nextest run -p careerbrew-cli --no-fail-fast --partition hash:2/2 -E not (binary(=step_a) | binary(=step_b)) and not (binary(=python_need) and test(=census_settings))"]
    );
    // The replay takes its list from the same place, and keeps no rule of its own.
    let replay = fs::read_to_string(root().join("scripts/step-oracle.sh")).unwrap();
    assert!(replay.contains("step_suites() {\n    scripts/native-suites.sh recorded \"$1\"\n}"));
    assert!(!replay.contains("mod[[:space:]]+oracle"));
}

const GUARD: &str = r#"join(".venv/bin/python").is_file()"#;

/// Code with a space only between two words, so a split chain reads as one line.
fn squeeze(code: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::new();
    for token in code.split_whitespace() {
        if out.ends_with(word) && token.starts_with(word) {
            out.push(' ');
        }
        out.push_str(token);
    }
    out
}

/// Whether squeezed code asks about a `.venv` path in another form than `GUARD`:
/// a probe on the path itself, or on a variable that holds it.
fn other_venv_probe(code: &str) -> bool {
    const PROBES: [&str; 5] = [
        ".exists()",
        ".try_exists()",
        ".is_file()",
        ".is_dir()",
        ".metadata()",
    ];
    let code = code.replace(GUARD, "");
    code.match_indices(".venv").any(|(at, _)| {
        let after = &code[at..];
        let after = after.find('"').map_or("", |end| &after[end + 1..]);
        if PROBES
            .iter()
            .any(|p| after.trim_start_matches(')').starts_with(p))
        {
            return true;
        }
        let start = code[..at].rfind([';', '{', '}']).map_or(0, |end| end + 1);
        let Some((name, _)) = code[start..at]
            .strip_prefix("let ")
            .and_then(|binding| binding.split_once('='))
        else {
            return false;
        };
        let name = name.strip_prefix("mut ").unwrap_or(name);
        PROBES.iter().any(|probe| {
            let call = format!("{name}{probe}");
            code.match_indices(&call).any(|(found, _)| {
                !code[..found].ends_with(|c: char| c.is_alphanumeric() || c == '_')
            })
        })
    })
}

#[test]
fn the_guard_rule_sees_the_other_forms_of_the_question() {
    for code in [
        r#"if repo().join(".venv/bin/python").exists() {}"#,
        r#"if Path::new(".venv").is_dir() {}"#,
        r#"let py = repo().join(".venv/bin/python");\n if py.is_file() {}"#,
        r#"let mut py = root.join(".venv/bin/python"); let z = 1; py.try_exists()"#,
    ] {
        assert!(other_venv_probe(&squeeze(code)), "{code}");
    }
    for code in [
        r#"if repo()\n .join(".venv/bin/python")\n .is_file() {}"#,
        r#"let done = Command::new(repo().join(".venv/bin/python")).output();"#,
        r#"let venv = repo.join(".venv/bin"); copyvenv.exists();"#,
    ] {
        assert!(!other_venv_probe(&squeeze(code)), "{code}");
    }
}

#[test]
fn a_recorded_suite_with_a_live_comparison_stays_in_the_shares() {
    let list = |mode: &str| {
        let done = Command::new("bash")
            .args(["scripts/native-suites.sh", mode])
            .current_dir(root())
            .output()
            .unwrap();
        assert!(done.status.success(), "{mode}");
        let names = String::from_utf8(done.stdout).unwrap();
        names.lines().map(str::to_owned).collect::<Vec<_>>()
    };
    let (recorded, skipped) = (list("recorded"), list("replay-only"));
    // The share rule and this test must look for the same words.
    let script = fs::read_to_string(root().join("scripts/native-suites.sh")).unwrap();
    assert!(
        script.contains(GUARD),
        "the guard text changed: update both rules"
    );
    assert!(!recorded.is_empty());
    for name in &recorded {
        let path = root().join(format!("crates/cbcli/tests/{name}.rs"));
        let code = squeeze(&fs::read_to_string(path).unwrap());
        // Any other question about `.venv` would skip in the replay with no word.
        assert!(
            !other_venv_probe(&code),
            "{name}: ask for Python only with `{GUARD}`, or teach both rules the new form"
        );
        let live = code.contains(GUARD);
        assert_eq!(skipped.contains(name), !live, "{name}");
    }
}

/// The self-tests of the oracle run inside every recorded suite, next to its cases. A process
/// variable that one of them sets can change what another case signs.
#[test]
fn no_oracle_self_test_changes_the_environment_of_the_suite() {
    let code = fs::read_to_string(root().join("crates/cbcli/tests/common/oracle.rs")).unwrap();
    let tests: Vec<_> = code.split("\n#[test]\n").skip(1).collect();
    assert!(tests.len() > 3);
    for test in tests {
        let body = test.split("\n}\n").next().unwrap();
        assert!(
            !body.contains("set_var") && !body.contains("prepare_setup("),
            "{body}"
        );
    }
}

fn install_replay(repo: &Path) {
    let pin = "config/step-oracle-pin.txt";
    write(
        &repo.join(pin),
        &fs::read_to_string(root().join(pin)).unwrap(),
    );
    for script in ["step-oracle.sh", "oracle-suite.sh"] {
        let body = fs::read_to_string(root().join("scripts").join(script)).unwrap();
        executable(&repo.join("scripts").join(script), &body);
    }
}

#[test]
fn replay_starts_selected_slow_suites_first_and_keeps_the_rest_in_order() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    let names = ["step_z", "step_week_view", "step_a", "cli_orders"];
    with_suites(repo, &names.map(|name| (name, "mod oracle;\n")));
    install_replay(repo);
    let mut cargo = String::from("#!/bin/sh\n");
    for name in names {
        write(
            &repo.join(format!("crates/cbcli/tests/common/oracle/{name}.json")),
            r#"{"cases":{"one":{}}}"#,
        );
        let binary = repo.join(name);
        executable(&binary, &format!("#!/bin/sh\necho {name} >> order\necho '\"one\"' > \"$CB_REPLAY_USED\"\necho 'test result: ok. 1 passed; 0 failed'\n"));
        let built = json!({"reason":"compiler-artifact","target":{"name":name},"profile":{"test":true},"executable":binary});
        cargo += &format!("echo '{built}'\n");
    }
    executable(&repo.join("cargo"), &cargo);
    let out = Command::new("bash")
        .args(["scripts/step-oracle.sh", "replay"])
        .args(names)
        .current_dir(repo)
        .env_remove("CI")
        .env("REPLAY_JOBS", "1")
        .env(
            "PATH",
            format!("{}:{}", repo.display(), env::var("PATH").unwrap()),
        )
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(repo.join("order")).unwrap(),
        "cli_orders\nstep_week_view\nstep_z\nstep_a\n"
    );
}

#[test]
fn the_replay_runs_suites_side_by_side() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    let names = ["step_first", "step_second"];
    with_suites(repo, &names.map(|name| (name, "mod oracle;\n")));
    install_replay(repo);
    fs::create_dir_all(repo.join("crates/cbcli/tests/common/oracle")).unwrap();
    let mut built = String::new();
    for (name, other) in [names, [names[1], names[0]]].map(|pair| (pair[0], pair[1])) {
        write(
            &repo.join(format!("crates/cbcli/tests/common/oracle/{name}.json")),
            "{\"cases\":{\"one\":{}}}\n",
        );
        // Each passes only while the other one also runs.
        let binary = repo.join(format!("run-{name}"));
        let marks = repo.display();
        executable(
            &binary,
            &format!(
                "#!/bin/sh\n: > '{marks}/{name}.up'\nn=0\nwhile [ ! -e '{marks}/{other}.up' ]; do\n  n=$((n+1)); [ $n -lt 100 ] || exit 1; /bin/sleep 0.1\ndone\necho '\"one\"' >> \"$CB_REPLAY_USED\"\necho 'test result: ok. 1 passed; 0 failed'\n"
            ),
        );
        built += &format!(
            "echo '{{\"reason\":\"compiler-artifact\",\"target\":{{\"name\":\"{name}\"}},\"profile\":{{\"test\":true}},\"executable\":\"{}\"}}'\n",
            binary.display()
        );
    }
    executable(&repo.join("cargo"), &format!("#!/bin/sh\n{built}"));
    let done = Command::new("bash")
        .args(["scripts/step-oracle.sh", "replay"])
        .current_dir(repo)
        .env_remove("CI")
        .env("REPLAY_JOBS", "2")
        .env(
            "PATH",
            format!("{}:{}", repo.display(), std::env::var("PATH").unwrap()),
        )
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{error}");
}

#[test]
fn a_failing_suite_beside_a_passing_one_fails_the_replay() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    let names = ["step_good", "step_bad"];
    with_suites(repo, &names.map(|name| (name, "mod oracle;\n")));
    install_replay(repo);
    fs::create_dir_all(repo.join("crates/cbcli/tests/common/oracle")).unwrap();
    let mut built = String::new();
    for (name, status) in names.into_iter().zip([0, 1]) {
        write(
            &repo.join(format!("crates/cbcli/tests/common/oracle/{name}.json")),
            "{\"cases\":{\"one\":{}}}\n",
        );
        let binary = repo.join(format!("run-{name}"));
        executable(
            &binary,
            &format!(
                "#!/bin/sh\necho '\"one\"' >> \"$CB_REPLAY_USED\"\necho 'test result: ok. 1 passed; 0 failed'\nexit {status}\n"
            ),
        );
        built += &format!(
            "echo '{{\"reason\":\"compiler-artifact\",\"target\":{{\"name\":\"{name}\"}},\"profile\":{{\"test\":true}},\"executable\":\"{}\"}}'\n",
            binary.display()
        );
    }
    executable(&repo.join("cargo"), &format!("#!/bin/sh\n{built}"));
    let replay = |jobs: &str, suites: &[&str]| {
        let done = Command::new("bash")
            .args(["scripts/step-oracle.sh", "replay"])
            .args(suites)
            .current_dir(repo)
            .env_remove("CI")
            .env("REPLAY_JOBS", jobs)
            .env(
                "PATH",
                format!("{}:{}", repo.display(), std::env::var("PATH").unwrap()),
            )
            .output()
            .unwrap();
        assert!(!done.status.success(), "{jobs} {suites:?}");
        String::from_utf8(done.stderr).unwrap()
    };
    let error = replay("2", &[]);
    assert!(error.contains("failed suites: step_bad\n"), "{error}");
    let error = replay("0", &[]);
    assert!(
        error.contains("REPLAY_JOBS must be a whole number of 1 or more"),
        "{error}"
    );
    let error = replay("2", &["step_good", "step_good"]);
    assert!(error.contains("Name each suite once"), "{error}");
}

#[test]
fn the_replay_stops_a_suite_at_its_time_limit() {
    let limits = ["timeout", "gtimeout"].iter().any(|tool| {
        Command::new(tool)
            .arg("--version")
            .output()
            .is_ok_and(|done| done.status.success())
    });
    if !limits {
        eprintln!("skipped: no timeout or gtimeout on this machine");
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    with_suites(repo, &[("step_hang", "mod oracle;\n")]);
    install_replay(repo);
    fs::create_dir_all(repo.join("crates/cbcli/tests/common/oracle")).unwrap();
    write(
        &repo.join("crates/cbcli/tests/common/oracle/step_hang.json"),
        "{}\n",
    );
    executable(&repo.join("hang"), "#!/bin/sh\nexec /bin/sleep 120\n");
    executable(
        &repo.join("cargo"),
        &format!(
            "#!/bin/sh\necho '{{\"reason\":\"compiler-artifact\",\"target\":{{\"name\":\"step_hang\"}},\"profile\":{{\"test\":true}},\"executable\":\"{}\"}}'\n",
            repo.join("hang").display()
        ),
    );
    let done = Command::new("bash")
        .args(["scripts/step-oracle.sh", "replay"])
        .current_dir(repo)
        .env_remove("CI")
        .env("REPLAY_SUITE_SECONDS", "2")
        .env(
            "PATH",
            format!("{}:{}", repo.display(), std::env::var("PATH").unwrap()),
        )
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&done.stdout);
    let error = String::from_utf8_lossy(&done.stderr);
    assert!(!done.status.success(), "{error}");
    assert!(
        said.contains("step_hang: stopped at the time limit of 2 s"),
        "{said}{error}"
    );
}

#[test]
fn a_gate_that_runs_a_cli_share_also_runs_the_replay_job() {
    let ci = workflow(CI);
    let job = &ci["jobs"]["linux-rust"];
    let selected = text(&job["with"]["selected"]);
    let matrix: Vec<Value> = list(&job["strategy"]["matrix"]["part"])
        .iter()
        .map(to_json)
        .collect();
    let named = |name: &str| matrix.iter().find(|p| p["name"] == name).unwrap();
    for inputs in [
        json!({}),
        json!({"part": "all"}),
        json!({"part": "native-cli", "suites": "all"}),
        json!({"part": "xtask"}),
    ] {
        let runs = |name: &str| {
            truthy(&expr(
                selected,
                &json!({"inputs": inputs, "matrix": {"part": named(name)}}),
            ))
        };
        for share in ["native-cli-1", "native-cli-2"] {
            assert_eq!(runs(share), runs("native-cli-replay"), "{inputs}");
        }
    }
    // The old select override pulled the census into a manual CLI run (#2940).
    let manual = |part: &Value| {
        truthy(&expr(
            selected,
            &json!({"inputs": {"part": "native-cli", "suites": "all"}, "matrix": {"part": part}}),
        ))
    };
    let census = named("native-cli-census");
    let mut old = census.clone();
    old["select"] = json!("native-cli");
    assert!(manual(&old));
    assert!(!manual(census));
    assert_eq!(named("native-cli-replay")["rust_group"], "cli-replay");
    assert_eq!(named("native-cli-census")["rust_group"], "cli-census");
}

#[test]
fn a_short_run_tests_only_the_named_programs() {
    let (_temp, repo) = check_repo();
    write(&repo.join("Cargo.toml"), "");
    fs::copy(
        root().join("scripts/native-suites.sh"),
        repo.join("scripts/native-suites.sh"),
    )
    .unwrap();
    fs::set_permissions(
        repo.join("scripts/native-suites.sh"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    fs::create_dir_all(repo.join("crates/cbcli/tests")).unwrap();
    for name in ["parity", "cli"] {
        write(&repo.join(format!("crates/cbcli/tests/{name}.rs")), "");
    }
    executable(
        &repo.join("cargo"),
        "#!/bin/sh\ncase \"$1 $2\" in \"test \"*|\"nextest run\") echo \"$*\" >> ran ;; esac\n",
    );
    for (named, passes) in [("parity cli", true), ("parity typo", false)] {
        let _ = fs::remove_file(repo.join("ran"));
        let status = gate_command(&repo)
            .env("PATH", format!("{}:/usr/bin:/bin", repo.display()))
            .env("CHECK_STEPS", "rust-test")
            .env("CHECK_EVALS", "0")
            .env("RUST_TEST_GROUP", "cli-nextest")
            .env("NATIVE_SUITES", named)
            // A real short run also has a share: it must still test every named suite.
            .env("NATIVE_SHARD", "1/2")
            .status()
            .unwrap();
        assert_eq!(status.success(), passes, "{named}");
        let expected: &[&str] = if passes {
            &["nextest run -p careerbrew-cli --no-fail-fast --test parity --test cli"]
        } else {
            &[]
        };
        assert_eq!(lines(&repo.join("ran")), expected, "{named}");
    }
}

#[test]
fn a_whole_run_keeps_every_part_and_the_required_name() {
    for (event, part) in [("workflow_dispatch", Some("all")), ("push", None)] {
        assert_eq!(run_of(event, None, part, None), whole_gate(), "{event}");
    }
}

#[test]
fn a_push_with_a_marker_skips_the_heavy_jobs_and_still_reports() {
    assert_eq!(
        run_of("push", None, None, Some("true")),
        (BTreeSet::new(), Some("local-gate".into()))
    );
    for (event, gated, result, passes) in [
        ("push", "true", "skipped", true),
        ("push", "true", "failure", false),
        ("push", "false", "skipped", false),
        ("push", "", "skipped", false),
        ("schedule", "true", "skipped", false),
    ] {
        let got = summary_passes(&[
            ("EVENT", event),
            ("GATED", gated),
            ("RESULT", result),
            ("RUST_RESULT", result),
        ]);
        assert_eq!(got, passes, "{event} {gated} {result}");
    }
}

#[test]
fn the_marker_lookup_runs_everything_when_it_cannot_be_sure() {
    let step = ci_step("marker", "Look up the marker of this tree");
    let script = text(&step["run"]);
    for (changed, reply, hit) in [
        ("src.txt", "pull", "true"),
        ("src.txt", "none", "false"),
        ("src.txt", "branch", "false"),
        ("src.txt", "longer-key", "false"),
        ("src.txt", "error", "false"),
        ("src.txt", "nonsense", "false"),
        ("Cargo.lock", "pull", "false"),
        ("crates/x/Cargo.lock", "pull", "false"),
        ("rust-toolchain.toml", "pull", "false"),
        ("web/package-lock.json", "pull", "false"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        git(dir, &["init", "-q"]);
        git(dir, &["commit", "--allow-empty", "-qm", "base"]);
        let before = git(dir, &["rev-parse", "HEAD"]);
        write(&dir.join(changed), "test data");
        git(dir, &["add", changed]);
        git(dir, &["commit", "-qm", "change"]);
        // The stub answers like the caches API and runs the step's own
        // `--jq` filter on that answer.
        let mut key = format!("gate-ok-{}", git(dir, &["rev-parse", "HEAD^{tree}"]));
        if reply == "longer-key" {
            key.push('0');
        }
        let branch = if reply == "branch" {
            "refs/heads/topic"
        } else {
            "refs/pull/7/merge"
        };
        let entries = if reply == "none" {
            json!([])
        } else {
            json!([{"key": key, "ref": branch}])
        };
        let answer = dir.join("answer.json");
        let body = if reply == "nonsense" {
            "nonsense".to_owned()
        } else {
            json!({"actions_caches": entries}).to_string()
        };
        write(&answer, &body);
        let stub = if reply == "error" {
            "#!/bin/sh\nexit 1\n".to_owned()
        } else {
            format!(
                "#!/bin/sh\n[ \"$3\" = --jq ] && exec jq -r \"$4\" \"{}\"\nexit 1\n",
                answer.display()
            )
        };
        executable(&dir.join("bin/gh"), &stub);
        let path = format!(
            "{}:{}",
            dir.join("bin").display(),
            env::var("PATH").unwrap()
        );
        let output = dir.join("output");
        // A push whose old tip is unknown (a rewritten branch) runs
        // everything too.
        let unknown = "0".repeat(40);
        for (base, expected) in [(before.as_str(), hit), (unknown.as_str(), "false")] {
            let _ = fs::remove_file(&output);
            let got = bash(
                script,
                dir,
                &[
                    ("PATH", path.as_str()),
                    ("BEFORE", base),
                    ("REPO", "example/repo"),
                    ("GITHUB_OUTPUT", output.to_str().unwrap()),
                ],
            );
            assert!(got.status.success(), "{changed} {reply}: {got:?}");
            assert_eq!(
                fs::read_to_string(&output).unwrap(),
                format!("hit={expected}\n"),
                "{changed} {reply}"
            );
        }
    }
}

#[test]
fn only_a_pull_request_that_ran_every_part_saves_the_marker() {
    let condition = ci_step("gate-linux", "Name the marker of the tested tree");
    for (event, rust, saves) in [
        ("pull_request", "success", true),
        ("pull_request", "skipped", false),
        ("push", "success", false),
    ] {
        let context = json!({
            "github": {"event_name": event},
            "needs": {"linux": {"result": "success"}, "linux-rust": {"result": rust}},
        });
        assert_eq!(truthy(&expr(text(&condition["if"]), &context)), saves);
    }
    assert_eq!(
        text(&ci_step("gate-linux", "Save the marker")["with"]["key"]),
        "${{ steps.tree.outputs.key }}"
    );
    assert_eq!(
        to_json(&workflow(CI)["jobs"]["marker"]["permissions"]),
        json!({"contents": "read", "actions": "read"})
    );
}

// ---------- CHECK_STEPS in a tiny repo with stub step scripts ----------

fn check_repo() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir_all(repo.join("scripts")).unwrap();
    fs::copy(
        root().join("scripts/check.sh"),
        repo.join("scripts/check.sh"),
    )
    .unwrap();
    executable(
        &repo.join("scripts/check-docs.sh"),
        "#!/usr/bin/env bash\necho docs >> ran\n",
    );
    executable(
        &repo.join("scripts/input-key.sh"),
        "#!/usr/bin/env bash\necho key\n",
    );
    git(&repo, &["init", "-q"]);
    (temp, repo)
}

/// The environment of this test run without what the outer gate or Cargo set.
fn gate_command(repo: &Path) -> Command {
    let mut command = Command::new("bash");
    command.arg("scripts/check.sh").current_dir(repo);
    for (name, _) in env::vars_os() {
        let name = name.to_string_lossy();
        if name.starts_with("GIT_") || name == "CHECK_EVALS" || name == "CARGO" {
            command.env_remove(name.as_ref());
        }
    }
    command
}

fn check(repo: &Path, steps: &str, path: &str) -> (Option<i32>, String, String) {
    let out = gate_command(repo)
        .env("CHECK_STEPS", steps)
        .env("NO_CACHE", "1")
        .env("CHECK_OFFLINE", "1")
        .env("PATH", path)
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn parallel_rust_parts_run_each_cargo_selection_once() {
    let gate = workflow("gate-part.yml");
    let install = named_step(
        &gate["jobs"]["part"],
        "name",
        "Install nextest (pinned release, checked SHA-256)",
    );
    for group in ["xtask-new-user", "new-user", "workspace-rest"] {
        assert!(text(&install["if"]).contains(&format!("inputs.rust_group == '{group}'")));
    }
    assert!(text(&install["env"]["ASSET"]).contains("universal-apple-darwin"));
    assert!(text(&install["run"]).contains("shasum -a 256 -c -"));
    for os in OSES {
        let (file, names) = part_jobs(os);
        let flow = workflow(file);
        let inputs = &flow["jobs"][*names.last().unwrap()]["with"];
        assert_eq!(
            text(&inputs["rust_group"]),
            if os == "linux" {
                "${{ matrix.part.rust_group }}"
            } else {
                "${{ matrix.part.rust_group || '' }}"
            }
        );
        let (_temp, repo) = check_repo();
        write(&repo.join("Cargo.toml"), "");
        with_suites(&repo, &[("step_a", "mod oracle;\n")]);
        executable(
            &repo.join("cargo"),
            "#!/bin/sh\ncase \"$1 $2\" in \"test \"*|\"nextest run\") echo \"$*\" >> ran ;; esac\n",
        );
        let rust: Vec<Yaml> = parts(os)
            .into_iter()
            .filter(|p| part_steps(p).contains(&"rust-test"))
            .collect();
        assert_eq!(rust.len(), if os == "linux" { 11 } else { 2 });
        for part in rust {
            let status = gate_command(&repo)
                .env("PATH", format!("{}:/usr/bin:/bin", repo.display()))
                .env("CHECK_STEPS", "rust-test")
                .env("CHECK_EVALS", "0")
                .env("RUST_TEST_GROUP", part["rust_group"].as_str().unwrap_or(""))
                .env("NATIVE_SHARD", part["shard"].as_str().unwrap_or(""))
                .status()
                .unwrap();
            assert!(status.success(), "{os} {}", part_name(&part));
        }
        let mut expected: Vec<&str> = if os == "linux" {
            vec![
                "nextest run -p careerbrew-xtask --no-fail-fast -E not ((binary(=browser_fixtures) and test(=server_is_ready_only_when_listening_even_if_web_build_is_missing)) or (binary(=browser_fixtures) and test(=occupied_port_never_announces_readiness)) or (binary(=gen_registry) and test(=the_policy_tables_keep_the_recorded_bytes)) or (binary(=repo_controls) and test(=feedback_destination_matches_the_live_package_and_author)) or (binary(=rust_layout) and test(=the_console_script_prints_its_checkout_from_another_directory)))",
                "test --doc -p careerbrew-xtask",
                "nextest run -p careerbrew-cli --no-fail-fast --partition hash:1/2 -E not (binary(=step_a)) and not (binary(=python_need) and test(=census_settings))",
                "nextest run -p careerbrew-cli --no-fail-fast --partition hash:2/2 -E not (binary(=step_a)) and not (binary(=python_need) and test(=census_settings))",
                "nextest run -p careerbrew-cli --test python_need --no-tests=fail --success-output immediate -E test(=census_settings)",
                "test --doc -p careerbrew-cli",
                "test --workspace --exclude careerbrew-xtask --exclude careerbrew-cli --no-fail-fast",
                "nextest run -p careerbrew-cli --no-fail-fast --test broken_inputs --run-ignored all",
                "nextest run -p careerbrew-cli --no-fail-fast --test broken_inputs --run-ignored all",
                "nextest run -p careerbrew-cli --no-fail-fast --test broken_inputs --run-ignored all",
                "nextest run -p careerbrew-cli --no-fail-fast --test broken_inputs --run-ignored all",
                "nextest run -p careerbrew-cli --no-fail-fast --test broken_inputs --run-ignored all",
                "nextest run -p careerbrew-cli --no-fail-fast --test broken_inputs --run-ignored all",
            ]
        } else {
            vec![
                "test -p careerbrew-xtask --no-fail-fast -- --exact --skip server_is_ready_only_when_listening_even_if_web_build_is_missing --skip occupied_port_never_announces_readiness --skip the_policy_tables_keep_the_recorded_bytes --skip feedback_destination_matches_the_live_package_and_author --skip the_console_script_prints_its_checkout_from_another_directory",
                "test --workspace --exclude careerbrew-xtask --exclude careerbrew-cli --no-fail-fast -- --skip new_user",
                "test --workspace --exclude careerbrew-xtask --exclude careerbrew-cli --no-fail-fast -- new_user",
                "nextest run -p careerbrew-cli --no-fail-fast -E test(~new_user)",
                "nextest run -p careerbrew-cli --no-fail-fast -E not test(~new_user)",
                "test --doc -p careerbrew-cli -- new_user",
                "test --doc -p careerbrew-cli -- --skip new_user",
            ]
        };
        expected.sort_unstable();
        let mut ran = lines(&repo.join("ran"));
        ran.sort();
        assert_eq!(ran, expected, "{os}");
    }
}

/// One Mac night lists every failure of the `native` part (#2004).
#[test]
fn a_failed_xtask_group_does_not_hide_the_new_user_tests() {
    for broken in [
        "test -p careerbrew-xtask ",
        "nextest run -p careerbrew-cli ",
    ] {
        let (_temp, repo) = check_repo();
        write(&repo.join("Cargo.toml"), "");
        with_suites(&repo, &[("step_a", "mod oracle;\n")]);
        executable(
            &repo.join("cargo"),
            &format!(
                "#!/bin/sh\necho \"$*\" >> ran\ncase \"$*\" in \"{broken}\"*) exit 1 ;; esac\n"
            ),
        );
        let status = gate_command(&repo)
            .env("PATH", format!("{}:/usr/bin:/bin", repo.display()))
            .env("CHECK_STEPS", "rust-test")
            .env("CHECK_EVALS", "0")
            .env("RUST_TEST_GROUP", "xtask-new-user")
            .status()
            .unwrap();
        assert!(!status.success(), "{broken}");
        let ran = lines(&repo.join("ran")).join("\n");
        for command in [
            "test -p careerbrew-xtask ",
            "nextest run -p careerbrew-cli ",
        ] {
            assert!(ran.contains(command), "{broken}: {ran}");
        }
    }
}

/// The Mac night says why it failed: a part, or no free Mac (#2191).
#[test]
fn the_nightly_verdict_names_each_outcome() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    executable(
        &dir.join("gh"),
        "#!/bin/sh\necho \"$*\" >> asked\ncat jobs.json\n",
    );
    let job = |name: &str, conclusion: &str, runner: u64| serde_json::json!({"name": name, "conclusion": conclusion, "runner_id": runner});
    let verdict = |full: &str, repeats: &str, jobs: &str| {
        write(&dir.join("jobs.json"), jobs);
        let out = Command::new(root().join("scripts/nightly-verdict.sh"))
            .current_dir(dir)
            .env(
                "PATH",
                format!("{}:{}", dir.display(), env::var("PATH").unwrap()),
            )
            .env("FULL", full)
            .env("REPEATS", repeats)
            .env("GITHUB_REPOSITORY", "example/repo")
            .env("GITHUB_RUN_ID", "7")
            .env("GITHUB_RUN_ATTEMPT", "2")
            .output()
            .unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap())
    };
    let night = |jobs: &[Value]| serde_json::json!({ "jobs": jobs }).to_string();
    // The verdict job itself is still running and is not a part.
    let own = serde_json::json!({"name": "nightly (macos-15)", "conclusion": null, "runner_id": 9});

    assert_eq!(
        verdict("success", "success", "not read"),
        (Some(0), "Every part passed.\n".into())
    );
    assert!(!dir.join("asked").exists());

    let failed = night(&[
        job("native (macos-15) / part", "failure", 1),
        job("e2e-1 (macos-15) / part", "cancelled", 2),
        job("checks (macos-15) / part", "success", 3),
        own.clone(),
    ]);
    assert_eq!(
        verdict("failure", "success", &failed),
        (Some(1), "A part failed: native, e2e-1.\n".into())
    );
    assert_eq!(
        lines(&dir.join("asked")),
        ["api repos/example/repo/actions/runs/7/attempts/2/jobs?per_page=100"]
    );

    // As run 51802410598: the cancelled parts never got a runner.
    let abandoned = night(&[
        job("native (macos-15) / part", "success", 1),
        job("checks (macos-15) / part", "cancelled", 0),
        job("e2e-2 (macos-15) / part", "cancelled", 0),
        own,
    ]);
    assert_eq!(
        verdict("cancelled", "success", &abandoned),
        (
            Some(1),
            "No free Mac: checks, e2e-2 never started.\n".into()
        )
    );

    // The parts passed and only the repeats failed.
    let repeated = night(&[
        job("native (macos-15) / part", "success", 1),
        job("transport repeat (macos-15)", "failure", 2),
    ]);
    assert_eq!(
        verdict("success", "failure", &repeated),
        (Some(1), "A part failed: transport repeat.\n".into())
    );

    let (code, out) = verdict("failure", "success", "");
    assert_eq!(code, Some(1));
    assert!(out.contains("the job list does not say which"), "{out}");
}

#[test]
fn check_steps_runs_only_the_named_steps() {
    let (_temp, repo) = check_repo();
    let (code, out, err) = check(&repo, "docs", "/usr/bin:/bin");
    assert_eq!(code, Some(0), "{out}{err}");
    assert_eq!(lines(&repo.join("ran")), ["docs"]);
    assert!(out.contains("check.sh: steps docs passed"), "{out}");
    // The other steps would run cargo or scripts the stub repo does not have.
    assert!(!format!("{out}{err}").contains("learnings"));
}

#[test]
fn check_steps_refuses_a_name_that_is_not_a_step() {
    let (_temp, repo) = check_repo();
    let (code, _, err) = check(&repo, "docs unti", "/usr/bin:/bin");
    assert_eq!(code, Some(1));
    assert!(err.contains("unti") && err.contains("did not run"), "{err}");
}

#[test]
fn a_step_does_not_pass_the_filter_on_to_its_children() {
    // The hosted checks part ran tests that run check.sh in a scratch repo;
    // they saw the part's filter and failed.
    let (_temp, repo) = check_repo();
    executable(
        &repo.join("scripts/check-docs.sh"),
        "#!/usr/bin/env bash\necho \"${CHECK_STEPS-unset}\" >> ran\n",
    );
    let (code, out, err) = check(&repo, "docs", "/usr/bin:/bin");
    assert_eq!(code, Some(0), "{out}{err}");
    assert_eq!(lines(&repo.join("ran")), ["unset"]);
}

// ---------- web-unit retries a vitest worker RPC timeout once (#794) ----------

const RPC_TIMEOUT: &str = r#"[vitest-worker]: Timeout calling "fetch" with "test-setup.ts""#;

/// Runs `web-unit` in a repo whose stub `npm` answers each call with the next
/// (exit code, output) pair. Returns the run and the number of calls.
fn web_unit(outcomes: [(u8, &str); 2]) -> (Option<i32>, String, String, usize) {
    let (_temp, repo) = check_repo();
    fs::create_dir_all(repo.join("web/node_modules")).unwrap();
    write(&repo.join("web/package.json"), "{}\n");
    for (number, (code, output)) in outcomes.iter().enumerate() {
        write(
            &repo.join(format!("npm-{}", number + 1)),
            &format!("{output}\n{code}\n"),
        );
    }
    let at = repo.display();
    executable(
        &repo.join("bin/npm"),
        &format!("#!/bin/sh\necho run >> \"{at}/npm-calls\"\nn=$(wc -l < \"{at}/npm-calls\" | tr -d \" \")\nout=$(head -n 1 \"{at}/npm-$n\"); code=$(tail -n 1 \"{at}/npm-$n\")\necho \"$out\"\nexit \"$code\"\n"),
    );
    let path = format!("{at}/bin:/usr/bin:/bin");
    let (code, out, err) = check(&repo, "web-unit", &path);
    let calls = lines(&repo.join("npm-calls")).len();
    (code, out, err, calls)
}

#[test]
fn web_unit_runs_once_more_after_a_vitest_worker_rpc_timeout() {
    let (code, out, err, calls) = web_unit([(1, RPC_TIMEOUT), (0, "all tests passed")]);
    assert_eq!(code, Some(0), "{out}{err}");
    assert_eq!(calls, 2);
    assert!(err.contains("running web-unit once more"), "{err}");
    assert!(out.contains("check.sh: steps web-unit passed"), "{out}");
}

#[test]
fn web_unit_never_retries_a_failure_that_is_not_an_rpc_timeout() {
    let (code, _, err, calls) = web_unit([(1, "FAIL src/live.test.tsx"), (0, "unused")]);
    assert_eq!(code, Some(1));
    assert_eq!(calls, 1);
    assert!(!err.contains("once more"), "{err}");
}

#[test]
fn web_unit_fails_when_the_second_run_fails_too() {
    let (code, _, err, calls) = web_unit([(1, RPC_TIMEOUT), (1, "FAIL src/live.test.tsx")]);
    assert_eq!(code, Some(1));
    assert_eq!(calls, 2);
    assert!(err.contains("step 'web-unit' failed"), "{err}");
}

// ---------- E2E_SHARD in a tiny repo with stub stories ----------

const STORIES: [(&str, &str); 5] = [
    ("us-01-heavy.sh", "# e2e: weight: 600"),
    ("us-02-a.sh", ""),
    ("us-03-b.sh", "# e2e: weight: 40"),
    ("us-04-c.sh", ""),
    ("us-05-d.sh", "# e2e: weight: 90"),
];

fn e2e_repo(stories: &[(&str, &str)]) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    fs::create_dir_all(repo.join("scripts")).unwrap();
    fs::copy(root().join("scripts/e2e.sh"), repo.join("scripts/e2e.sh")).unwrap();
    for (name, head) in stories {
        write(
            &repo.join("tests/e2e").join(name),
            &format!("#!/usr/bin/env bash\n{head}\necho {name} >> \"$RAN\"\n"),
        );
    }
    temp
}

fn ran_file(repo: &Path, shard: &str) -> PathBuf {
    repo.join(format!("ran-{}", shard.replace('/', "-")))
}

fn e2e(repo: &Path, shard: &str) -> Output {
    Command::new("bash")
        .arg("scripts/e2e.sh")
        .current_dir(repo)
        .env("E2E_JOBS", "2")
        .env("E2E_SHARD", shard)
        .env("RAN", ran_file(repo, shard))
        .output()
        .unwrap()
}

/// The stories one passing shard ran, sorted.
fn shard_ran(repo: &Path, shard: &str) -> Vec<String> {
    let out = e2e(repo, shard);
    assert!(out.status.success(), "{shard}: {out:?}");
    let mut ran = lines(&ran_file(repo, shard));
    ran.sort();
    ran
}

#[test]
fn the_shards_run_every_story_exactly_once() {
    for n in 1..=3 {
        let repo = e2e_repo(&STORIES);
        let mut ran: Vec<String> = (1..=n)
            .flat_map(|i| shard_ran(repo.path(), &format!("{i}/{n}")))
            .collect();
        ran.sort();
        let wanted: Vec<&str> = STORIES.iter().map(|(name, _)| *name).collect();
        assert_eq!(ran, wanted, "{n} shards");
    }
}

#[test]
fn the_heaviest_story_gets_a_shard_of_its_own_weight() {
    let repo = e2e_repo(&STORIES);
    // 600 is more than all the others together, so shard 1 holds it alone.
    assert_eq!(shard_ran(repo.path(), "1/2"), ["us-01-heavy.sh"]);
    assert_eq!(
        shard_ran(repo.path(), "2/2"),
        ["us-02-a.sh", "us-03-b.sh", "us-04-c.sh", "us-05-d.sh"]
    );
}

#[test]
fn the_real_weight_lines_are_read() {
    // The stories carry a note after the number; a weight that does not parse
    // falls back to 10 and unbalances the shards.
    let mut found = Vec::new();
    for entry in fs::read_dir(root().join("tests/e2e")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        if name.starts_with("us-") && name.ends_with(".sh") {
            let body = fs::read_to_string(&path).unwrap();
            if body.contains("# e2e: weight:") {
                found.push(body.lines().nth(1).unwrap().to_owned());
            }
        }
    }
    let number = Regex::new(r"\d+").unwrap();
    let shapes: BTreeSet<String> = found
        .iter()
        .map(|line| number.replace_all(line, "N").into_owned())
        .collect();
    assert!(
        found.len() >= 10 && shapes.len() == 1,
        "every weight line has one shape: {shapes:?}"
    );
    let heavy = fs::read_to_string(root().join("tests/e2e/us-72-every-control.sh")).unwrap();
    let heavy = heavy.lines().nth(1).unwrap();
    // Named to sort first: read as 10, round-robin would put us-01-a beside
    // the heavy story.
    let repo = e2e_repo(&[
        ("us-01-a.sh", ""),
        ("us-02-b.sh", ""),
        ("us-72-heavy.sh", heavy),
    ]);
    assert_eq!(shard_ran(repo.path(), "1/2"), ["us-72-heavy.sh"]);
}

#[test]
fn a_wrong_shard_fails_with_the_format() {
    let repo = e2e_repo(&STORIES);
    for bad in ["0/2", "3/2", "2", "a/b", "1/0"] {
        let out = e2e(repo.path(), bad);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{bad}: {err}");
        assert!(err.contains("E2E_SHARD") && err.contains("i/n"), "{err}");
    }
}

#[test]
fn a_story_does_not_inherit_the_shard() {
    let repo = e2e_repo(&[("us-01-a.sh", "echo \"${E2E_SHARD-unset}\" >> \"$RAN.env\"")]);
    assert!(e2e(repo.path(), "1/1").status.success());
    assert_eq!(lines(&repo.path().join("ran-1-1.env")), ["unset"]);
}

#[test]
fn a_shard_run_does_not_write_the_whole_suite_results() {
    let repo = e2e_repo(&STORIES);
    assert!(e2e(repo.path(), "1/2").status.success());
    assert!(!repo.path().join(".metrics/e2e-results.json").exists());
}

fn e2e_named(repo: &Path, names: &str) -> Output {
    Command::new("bash")
        .arg("scripts/e2e.sh")
        .current_dir(repo)
        .env("E2E_JOBS", "2")
        .env("E2E_SHARD", "1/2")
        .env("E2E_STORIES", names)
        .env("RAN", repo.join("ran-named"))
        .output()
        .unwrap()
}

#[test]
fn named_stories_are_the_only_ones_that_run() {
    let repo = e2e_repo(&STORIES);
    // A share is ignored, a repeated name runs once, a new line splits names.
    let out = e2e_named(repo.path(), "us-04-c\nus-02-a us-04-c");
    assert!(out.status.success(), "{out:?}");
    let mut ran = lines(&repo.path().join("ran-named"));
    ran.sort();
    assert_eq!(ran, ["us-02-a.sh", "us-04-c.sh"]);
    assert!(!repo.path().join(".metrics/e2e-results.json").exists());
}

#[test]
fn a_wrong_story_name_stops_before_any_story() {
    let repo = e2e_repo(&STORIES);
    for bad in [
        "us-99-none",
        "us-02-a us-99-none",
        "us-02-a.sh",
        "../e2e/us-02-a",
        "us-*",
        "$(touch owned)",
        "   ",
    ] {
        let checked = Command::new("bash")
            .args(["scripts/e2e.sh", "check", bad])
            .current_dir(repo.path())
            .output()
            .unwrap();
        for out in [e2e_named(repo.path(), bad), checked] {
            let err = String::from_utf8_lossy(&out.stderr);
            assert_eq!(out.status.code(), Some(2), "{bad}: {err}");
            assert!(
                err.contains("unknown story") || err.contains("no story name"),
                "{err}"
            );
        }
        assert!(!repo.path().join("ran-named").exists(), "{bad}");
        assert!(!repo.path().join("owned").exists(), "{bad}");
    }
}

#[test]
fn nextest_starts_the_work_lane_drill_and_walks_first() {
    let text = fs::read_to_string(root().join(".config/nextest.toml")).unwrap();
    let config: toml::Value = toml::from_str(&text).unwrap();
    let overrides = config["profile"]["default"]["overrides"]
        .as_array()
        .unwrap();
    for filter in [
        "package(careerbrew-cli) & test(=after_the_ai_exercises_every_drill_follows_and_no_other_subject)",
        "binary_id(careerbrew-cli::rows_2088_work_lanes)",
    ] {
        let rule = overrides.iter().find(|r| r["filter"].as_str() == Some(filter)).unwrap();
        assert_eq!(rule.get("priority").and_then(toml::Value::as_integer), Some(100), "{filter}");
    }
}

#[test]
fn every_native_test_has_a_time_limit() {
    // Issue #2022: one hanging test held a hosted slot until the job limit.
    let text = fs::read_to_string(root().join(".config/nextest.toml")).unwrap();
    let config: toml::Value = toml::from_str(&text).unwrap();
    let profile = &config["profile"]["default"];
    let minutes = |node: &toml::Value| {
        let limit = &node["slow-timeout"];
        assert_eq!(limit["period"].as_str(), Some("60s"));
        limit["terminate-after"].as_integer().unwrap()
    };
    let default = minutes(profile);
    assert!((1..=10).contains(&default), "default is {default} minutes");
    for entry in profile["overrides"].as_array().unwrap() {
        let longer = minutes(entry);
        // A limit of 60 minutes or more is not a limit inside a 90-minute job.
        assert!((default + 1..60).contains(&longer), "{longer} minutes");
    }
}

/// Old: an empty `suites` input of part=native-cli meant every suite. Now it means `quick`.
#[test]
fn a_pull_request_a_push_the_nightly_run_and_part_all_are_never_quick() {
    let ci = workflow(CI);
    let job = &ci["jobs"]["linux-rust"];
    // `pull_request`, `push` and `schedule` carry no inputs.
    for inputs in [
        json!({}),
        json!({"part": "all", "suites": ""}),
        json!({"part": "all", "suites": "quick"}),
    ] {
        let suites = expr(text(&job["with"]["suites"]), &json!({"inputs": inputs}));
        assert_eq!(suites.as_str(), Some(""), "{inputs}");
    }
    // The batch job is manual only. No other job can request short suites.
    for (name, other) in ci["jobs"].as_hash().unwrap() {
        if text(name) == "batch" {
            assert_eq!(
                text(&other["if"]),
                "github.event_name == 'workflow_dispatch' && inputs.part == 'batch'"
            );
        } else if text(name) != "linux-rust" {
            assert!(other["with"]["suites"].is_badvalue(), "{name:?}");
        }
    }
    let part = workflow("gate-part.yml");
    let gate = named_step(
        &part["jobs"]["part"],
        "name",
        "Gate part (scripts/check.sh)",
    );
    assert_eq!(
        text(&gate["env"]["NATIVE_QUICK"]),
        "${{ inputs.suites == 'quick' && '1' || '' }}"
    );
}

#[test]
fn a_quick_run_names_the_suites_it_skips_in_the_job_summary() {
    let part = workflow("gate-part.yml");
    let step = named_step(&part["jobs"]["part"], "name", "Suites of a quick run");
    assert_eq!(text(&step["if"]), "inputs.suites == 'quick'");
    assert_eq!(text(&step["id"]), "quick");
    let (_temp, repo) = check_repo();
    with_suites(&repo, &[("plain", ""), ("teach_flow", "")]);
    write(
        &repo.join("config/slow-suites.tsv"),
        "teach_flow\t130\tcrates/teacher/*\n",
    );
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@localhost",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-qm",
            "base",
        ],
    );
    git(&repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let done = Command::new("bash")
        .args(["-e", "-c", text(&step["run"])])
        .current_dir(&repo)
        .env("RUNNER_TEMP", &repo)
        .env("GITHUB_STEP_SUMMARY", repo.join("summary"))
        .env("GITHUB_OUTPUT", repo.join("output"))
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    assert_eq!(
        lines(&repo.join("summary")),
        ["Skipped slow suites: teach_flow"]
    );
    assert_eq!(lines(&repo.join("output")), ["suites=plain"]);
}

#[test]
fn a_quick_run_also_tests_the_library_and_the_programs() {
    let (_temp, repo) = check_repo();
    write(&repo.join("Cargo.toml"), "");
    with_suites(&repo, &[("parity", ""), ("cli", "")]);
    executable(
        &repo.join("cargo"),
        "#!/bin/sh\ncase \"$1 $2\" in \"test \"*|\"nextest run\") echo \"$*\" >> ran ;; esac\n",
    );
    let status = gate_command(&repo)
        .env("PATH", format!("{}:/usr/bin:/bin", repo.display()))
        .env("CHECK_STEPS", "rust-test")
        .env("CHECK_EVALS", "0")
        .env("RUST_TEST_GROUP", "cli-nextest")
        .env("NATIVE_SUITES", "parity cli")
        .env("NATIVE_QUICK", "1")
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(
        lines(&repo.join("ran")),
        [
            "nextest run -p careerbrew-cli --no-fail-fast --test parity --test cli --lib --bins \
             -E (binary(=parity) | binary(=cli) | kind(lib) | kind(bin)) \
             and not (binary(=python_need) and test(=census_settings))"
        ]
    );
}

#[test]
fn browser_shares_use_one_machine() {
    let flow = workflow(CI);
    let job = &flow["jobs"]["linux"];
    let machines: Vec<_> = list(&job["strategy"]["matrix"]["part"])
        .iter()
        .filter(|row| {
            let context =
                json!({"inputs":{"part":"e2e","suites":"all"}, "matrix":{"part":to_json(row)}});
            truthy(&expr(text(&job["with"]["selected"]), &context))
        })
        .map(part_name)
        .collect();
    assert_eq!(machines, ["e2e-1"]);
    let called = workflow("gate-part.yml");
    let partner = named_step(&called["jobs"]["part"], "id", "partner");
    let ctx = json!({"inputs":{"partner":"e2e-2"}});
    assert_eq!(expr(text(&partner["env"]["E2E_SHARD"]), &ctx), "2/2");
    assert_eq!(text(&job["with"]["partner_steps"]), "e2e");
}

#[test]
fn paired_steps_keep_both_exit_statuses() {
    let flow = workflow("gate-part.yml");
    let job = &flow["jobs"]["part"];
    for id in ["gate", "partner"] {
        let step = named_step(job, "id", id);
        assert!(step["continue-on-error"].is_badvalue());
        assert!(text(&step["run"]).ends_with("scripts/check.sh"));
    }
}

#[test]
fn a_failed_first_part_still_runs_the_second() {
    let flow = workflow("gate-part.yml");
    let step = named_step(&flow["jobs"]["part"], "id", "partner");
    let context = json!({"inputs":{"partner":"e2e-2"}, "steps":{"gate":{"outcome":"failure"}}});
    assert!(text(&step["if"]).contains("!cancelled()"));
    assert!(truthy(&expr(text(&step["if"]), &context)));
}

#[test]
fn a_missing_part_fails_the_pair() {
    let flow = workflow("gate-part.yml");
    let step = named_step(&flow["jobs"]["part"], "name", "Require both parts");
    assert_eq!(text(&step["run"]), "exit 1");
    for (first, second, fails) in [
        ("success", "success", false),
        ("success", "skipped", true),
        ("", "success", true),
        ("failure", "success", true),
        ("success", "failure", true),
        ("success", "", true),
    ] {
        let context = json!({"inputs":{"partner":"e2e-2"}, "steps":{"gate":{"outcome":first},"partner":{"outcome":second}}});
        assert_eq!(truthy(&expr(text(&step["if"]), &context)), fails);
    }
}

#[test]
fn full_gate_pairs_reuse_the_standalone_steps_and_groups() {
    let flow = workflow(CI);
    let job = &flow["jobs"]["linux-rust"];
    let all = parts("linux");
    let named = |name: &str| all.iter().find(|row| part_name(row) == name).unwrap();
    let mut machines = BTreeSet::new();
    for row in list(&job["strategy"]["matrix"]["part"]) {
        let context = json!({"matrix":{"part":to_json(row)}, "inputs":{"part":"all"}});
        if truthy(&expr(text(&job["with"]["selected"]), &context)) {
            machines.insert(part_name(row));
        }
    }
    assert_eq!(
        machines,
        set(&["xtask", "native-cli-1", "native-cli-2", "native-cli-replay"])
    );
    for (first, second) in [
        ("xtask", "native"),
        ("native-cli-1", "native-cli-census"),
        ("native-cli-2", "checks"),
    ] {
        let row = named(first);
        let context = json!({"matrix":{"part":to_json(row)}, "inputs":{"part":"all"}});
        for (input, field) in [
            ("partner", "name"),
            ("partner_steps", "steps"),
            ("partner_group", "rust_group"),
        ] {
            let actual = expr(text(&job["with"][input]), &context);
            assert_eq!(
                actual,
                named(second)[field].as_str().unwrap_or(""),
                "{first} {input}"
            );
        }
        let standalone = json!({"matrix":{"part":to_json(row)}, "inputs":{"part":first}});
        assert_eq!(expr(text(&job["with"]["partner"]), &standalone), "");
    }
    let checks = text(&flow["jobs"]["linux"]["with"]["selected"]);
    for web in ["true", "false"] {
        let context = json!({"matrix":{"part":to_json(named("checks"))},"inputs":{}, "needs":{"classify":{"outputs":{"web_only":web}}}});
        assert_eq!(truthy(&expr(checks, &context)), web == "true");
    }
    let called = workflow("gate-part.yml");
    let partner = named_step(&called["jobs"]["part"], "id", "partner");
    assert_eq!(
        text(&partner["env"]["RUST_TEST_GROUP"]),
        "${{ inputs.partner_group }}"
    );
    assert_eq!(
        text(&partner["env"]["CHECK_STEPS"]),
        "${{ inputs.partner_steps }}"
    );
    for second in ["native", "native-cli-census", "checks", "e2e-2"] {
        let ctx = json!({"inputs":{"partner":second, "rehearse":true}});
        assert_eq!(
            truthy(&expr(text(&partner["env"]["REHEARSE"]), &ctx)),
            second != "checks"
        );
    }
}

#[test]
fn dispatch_replaces_only_older_runs_of_other_commits_for_the_same_selection() {
    let step = ci_step("dispatch", "Replace obsolete dispatches");
    let dir = tempfile::tempdir().unwrap();
    executable(
        &dir.path().join("gh"),
        r#"#!/bin/bash
if [[ $2 == *runs ]]; then
    cat runs
elif [[ $2 == */8/cancel ]]; then
    exit 1
elif [[ $2 == */8 ]]; then
    echo completed
else
    echo "$*" >> cancelled
fi
"#,
    );
    let row = |id, branch, sha, title, status| json!({"id":id,"head_branch":branch,"head_sha":sha,"display_title":title,"status":status,"actor":{"login":"starter"}});
    let mut other = row(9, "topic", "old", "CI checks", "in_progress");
    other["actor"]["login"] = json!("another-starter");
    let runs = json!({"workflow_runs":[
        row(1,"topic","old","CI checks","in_progress"),
        row(2,"topic","new","CI checks","queued"),
        row(3,"topic","old","CI native","queued"),
        row(4,"other","old","CI checks","queued"),
        row(5,"topic","old","CI checks","completed"),
        row(6,"topic","old","CI checks","waiting"),
        row(7,"topic","old","CI checks suites=B","in_progress"),
        row(8,"topic","old","CI checks","in_progress"),
        other,
        row(10,"topic","new","CI checks","in_progress"),
        row(11,"topic","later","CI checks","in_progress")
    ]});
    write(&dir.path().join("runs"), &runs.to_string());
    let path = format!("{}:{}", dir.path().display(), env::var("PATH").unwrap());
    let out = bash(
        text(&step["run"]),
        dir.path(),
        &[
            ("PATH", &path),
            ("GITHUB_REPOSITORY", "example/repo"),
            ("RUN_TITLE", "CI checks"),
            ("GITHUB_ACTOR", "starter"),
            ("GITHUB_RUN_ID", "10"),
            ("GITHUB_REF_NAME", "topic"),
            ("GITHUB_SHA", "new"),
        ],
    );
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        lines(&dir.path().join("cancelled")),
        [
            "api repos/example/repo/actions/runs/1/cancel --method POST",
            "api repos/example/repo/actions/runs/6/cancel --method POST"
        ]
    );
}

#[test]
fn batches_validate_every_name_before_starting_one_test_job() {
    let ci = workflow(CI);
    let job = &ci["jobs"]["batch"];
    assert_eq!(text(&job["needs"]), "dispatch");
    assert_eq!(text(&job["uses"]), "./.github/workflows/gate-part.yml");
    assert!(job["strategy"].is_badvalue());
    let step = ci_step("dispatch", "Validate batch");
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("selection");
    let run = |parts, suites| {
        write(&output, "");
        bash(
            text(&step["run"]),
            dir.path(),
            &[
                ("PARTS", parts),
                ("SUITES", suites),
                ("GITHUB_OUTPUT", output.to_str().unwrap()),
            ],
        )
    };
    for invalid in [
        "",
        "native",
        "native native",
        "native-cli checks unknown",
        "all checks",
        "native\nchecks",
        "native checks;",
    ] {
        assert!(!run(invalid, "").status.success(), "{invalid}");
        assert!(lines(&output).is_empty());
    }
    assert!(!run("native checks", "step_a").status.success());
    assert!(!run("native-cli checks", "all").status.success());
    for (parts, suites, expected) in [
        (
            "native checks native-cli",
            "step_a step_b",
            "native=true\nchecks=true\ncli=true",
        ),
        (
            "checks native-cli",
            "",
            "native=false\nchecks=true\ncli=true",
        ),
        (
            "native native-cli",
            "quick",
            "native=true\nchecks=false\ncli=true",
        ),
        ("checks native", "", "native=true\nchecks=true\ncli=false"),
    ] {
        let out = run(parts, suites);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(lines(&output).join("\n"), expected);
    }
    let flow = workflow("gate-part.yml");
    let cli = named_step(&flow["jobs"]["part"], "id", "batch-cli");
    assert!(text(&cli["if"]).contains("!cancelled()"));
    assert_eq!(text(&cli["env"]["RUST_TEST_GROUP"]), "cli-nextest");
    assert!(cli["continue-on-error"].is_badvalue());
}

#[test]
fn the_default_branch_never_replaces_manual_runs() {
    let step = ci_step("dispatch", "Replace obsolete dispatches");
    for (kind, name, replace) in [
        ("branch", "main", false),
        ("tag", "topic", false),
        ("branch", "topic", true),
    ] {
        let ctx = json!({"github":{"ref_type":kind,"ref_name":name,"event":{"repository":{"default_branch":"main"}}}});
        assert_eq!(truthy(&expr(text(&step["if"]), &ctx)), replace);
    }
}

#[test]
fn manual_runs_distinguish_suites_and_every_option() {
    let ci = workflow(CI);
    let title = text(&ci["run-name"]);
    assert_eq!(
        text(&ci_step("dispatch", "Replace obsolete dispatches")["env"]["RUN_TITLE"]),
        title
    );
    for input in keys(&ci["on"]["workflow_dispatch"]["inputs"]) {
        assert!(
            title.contains(&format!("toJSON(inputs.{input})")),
            "{input}"
        );
    }
    assert!(text(&ci["concurrency"]["group"])
        .ends_with("github.event.pull_request.number || github.run_id }}"));
}

#[test]
fn every_part_has_its_own_timeout_and_room_for_setup() {
    let flow = workflow("gate-part.yml");
    let job = &flow["jobs"]["part"];
    for id in ["gate", "partner", "batch-cli"] {
        assert_eq!(
            named_step(job, "id", id)["timeout-minutes"].as_i64(),
            Some(90)
        );
    }
    assert_eq!(text(&job["timeout-minutes"]), "${{ inputs.batch_cli && inputs.partner != '' && !inputs.skip_native && 300 || (inputs.partner != '' || inputs.batch_cli) && 210 || 120 }}");
}

#[test]
fn cancelled_parts_fail_the_gate_and_leave_time_for_the_partner() {
    let flow = workflow("gate-part.yml");
    let job = &flow["jobs"]["part"];
    let guard = named_step(job, "name", "Require both parts");
    let run = named_step(job, "id", "partner");
    let mut ctx = json!({"inputs":{"partner":"checks","batch_cli":true,"rust_group":"workspace-libs"},"steps":{
        "gate":{"outcome":"success"},"partner":{"outcome":"success"},
        "batch-cli":{"outcome":"success"},"command-format":{"outcome":"success"}
    }});
    assert!(!truthy(&expr(text(&guard["if"]), &ctx)));
    for id in ["gate", "partner", "batch-cli", "command-format"] {
        for bad in ["failure", "cancelled", "skipped", ""] {
            ctx["steps"][id]["outcome"] = json!(bad);
            assert!(truthy(&expr(text(&guard["if"]), &ctx)), "{id} {bad}");
            if id == "gate" && bad == "cancelled" {
                assert!(truthy(&expr(text(&run["if"]), &ctx)));
            }
        }
        ctx["steps"][id]["outcome"] = json!("success");
    }
    ctx["inputs"]["skip_native"] = json!(true);
    ctx["steps"]["gate"]["outcome"] = json!("skipped");
    ctx["steps"]["command-format"]["outcome"] = json!("skipped");
    assert!(!truthy(&expr(text(&guard["if"]), &ctx)));
}

#[test]
fn format_and_each_xtask_replay_report_their_own_failures() {
    let flow = workflow("gate-part.yml");
    let job = &flow["jobs"]["part"];
    let guard = named_step(job, "name", "Require native format and xtask replays");
    assert_eq!(text(&guard["run"]), "exit 1");
    let ids = [
        "command-format",
        "release-check",
        "component-check",
        "web-check",
        "source-check",
    ];
    let mut ctx = json!({"inputs":{"partner":"native"},"steps":{}});
    for id in ids {
        ctx["steps"][id] = json!({"outcome":"success"});
    }
    assert!(!truthy(&expr(text(&guard["if"]), &ctx)));
    for id in ids {
        for bad in ["failure", "cancelled", "skipped", ""] {
            ctx["steps"][id]["outcome"] = json!(bad);
            assert!(truthy(&expr(text(&guard["if"]), &ctx)), "{id} {bad}");
        }
        ctx["steps"][id]["outcome"] = json!("success");
        assert!(
            named_step(job, "id", id)["continue-on-error"].is_badvalue(),
            "{id}"
        );
    }
}
