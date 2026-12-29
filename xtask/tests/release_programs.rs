//! A newest release without its ready programs gets another build (#3319). Fake `gh`, no network.
use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

const PROGRAM: &str = include_str!("../../.github/workflows/release-program.yml");
const ON_NEED: &str = include_str!("../../.github/workflows/release-on-need.yml");
const LINUX: &str = "careerbrew-x86_64-unknown-linux-gnu.tar.gz";
const MAC: &str = "careerbrew-aarch64-apple-darwin.tar.gz";
const START: &str =
    "workflow run release-program.yml --repo example/careerbrew --ref main -f tag=v0.1.1";

fn executable(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// One decision: the calls to `gh`, the job summary and the output.
struct Answer {
    calls: String,
    summary: String,
    out: Output,
}

impl Answer {
    fn starts(&self) -> usize {
        self.calls.lines().filter(|line| *line == START).count()
    }
}

fn decide_with(workflow: &str, releases: &Value, runs: &[Value]) -> Answer {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join(".github/workflows")).unwrap();
    fs::create_dir(root.join("bin")).unwrap();
    fs::write(root.join(".github/workflows/release-program.yml"), workflow).unwrap();
    fs::write(root.join("releases"), releases.to_string()).unwrap();
    // The API gives at most 100 runs on a page. `--slurp` puts all pages in one array.
    let mut pages: Vec<_> = runs
        .chunks(100)
        .map(|page| json!({"workflow_runs": page}))
        .collect();
    if pages.is_empty() {
        pages.push(json!({"workflow_runs": []}));
    }
    fs::write(root.join("first-page"), pages[0].to_string()).unwrap();
    fs::write(root.join("pages"), json!(pages).to_string()).unwrap();
    executable(
        &root.join("bin/gh"),
        r#"#!/bin/sh
set -eu
echo "$*" >> "$HOME/calls"
case "$*" in
  *"releases?per_page="*) cat "$HOME/releases" ;;
  *"--paginate --slurp"*release-program.yml/runs*) cat "$HOME/pages" ;;
  *release-program.yml/runs*) cat "$HOME/first-page" ;;
  "workflow run "*) ;;
  *) exit 1 ;;
esac
"#,
    );
    fs::write(root.join("calls"), "").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_release-checks"))
        .env_clear()
        .current_dir(root)
        .env("HOME", root)
        .env("PATH", format!("{}/bin:/usr/bin:/bin", root.display()))
        .env("GITHUB_STEP_SUMMARY", root.join("summary"))
        .args(["programs", "--repo", "example/careerbrew"])
        .output()
        .unwrap();
    Answer {
        calls: fs::read_to_string(root.join("calls")).unwrap(),
        summary: fs::read_to_string(root.join("summary")).unwrap_or_default(),
        out,
    }
}

fn decide(releases: &Value, runs: &[Value]) -> Answer {
    let answer = decide_with(PROGRAM, releases, runs);
    assert!(answer.out.status.success(), "{:?}", answer.out);
    answer
}

/// The newest release `v0.1.1` with these uploaded files, and an older one without any.
fn release(files: &[&str]) -> Value {
    let assets: Vec<_> = files
        .iter()
        .map(|name| json!({"name": name, "state": "uploaded"}))
        .collect();
    json!([
        {"tag_name": "v9.0.0", "draft": true, "assets": []},
        {"tag_name": "v0.1.1", "draft": false, "assets": assets},
        {"tag_name": "v0.1.0", "draft": false, "assets": []},
    ])
}

fn sums(name: &str) -> String {
    format!("{name}.sha256")
}

/// A `release-program` run that somebody started `hours` ago.
fn run(title: &str, status: &str, hours: i64) -> Value {
    let then = chrono::Utc::now() - chrono::Duration::minutes(hours * 60 + 1);
    json!({"display_title": title, "status": status, "created_at": then.to_rfc3339()})
}

#[test]
fn a_release_with_all_files_starts_nothing() {
    let answer = decide(&release(&[LINUX, &sums(LINUX), MAC, &sums(MAC)]), &[]);
    assert_eq!(answer.starts(), 0);
    assert_eq!(answer.summary, "");
    // Nothing is missing, so the runs are not even asked for.
    assert_eq!(answer.calls.lines().count(), 1, "{}", answer.calls);
}

#[test]
fn a_missing_mac_program_starts_one_build() {
    let answer = decide(&release(&[LINUX, &sums(LINUX)]), &[]);
    assert_eq!(answer.starts(), 1, "{}", answer.calls);
    assert_eq!(
        answer.summary,
        format!(
            "Release v0.1.1 misses {MAC}, {}. Started release-program.yml for v0.1.1, try 1 of 5 in 24 hours.\n",
            sums(MAC)
        )
    );
}

