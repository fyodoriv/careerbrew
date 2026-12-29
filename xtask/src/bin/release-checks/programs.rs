//! Start `release-program.yml` again when the newest release misses a ready program (#3319).
//! One look and at most one start: no loop and no wait.
use super::{
    driver::{api, command, job_summary, Result},
    version,
};
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use std::{fs, path::Path};
use yaml_rust2::{Yaml, YamlLoader};

const WORKFLOW: &str = "release-program.yml";
const TRIES: usize = 5;

/// The platforms of the build matrix, the only list of them.
fn targets(dir: &str) -> Result<Vec<String>> {
    let text = fs::read_to_string(Path::new(dir).join(".github/workflows").join(WORKFLOW))?;
    let docs = YamlLoader::load_from_str(&text)?;
    let rows = docs
        .first()
        .and_then(|doc| doc["jobs"]["program"]["strategy"]["matrix"]["include"].as_vec());
    let targets: Vec<_> = rows
        .into_iter()
        .flatten()
        .filter_map(|row| Yaml::as_str(&row["target"]))
        .map(str::to_owned)
        .collect();
    if targets.is_empty() {
        return Err(format!("no platform in the matrix of {WORKFLOW}").into());
    }
    Ok(targets)
}

/// What the newest release misses: the files that a build adds, and the checksums that stand
/// without their program, which no build may replace.
#[derive(Default)]
struct Missing {
    files: Vec<String>,
    lone_checksums: Vec<String>,
    buildable: bool,
}

fn missing(targets: &[String], release: &Value) -> Missing {
    // A half-uploaded file is listed too, with another state. It is not a file yet.
    let have: Vec<&str> = release["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|asset| asset["state"] == "uploaded")
        .filter_map(|asset| asset["name"].as_str())
        .collect();
    let mut found = Missing::default();
    for target in targets {
        let archive = format!("careerbrew-{target}.tar.gz");
        let checksum = format!("{archive}.sha256");
        match (
            have.contains(&archive.as_str()),
            have.contains(&checksum.as_str()),
        ) {
            (true, true) => {}
            (false, true) => {
                found.files.push(archive);
                found.lone_checksums.push(checksum);
            }
            (program, false) => {
                if !program {
                    found.files.push(archive);
                }
                found.files.push(checksum);
                found.buildable = true;
            }
        }
    }
    found
}

/// The runs for `tag` of the last 24 hours, and whether one of them still has to end.
fn tries(runs: &[Value], tag: &str, now: DateTime<Utc>) -> (usize, bool) {
    let title = format!("release-program {tag}");
    // A run that started before the titles named the tag may be for this one.
    let waiting = runs.iter().any(|run| {
        run["status"] != "completed"
            && (run["display_title"] == title.as_str() || run["display_title"] == "release-program")
    });
    let recent = runs
        .iter()
        .filter(|run| run["display_title"] == title.as_str())
        .filter_map(|run| run["created_at"].as_str())
        .filter_map(|text| DateTime::parse_from_rfc3339(text).ok())
        .filter(|created| now.signed_duration_since(created) < Duration::hours(24))
        .count();
    (recent, waiting)
}

fn say(line: &str) -> Result<()> {
    println!("::notice::release-on-need: {line}");
    job_summary(line)
}

pub(super) fn finish(repo: &str, dir: &str) -> Result<()> {
    let releases = api(&["api", &format!("repos/{repo}/releases?per_page=10")])?;
    let newest = releases
        .as_array()
        .ok_or("missing releases")?
        .iter()
        .find(|release| release["draft"] != true && release["prerelease"] != true);
    let Some((release, tag)) = newest.and_then(|release| {
        let tag = release["tag_name"].as_str()?;
        version(tag).map(|_| (release, tag))
    }) else {
        println!("release-on-need: no release to complete");
        return Ok(());
    };
    let found = missing(&targets(dir)?, release);
    if found.files.is_empty() {
        println!("release-on-need: {tag} holds every ready program");
        return Ok(());
    }
    let files = found.files.join(", ");
    let start = format!("Release {tag} misses {files}.");
    if !found.buildable {
        let lone = found.lone_checksums.join(", ");
        return say(&format!("{start} No new try: {lone} is there without its program, and a try never replaces a file. Delete {lone} from the release; the next run then builds both."));
    }
    let data = api(&[
        "api",
        "-X",
        "GET",
        &format!("repos/{repo}/actions/workflows/{WORKFLOW}/runs"),
        "-f",
        "event=workflow_dispatch",
        "-f",
        "per_page=100",
    ])?;
    let runs = data["workflow_runs"]
        .as_array()
        .ok_or("missing workflow runs")?;
    let (recent, waiting) = tries(runs, tag, Utc::now());
    if waiting {
        return say(&format!(
            "{start} No new try: a release-program run for {tag} is still queued or running."
        ));
    }
    if recent >= TRIES {
        return say(&format!("{start} No new try: {recent} tries in the last 24 hours. Read the failed release-program runs, fix the cause, then run: gh workflow run {WORKFLOW} --ref main -f tag={tag}"));
    }
    // `--ref main` takes the workflow of main; its build job checks out the tag.
    command(
        "gh",
        &[
            "workflow",
            "run",
            WORKFLOW,
            "--repo",
            repo,
            "--ref",
            "main",
            "-f",
            &format!("tag={tag}"),
        ],
        ".",
    )?;
    say(&format!(
        "{start} Started {WORKFLOW} for {tag}, try {} of {TRIES} in 24 hours.",
        recent + 1
    ))
}
