//! career-ops as the funnel metrics read it: the report headings, the
//! markdown tracker with its status ledger, the practice pass rate and the
//! score separation of `calibrate.mjs`. None means Python has to answer.

use crate::review::{get, round, str_of, Num, Pairs, Reader};
use careerbrew_career::career_ops::{company_key, report_files, tracker_paths, tracker_stages};
use careerbrew_vault::canon::Canon;
use serde_json::Value;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CALIBRATE_TIMEOUT: Duration = Duration::from_secs(30);

/// `strategy._interviewed`: a screen or a later stage, or a `rejected` row
/// from the Notion import (issue 835).
fn interviewed(row: &Pairs, stage: &str) -> bool {
    matches!(stage, "screen" | "onsite" | "offer")
        || (stage == "rejected"
            && matches!(get(row, "origin"), Some(Canon::Str(origin)) if origin == "notion"))
}

/// `strategy._sets_tier`: a newer row sets its company's tier when it has
/// one, and a Notion import's `history` row never replaces a tier the owner
/// chose (issue 838).
fn sets_tier(tier: &str, held: &str) -> bool {
    !tier.is_empty() && (tier != "history" || held.is_empty() || held == "history")
}

/// `strategy.pass_rates()["practice"]`, None when no loop. A company
/// rejected or withdrawn before any interview is no loop (issue 835). Rows
/// count in date order, not file order (issue 838), and join by
/// `company_key`, so `Acme` and `acme Inc.` are one company (issue 875).
pub fn practice_pass_rate(rows: &[Pairs]) -> Option<Option<Num>> {
    let mut dated: Vec<(&str, &Pairs)> = Vec::new();
    for row in rows {
        let at = match get(row, "at") {
            None | Some(Canon::Null) => "",
            Some(Canon::Str(at)) => at.as_str(),
            Some(_) => return None,
        };
        dated.push((at, row));
    }
    dated.sort_by(|a, b| a.0.cmp(b.0)); // stable, like Python's `sorted`
    let mut latest: Vec<(String, String, Vec<String>, bool)> = Vec::new();
    for (_, row) in dated {
        // `strategy.company_key` joins every spelling of a company (issue 875).
        let company = company_key(str_of(row, "company")?);
        let stage = str_of(row, "stage")?.to_owned();
        let tier = match get(row, "tier") {
            Some(Canon::Null) => String::new(),
            _ => str_of(row, "tier")?.to_owned(),
        };
        let looped = interviewed(row, &stage);
        match latest.iter_mut().find(|(c, _, _, _)| *c == company) {
            Some(slot) => {
                if sets_tier(&tier, &slot.1) {
                    slot.1 = tier;
                }
                slot.2.push(stage);
                slot.3 |= looped;
            }
            None => latest.push((company, tier, vec![stage], looped)),
        }
    }
    let comps: Vec<_> = latest
        .iter()
        .filter(|(_, tier, _, looped)| tier == "practice" && *looped)
        .collect();
    let passed = comps
        .iter()
        .filter(|(_, _, reached, _)| reached.iter().any(|s| s == "onsite" || s == "offer"))
        .count();
    Some((!comps.is_empty()).then(|| Num::Float(round(passed as f64 / comps.len() as f64, 3))))
}

/// The logged applications and the tracker's rows (`strategy.application_rows`).
pub fn application_rows(r: &Reader) -> Option<Vec<Pairs>> {
    let mut rows = r.rows(&r.path("jobs/applications.jsonl"))?;
    if !tracker_paths(&r.root).iter().any(|path| path.is_file()) {
        return Some(rows);
    }
    let tracked = tracker_stages(&r.root, &report_files(&r.root)?)?;
    if tracked.is_empty() {
        return Some(rows);
    }
    let picks = r.json(&r.path("jobs/chosen.json"), Canon::Map(Vec::new()))?;
    let picks = crate::review::or_empty_map(picks)?;
    for row in tracked {
        let text = |value: String| Canon::Str(value);
        rows.push(vec![
            (text("company".into()), text(row.company)),
            (
                text("tier".into()),
                get(&picks, &row.report).cloned().unwrap_or(Canon::Null),
            ),
            (text("stage".into()), text(row.stage)),
            (text("at".into()), text(row.at)),
        ]);
    }
    Some(rows)
}

/// Reads one environment variable.
type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// `career_ops.home()`: where the pinned release's code lives. Some(None) is
/// Python's `CareerOpsError`: the manifest has no `features:` map.
fn career_ops_home(repo: &Path, var: Env) -> Option<Option<PathBuf>> {
    let user = var("HOME").map(PathBuf::from)?;
    if let Some(named) = var("CAREERBREW_CAREER_OPS_DIR")
        .and_then(|named| named.into_string().ok())
        .filter(|named| !named.is_empty())
    {
        if named.starts_with('~') && named != "~" && !named.starts_with("~/") {
            return None;
        }
        return Some(Some(match named.strip_prefix('~') {
            Some(rest) => user.join(rest.trim_start_matches('/')),
            None => PathBuf::from(named),
        }));
    }
    let text = std::fs::read_to_string(repo.join("config/career-ops.yaml")).ok()?;
    let manifest = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
    if !matches!(manifest, Canon::Map(_)) {
        return Some(None);
    }
    let manifest = crate::review::plain_map(&manifest)?;
    if !matches!(get(manifest, "features"), Some(Canon::Map(_))) {
        return Some(None);
    }
    let tag = str_of(manifest, "tag")?;
    let commit: String = str_of(manifest, "commit")?.chars().take(12).collect();
    let base = var("XDG_DATA_HOME")
        .filter(|base| !base.is_empty())
        .map_or_else(|| user.join(".local/share"), PathBuf::from);
    Some(Some(
        base.join(format!("careerbrew/career-ops/{tag}-{commit}")),
    ))
}

