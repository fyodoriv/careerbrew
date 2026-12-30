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
const DAY_LIMIT: usize = 5;
const TOTAL_LIMIT: usize = 10;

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

/// The runs for `tag`: all of them, those of the last 24 hours, and whether one still has to end.
/// Every run counts, whatever its result: a cancelled one used the queue too.
fn tries(runs: &[Value], tag: &str, now: DateTime<Utc>) -> (usize, usize, bool) {
    let title = format!("release-program {tag}");
    // A run that started before the titles named the tag may be for this one.
    let waiting = runs.iter().any(|run| {
        run["status"] != "completed"
            && (run["display_title"] == title.as_str() || run["display_title"] == "release-program")
    });
    let of_tag = runs
        .iter()
        .filter(|run| run["display_title"] == title.as_str());
    let total = of_tag.clone().count();
    let recent = of_tag
        .filter_map(|run| run["created_at"].as_str())
        .filter_map(careerbrew_vault::clock::aware_at)
        .filter(|created| now.signed_duration_since(created) < Duration::hours(24))
        .count();
    (total, recent, waiting)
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
    // The total limit needs the runs of all ages, so read every page.
    let pages = api(&[
        "api",
        "--paginate",
        "--slurp",
        "-X",
        "GET",
        &format!("repos/{repo}/actions/workflows/{WORKFLOW}/runs"),
        "-f",
        "event=workflow_dispatch",
        "-f",
        "per_page=100",
    ])?;
    let mut runs = vec![];
    for page in pages.as_array().ok_or("missing workflow runs")? {
        let page = page["workflow_runs"].as_array();
        runs.extend_from_slice(page.ok_or("missing workflow runs")?);
    }
    let (total, recent, waiting) = tries(&runs, tag, Utc::now());
    if waiting {
        return say(&format!(
            "{start} No new try: a release-program run for {tag} is still queued or running."
        ));
    }
    let by_hand = format!("Read the failed release-program runs, fix the cause, then run: gh workflow run {WORKFLOW} --ref main -f tag={tag}");
    if total >= TOTAL_LIMIT {
        return say(&format!(
            "{start} No new try: {total} tries in total, the limit is {TOTAL_LIMIT}. {by_hand}"
        ));
    }
    if recent >= DAY_LIMIT {
        return say(&format!(
            "{start} No new try: {recent} tries in the last 24 hours. {by_hand}"
        ));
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
        "{start} Started {WORKFLOW} for {tag}, try {} of {DAY_LIMIT} in 24 hours.",
        recent + 1
    ))
}