#[test]
fn a_missing_checksum_or_a_half_uploaded_file_starts_one_build() {
    let answer = decide(&release(&[LINUX, &sums(LINUX), MAC]), &[]);
    assert_eq!(answer.starts(), 1, "{}", answer.calls);
    assert!(answer
        .summary
        .starts_with(&format!("Release v0.1.1 misses {}. Started", sums(MAC))));
    let mut releases = release(&[LINUX, &sums(LINUX)]);
    releases[1]["assets"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": MAC, "state": "starter"}));
    assert_eq!(decide(&releases, &[]).starts(), 1);
}

#[test]
fn a_checksum_without_its_program_is_left_to_a_person() {
    let answer = decide(&release(&[LINUX, &sums(LINUX), &sums(MAC)]), &[]);
    assert_eq!(answer.starts(), 0, "{}", answer.calls);
    assert_eq!(
        answer.summary,
        format!(
            "Release v0.1.1 misses {MAC}. No new try: {0} is there without its program, and a try never replaces a file. Delete {0} from the release; the next run then builds both.\n",
            sums(MAC)
        )
    );
}

#[test]
fn an_unfinished_run_for_the_tag_starts_nothing() {
    let files = release(&[LINUX, &sums(LINUX)]);
    for status in ["queued", "in_progress", "pending", "waiting", "requested"] {
        // A run without a tag in its title started before the titles named it: it may be this tag.
        for title in ["release-program v0.1.1", "release-program"] {
            let answer = decide(&files, &[run(title, status, 0)]);
            assert_eq!(answer.starts(), 0, "{status} {title}");
            assert!(
                answer.summary.contains("is still queued or running"),
                "{}",
                answer.summary
            );
        }
    }
    let others = [
        run("release-program v0.1.0", "in_progress", 0),
        run("release-program rehearsal", "queued", 0),
        run("release-program v0.1.1", "completed", 1),
        run("release-program", "completed", 1),
    ];
    let answer = decide(&files, &others);
    assert_eq!(answer.starts(), 1, "{}", answer.calls);
    assert!(answer.summary.contains("try 2 of 5"), "{}", answer.summary);
}

#[test]
fn five_tries_in_24_hours_are_the_limit() {
    let files = release(&[LINUX, &sums(LINUX)]);
    let mut runs: Vec<_> = (1..=4)
        .map(|hours| run("release-program v0.1.1", "completed", hours))
        .collect();
    // A try of yesterday no longer counts.
    runs.push(run("release-program v0.1.1", "completed", 24));
    assert_eq!(decide(&files, &runs).starts(), 1);
    runs.push(run("release-program v0.1.1", "completed", 23));
    let answer = decide(&files, &runs);
    assert_eq!(answer.starts(), 0, "{}", answer.calls);
    assert_eq!(
        answer.summary,
        format!(
            "Release v0.1.1 misses {MAC}, {}. No new try: 5 tries in the last 24 hours. Read the failed release-program runs, fix the cause, then run: gh workflow run release-program.yml --ref main -f tag=v0.1.1\n",
            sums(MAC)
        )
    );
}

/// `count` tries of `tag`, all older than 24 hours. Some had no runner and were cancelled.
fn old_tries(tag: &str, count: i64) -> Vec<Value> {
    (1..=count)
        .map(|day| {
            let mut one = run(&format!("release-program {tag}"), "completed", day * 24);
            one["conclusion"] = json!(["failure", "cancelled", "success"][day as usize % 3]);
            one
        })
        .collect()
}

#[test]
fn ten_tries_of_a_tag_are_the_total_limit() {
    let files = release(&[LINUX, &sums(LINUX)]);
    assert_eq!(decide(&files, &old_tries("v0.1.1", 9)).starts(), 1);
    let answer = decide(&files, &old_tries("v0.1.1", 10));
    assert_eq!(answer.starts(), 0, "{}", answer.calls);
    assert_eq!(
        answer.summary,
        format!(
            "Release v0.1.1 misses {MAC}, {}. No new try: 10 tries in total, the limit is 10. Read the failed release-program runs, fix the cause, then run: gh workflow run release-program.yml --ref main -f tag=v0.1.1\n",
            sums(MAC)
        )
    );
    // The limit of an older tag never blocks a newer one.
    assert_eq!(decide(&files, &old_tries("v0.1.0", 10)).starts(), 1);
}

#[test]
fn the_tries_of_every_page_of_runs_count() {
    let files = release(&[LINUX, &sums(LINUX)]);
    let mut runs = old_tries("v0.1.0", 100);
    runs.extend(old_tries("v0.1.1", 10));
    let answer = decide(&files, &runs);
    assert_eq!(answer.starts(), 0, "{}", answer.calls);
    assert!(
        answer.summary.contains("10 tries in total"),
        "{}",
        answer.summary
    );
}

#[test]
fn no_release_is_no_error() {
    let draft = json!([{"tag_name": "v1.0.0", "draft": true, "assets": []}]);
    let odd = json!([{"tag_name": "trial", "draft": false, "assets": []}]);
    for releases in [json!([]), draft, odd] {
        let answer = decide(&releases, &[]);
        assert_eq!(answer.calls.lines().count(), 1, "{}", answer.calls);
    }
}

#[test]
fn the_platforms_come_from_the_matrix_of_release_program() {
    let more = PROGRAM.replace(
        "        include:\n",
        "        include:\n          - { runner: ubuntu-24.04, target: riscv64gc-unknown-linux-gnu }\n",
    );
    assert_ne!(more, PROGRAM);
    let all = release(&[LINUX, &sums(LINUX), MAC, &sums(MAC)]);
    let answer = decide_with(&more, &all, &[]);
    assert!(
        answer
            .summary
            .contains("careerbrew-riscv64gc-unknown-linux-gnu.tar.gz"),
        "{:?}",
        answer.out
    );
    // A matrix that cannot be read is an error, never "nothing is missing".
    let none = decide_with("jobs: {}\n", &all, &[]);
    assert!(!none.out.status.success());
    // The names that the decision expects are the names that the build packs.
    assert!(PROGRAM.contains("file=\"careerbrew-$TARGET.tar.gz\""));
}

#[test]
fn the_workflows_name_the_tag_and_ask_for_no_new_permission() {
    let program = yaml_rust2::YamlLoader::load_from_str(PROGRAM).unwrap();
    assert_eq!(
        program[0]["run-name"].as_str(),
        Some("release-program ${{ inputs.tag || 'rehearsal' }}")
    );
    let on_need = yaml_rust2::YamlLoader::load_from_str(ON_NEED).unwrap();
    let job = &on_need[0]["jobs"]["release"];
    assert_eq!(job["permissions"].as_hash().unwrap().len(), 3);
    let steps = job["steps"].as_vec().unwrap();
    assert!(steps
        .iter()
        .any(|step| step["id"].as_str() == Some("build")));
    let last = steps.last().unwrap();
    assert_eq!(
        last["run"].as_str(),
        Some(r#"target/debug/release-checks programs --repo "$REPO""#)
    );
    // It runs after a refused or failed release too, but not right after a publish: the run that
    // the step before it started may not be listed yet.
    assert_eq!(
        last["if"].as_str(),
        Some("${{ !cancelled() && steps.build.outcome == 'success' && steps.publish.outputs.published != 'true' }}")
    );
}

/// Run the upload step of `release-program.yml` over one built Mac pair, against a release with
/// `files`. The answer is the calls to `gh` and the checksums that it uploaded.
fn upload(files: &[&str]) -> (String, String) {
    let docs = yaml_rust2::YamlLoader::load_from_str(PROGRAM).unwrap();
    let steps = docs[0]["jobs"]["upload"]["steps"].as_vec().unwrap();
    let script = steps.last().unwrap()["run"].as_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("bin")).unwrap();
    fs::create_dir(root.join("program")).unwrap();
    fs::write(root.join("program").join(MAC), "new build\n").unwrap();
    fs::write(root.join("program").join(sums(MAC)), "of the new build\n").unwrap();
    fs::write(root.join("have"), files.join("\n")).unwrap();
    executable(
        &root.join("bin/gh"),
        r#"#!/bin/sh
set -eu
echo "$*" >> "$HOME/calls"
case "$*" in
  "release view "*) cat "$HOME/have" ;;
  "release download "*)
    while [ "$1" != --dir ]; do shift; done
    mkdir -p "$2"
    echo "published build" > "$2/careerbrew-aarch64-apple-darwin.tar.gz" ;;
  "release upload "*)
    for file in "$@"; do
      case "$file" in *.sha256) cat "$file" >> "$HOME/uploaded" ;; esac
    done ;;
  *) exit 1 ;;