/// The data folder and the code folder of a `calibrate.mjs` run. Some(None)
/// when there is nothing to run, None when only Python can tell.
fn calibrate_paths(root: &Path, repo: &Path, var: Env) -> Option<Option<(PathBuf, PathBuf)>> {
    let data = root.join("career-ops");
    if !data.is_dir() {
        return Some(None);
    }
    let Some(home) = career_ops_home(repo, var)? else {
        return Some(None);
    };
    Some(home.join("calibrate.mjs").is_file().then_some((data, home)))
}

/// Whether `score_separation` can tell what to run. It starts no program.
pub fn calibrate_readable(root: &Path, repo: &Path) -> bool {
    calibrate_paths(root, repo, &|name| std::env::var_os(name)).is_some()
}

/// `calibrate.mjs --json` on the data root. Ok(None) is Python's None: no
/// data, no install, no Node, a failed run or one over 30 seconds.
fn calibrate(root: &Path, repo: &Path, var: Env) -> Option<Option<Value>> {
    let Some((data, home)) = calibrate_paths(root, repo, var)? else {
        return Some(None);
    };
    let child = Command::new("node")
        .args(["calibrate.mjs", "--json"])
        .current_dir(&home)
        .env("CAREER_OPS_ROOT", &data)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return Some(None);
    };
    let mut pipe = child.stdout.take()?;
    // Read while waiting: a full pipe would otherwise block the child.
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        pipe.read_to_end(&mut out).map(|_| out)
    });
    let deadline = Instant::now() + CALIBRATE_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().ok()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Some(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let out = reader.join().ok()?.ok()?;
    if !status.success() {
        return Some(None);
    }
    // Python crashes on other bytes than UTF-8: refuse them.
    let text = std::str::from_utf8(&out).ok()?;
    // Only an object counts, so any other first character is Python's None.
    if !text
        .trim_start_matches([' ', '\t', '\n', '\r'])
        .starts_with('{')
    {
        return Some(None);
    }
    // Broken JSON is Python's None too. Node has run, so a hand-over here
    // would lose the report.
    Some(serde_json::from_str(text).ok())
}

/// Python truthiness of a JSON value.
pub(crate) fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `career_ops.score_separation`: the interview rate of the highest rated
/// score band minus the lowest.
fn separation(result: &Value) -> Option<Option<Num>> {
    let verdict = match result.get("verdict").filter(|v| truthy(v)) {
        None => return Some(None),
        Some(verdict) => verdict.as_object()?,
    };
    match verdict.get("kind") {
        None | Some(Value::Null) => return Some(None),
        Some(Value::String(kind)) if kind == "insufficient" => return Some(None),
        _ => {}
    }
    let bands = match result.get("bands").filter(|b| truthy(b)) {
        // Python iterates an object's keys or a text's letters: no band.
        None | Some(Value::Object(_) | Value::String(_)) => return Some(None),
        Some(bands) => bands.as_array()?,
    };
    let rated: Vec<f64> = bands
        .iter()
        .filter_map(|band| match band.as_object()?.get("interviewRate")? {
            Value::Bool(flag) => Some(f64::from(u8::from(*flag))),
            Value::Number(n) => n.as_f64(),
            _ => None,
        })
        .collect();
    Some((rated.len() >= 2).then(|| Num::Float(rated[rated.len() - 1] - rated[0])))
}