esac
"#,
    );
    fs::write(root.join("calls"), "").unwrap();
    let out = Command::new("bash")
        .env_clear()
        .current_dir(root)
        .env("HOME", root)
        .env("PATH", format!("{}/bin:/usr/bin:/bin", root.display()))
        .env("RUNNER_TEMP", root)
        .env("GITHUB_REPOSITORY", "example/careerbrew")
        .env("TAG", "v0.1.1")
        .args(["-c", script])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    (
        fs::read_to_string(root.join("calls")).unwrap(),
        fs::read_to_string(root.join("uploaded")).unwrap_or_default(),
    )
}

#[test]
fn a_later_build_never_replaces_a_file_of_the_release() {
    let (calls, uploaded) = upload(&[]);
    assert!(calls.contains("release upload v0.1.1"), "{calls}");
    assert_eq!(uploaded, "of the new build\n");
    let (calls, _) = upload(&[MAC, &sums(MAC)]);
    assert!(!calls.contains("release upload"), "{calls}");
    let (calls, _) = upload(&[&sums(MAC)]);
    assert!(!calls.contains("release upload"), "{calls}");
    // Only the checksum is missing: it is made from the published program, and only it goes up.
    let (calls, uploaded) = upload(&[MAC]);
    let sent = calls
        .lines()
        .find(|line| line.starts_with("release upload"))
        .unwrap();
    assert!(sent.ends_with(&sums(MAC)), "{sent}");
    assert_eq!(sent.matches(".tar.gz").count(), 1, "{sent}");
    // shasum -a 256 of "published build\n".
    assert!(uploaded.ends_with(&format!("  {MAC}\n")), "{uploaded}");
    assert_eq!(uploaded.split_whitespace().next().unwrap().len(), 64);
}