/// `career_ops.score_separation(career_ops.calibrate())`.
pub fn score_separation(root: &Path, repo: &Path) -> Option<Option<Num>> {
    match calibrate(root, repo, &|name| std::env::var_os(name))? {
        Some(result) => separation(&result),
        None => Some(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn separation_is_the_top_band_minus_the_bottom_one() {
        let bands =
            json!([{"interviewRate": 10}, {"interviewRate": null}, {"interviewRate": 35.5}]);
        let enough = json!({"verdict": {"kind": "separates"}, "bands": bands});
        assert_eq!(separation(&enough), Some(Some(Num::Float(25.5))));
        let thin = json!({"verdict": {"kind": "insufficient"}, "bands": bands});
        assert_eq!(separation(&thin), Some(None));
        let one = json!({"verdict": {"kind": "flat"}, "bands": [{"interviewRate": 1}]});
        assert_eq!(separation(&one), Some(None));
        assert_eq!(separation(&json!({})), Some(None));
        let inverted = json!({"verdict": {"kind": "inverted"}, "bands": [{"interviewRate": 40}, {"interviewRate": 20}]});
        assert_eq!(separation(&inverted), Some(Some(Num::Float(-20.0))));
    }

    // The values below were recorded from `career_ops` and `strategy`.
    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn application(company: &str, tier: Option<&str>, stage: &str, day: u8, origin: &str) -> Pairs {
        let text = |value: &str| Canon::Str(value.into());
        vec![
            (text("company"), text(company)),
            (text("tier"), tier.map_or(Canon::Null, text)),
            (text("stage"), text(stage)),
            (text("at"), text(&format!("day-{day:02}"))),
            (text("origin"), text(origin)),
        ]
    }

    #[test]
    fn the_practice_pass_rate_matches_python() {
        let row = application;
        let practice = Some("practice");
        let rate = |rows: &[Pairs]| practice_pass_rate(rows).unwrap();
        let joined = [
            row("Acme", practice, "screen", 1, ""),
            row("acme\u{1c}Inc", None, "onsite", 2, ""),
            row("Globex", practice, "screen", 1, ""),
        ];
        assert_eq!(rate(&joined), Some(Num::Float(0.5)));
        let unsorted = [
            row("Acme", Some("dream"), "onsite", 5, ""),
            row("Acme", practice, "screen", 1, ""),
        ];
        assert_eq!(rate(&unsorted), None);
        let history = [
            row("Acme", practice, "screen", 1, ""),
            row("Acme", Some("history"), "offer", 2, "notion"),
        ];
        assert_eq!(rate(&history), Some(Num::Float(1.0)));
        let rejected = [
            row("Acme", practice, "rejected", 1, "notion"),
            row("Globex", practice, "rejected", 1, ""),
        ];
        assert_eq!(rate(&rejected), Some(Num::Float(0.0)));
        assert_eq!(rate(&[row("Acme", practice, "applied", 1, "")]), None);
    }

    /// A data root, a repo with a manifest and `calibrate.mjs` in the release
    /// folder that the manifest names.
    #[test]
    fn calibrate_answers_as_python_does() {
        let dir = tempfile::tempdir().unwrap();
        let (root, repo) = (dir.path().join("home"), dir.path().join("repo"));
        std::fs::create_dir_all(root.join("career-ops")).unwrap();
        let manifest = repo.join("config/career-ops.yaml");
        let good = "tag: v1\ncommit: abc\nfeatures:\n  scan: kept\n";
        write(&manifest, good);
        let release = dir.path().join("careerbrew/career-ops/v1-abc");
        std::fs::create_dir_all(&release).unwrap();
        let var = |name: &str| {
            ["HOME", "XDG_DATA_HOME"]
                .contains(&name)
                .then(|| dir.path().as_os_str().to_owned())
        };
        let run = || calibrate(&root, &repo, &var);
        assert_eq!(run(), Some(None), "no calibrate.mjs");
        let script = release.join("calibrate.mjs");
        write(&script, "console.log(JSON.stringify({a: 1}));\n");
        assert_eq!(run(), Some(Some(json!({"a": 1}))), "env unset");
        for bad in ["tag: v1\ncommit: abc\n", "features: [scan]\n", "- a\n", ""] {
            write(&manifest, bad);
            assert_eq!(run(), Some(None), "{bad:?}");
        }
        write(&manifest, good);
        write(&script, "console.log('{}');\nprocess.exitCode = 1;\n");
        assert_eq!(run(), Some(None), "node exit 1");
        write(&script, "console.log('no data yet');\n");
        assert_eq!(run(), Some(None), "not JSON");
        write(&script, "console.log('{}');\n");
        std::fs::remove_dir(root.join("career-ops")).unwrap();
        assert_eq!(run(), Some(None), "no career-ops data");
    }

    #[test]
    fn a_calibrate_run_gets_the_data_root_and_stops_after_thirty_seconds() {
        let dir = tempfile::tempdir().unwrap();
        let (root, repo) = (dir.path().join("home"), dir.path().join("repo"));
        std::fs::create_dir_all(root.join("career-ops")).unwrap();
        write(
            &repo.join("config/career-ops.yaml"),
            "tag: v1\ncommit: abc\nfeatures:\n  scan: kept\n",
        );
        let script = dir
            .path()
            .join("careerbrew/career-ops/v1-abc/calibrate.mjs");
        let var = |name: &str| {
            ["HOME", "XDG_DATA_HOME"]
                .contains(&name)
                .then(|| dir.path().as_os_str().to_owned())
        };
        write(
            &script,
            "console.log(JSON.stringify({root: process.env.CAREER_OPS_ROOT}));\n",
        );
        let data = root.join("career-ops");
        assert_eq!(
            calibrate(&root, &repo, &var),
            Some(Some(json!({"root": data.to_str().unwrap()})))
        );
        write(
            &script,
            "console.log('{}');\nsetTimeout(() => {}, 120000);\n",
        );
        let started = Instant::now();
        assert_eq!(calibrate(&root, &repo, &var), Some(None));
        let waited = started.elapsed().as_secs();
        assert!((30..90).contains(&waited), "{waited} s");
    }
}
