//! Offline handbook audit and opt-in manifest generator. Only public source files can provide evidence.
mod generate;
mod manifest;
use regex::RegexBuilder;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path},
    process::ExitCode,
};

const COVERAGE: &str = "knowledge/research/tech-interview-handbook-coverage.yaml";
const MANIFEST: &str = "knowledge/research/tech-interview-handbook-manifest.json";

fn revision(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn evidence(path: &str, pattern: &str) -> bool {
    if path.is_empty() || pattern.is_empty() || path.starts_with("private") {
        return false;
    }
    let Ok(rx) = RegexBuilder::new(pattern).multi_line(true).build() else {
        return false;
    };
    let mut current = Path::new("").to_path_buf();
    for part in Path::new(path).components() {
        let Component::Normal(name) = part else {
            return false;
        };
        if name.as_encoded_bytes().starts_with(b".") || name == "private" {
            return false;
        }
        current.push(name);
        if current.is_symlink() {
            return false;
        }
    }
    fn visit(path: &Path, rx: &regex::Regex) -> bool {
        if path.is_symlink() {
            return false;
        }
        if path.is_dir() {
            return fs::read_dir(path).is_ok_and(|entries| {
                entries.flatten().any(|e| {
                    let name = e.file_name();
                    !name.as_encoded_bytes().starts_with(b".")
                        && name != "private"
                        && visit(&e.path(), rx)
                })
            });
        }
        path.is_file()
            && fs::read(path).is_ok_and(|data| rx.is_match(&String::from_utf8_lossy(&data)))
    }
    visit(&current, &rx)
}

fn included(it: &Value, mut problem: impl FnMut(String)) {
    let consumers = rows(&it["consumers"]);
    if consumers.is_empty() {
        problem("an included item needs >= 1 consumer skill".into())
    }
    for c in consumers {
        let name = string(c);
        if name.contains('/') || !Path::new("skills").join(name).join("SKILL.md").is_file() {
            problem(format!(
                "unknown consumer skill {} (fix: name a folder in skills/)",
                quoted(name)
            ))
        }
    }
    let deck = string(&it["deck"]);
    match string(&it["cards"]) {
        "public"
            if deck.contains('/')
                || !Path::new("knowledge/cards")
                    .join(format!("{deck}.yaml"))
                    .is_file() =>
        {
            let got = it["deck"]
                .as_str()
                .map(quoted)
                .unwrap_or_else(|| "None".into());
            problem(format!(
                "public cards need a deck in knowledge/cards/ (got {got})"
            ))
        }
        cards @ ("none" | "private") if !deck.is_empty() => problem(format!(
            "{cards} cards take no public deck (private answers stay in private/)"
        )),
        "none" | "private" | "public" => (),
        _ => problem("cards must be one of ['none', 'private', 'public']".into()),
    }
    let proofs = rows(&it["evidence"]);
    match string(&it["coverage"]) {
        level @ ("partial" | "covered") if proofs.is_empty() => problem(format!(
            "{level} needs evidence (a repo path and a regex that matches there)"
        )),
        "gap" if !proofs.is_empty() => {
            problem("a gap has no evidence (fix: mark it partial, or drop the evidence)".into())
        }
        "partial" | "covered" | "gap" => (),
        _ => problem("coverage must be one of ['covered', 'gap', 'partial']".into()),
    }
    for proof in proofs {
        let path = string(&proof["path"]);
        let pattern = string(&proof["match"]);
        if matches!(pattern, r"\S" | "." | ".*") {
            problem(format!(
                "trivial evidence pattern {} (fix: match a specific criterion in {})",
                quoted(pattern),
                quoted(path)
            ))
        } else if !evidence(path, pattern) {
            problem(format!(
                "evidence {} has no line matching {}",
                quoted(path),
                quoted(pattern)
            ))
        }
    }
}

fn audit(cov: &Value, man: &Value, fail: &mut Vec<String>) {
    let rev = string(&cov["source"]["revision"]);
    if !revision(rev) {
        fail.push(format!(
            "{COVERAGE}: source.revision must be a full commit id"
        ))
    }
    if rev != man["revision"] {
        fail.push(format!("{COVERAGE}: revision {rev:.12} differs from the manifest's {:.12} (fix: regenerate the manifest at the coverage revision, or update the coverage file)",string(&man["revision"])))
    }
    let entries = rows(&man["items"]);
    let by_id: BTreeMap<_, _> = entries.iter().map(|m| (string(&m["id"]), m)).collect();
    if man["count"] != by_id.len() || entries.len() != by_id.len() {
        fail.push(format!(
            "{MANIFEST}: count {} but {} unique items (fix: rerun cargo xtask handbook generate)",
            man["count"],
            by_id.len()
        ))
    }
    let mut seen = BTreeMap::new();
    let mut order = vec![];
    for (i, it) in rows(&cov["items"]).iter().enumerate() {
        let fallback = format!("<item {}>", i + 1);
        let id = it["id"]
            .as_str()
            .filter(|v| !v.is_empty())
            .unwrap_or(&fallback);
        let count = seen.entry(id.to_owned()).or_insert(0);
        *count += 1;
        if *count == 1 {
            order.push(id.to_string())
        }
        let mut problem = |msg: String| fail.push(format!("{COVERAGE} {id}: {msg}"));
        for key in ["id", "url", "section", "access", "decision", "reason"] {
            if string(&it[key]).trim().is_empty() {
                problem(format!("no {key}"))
            }
        }
        let Some(m) = by_id.get(id) else {
            problem(
                "not in the manifest (fix: use a manifest id, or regenerate the manifest)".into(),
            );
            continue;
        };
        if !string(&it["url"]).is_empty()
            && it["url"] != m["site_url"]
            && it["url"] != m["github_url"]
        {
            problem("url is not the manifest's site_url or github_url".into())
        }
        let expected = if string(&m["site_url"]).is_empty() {
            "repo-only"
        } else if m["kind"] == "guide" && m["in_sidebar"] != true {
            "unlisted"
        } else {
            "public"
        };
        let access = string(&it["access"]);
        if !matches!(access, "public" | "unlisted" | "repo-only") {
            problem("access must be one of ['public', 'repo-only', 'unlisted']".into())
        } else if access != expected {
            problem(format!("access {access} but the manifest says {expected}"))
        }
        if string(&it["reason"]).chars().count() > 160 {
            problem("reason is over 160 characters (fix: summarize in your own words; never paste handbook text)".into())
        }
        match string(&it["decision"]) {
            "exclude" => (),
            "include" => included(it, problem),
            _ => problem("decision must be include or exclude".into()),
        }
    }
    for id in order {
        let count = seen[&id];
        if count > 1 {
            fail.push(format!(
                "{COVERAGE} {id}: listed {count} times (fix: keep one entry)"
            ))
        }
    }
    for id in by_id.keys().filter(|id| !seen.contains_key(**id)) {
        fail.push(format!("{COVERAGE}: manifest item {id} has no entry (fix: add it with a decision and a reason)"))
    }
    let task = string(&cov["follow_up_task"]);
    if task.is_empty()
        || !task
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    {
        fail.push(format!(
            "{COVERAGE}: follow_up_task must name the import task id (fix: add the task)"
        ))
    }
    if cov["follow_up_issue"].as_u64().unwrap_or(0) == 0 {
        fail.push(format!("{COVERAGE}: follow_up_issue must be the import task's issue number (fix: gh issue create, then write its number)"))
    }
}

fn check(gaps: bool) -> Result<bool, String> {
    let mut fail = vec![];
    for (name, fix) in [
        (COVERAGE, "write it"),
        (MANIFEST, "run cargo xtask handbook generate"),
    ] {
        if !Path::new(name).is_file() {
            fail.push(format!("{name}: missing (fix: {fix})"))
        }
    }
    let (mut cov, mut man) = (Value::Null, Value::Null);
    if fail.is_empty() {
        cov = careerbrew_setup::value::yaml_read(
            &fs::read_to_string(COVERAGE).map_err(|_| "cannot read coverage")?,
        )?;
        man = serde_json::from_slice(&fs::read(MANIFEST).map_err(|_| "cannot read manifest")?)
            .map_err(|_| "invalid manifest")?;
        audit(&cov, &man, &mut fail);
    }
    let items = rows(&cov["items"]);
    let included: Vec<_> = items
        .iter()
        .filter(|it| it["decision"] == "include")
        .collect();
    if gaps {
        for it in included.iter().filter(|it| it["coverage"] != "covered") {
            println!(
                "{:8} {}  {}",
                string(&it["coverage"]),
                string(&it["id"]),
                string(&it["url"])
            )
        }
    }
    for p in &fail {
        println!("FAIL  {p}")
    }
    let count = |level: &str| included.iter().filter(|it| it["coverage"] == level).count();
    println!("check-handbook-coverage: {} manifest items, {} entries, {} included ({} covered, {} partial, {} gap), {} problem(s)",rows(&man["items"]).len(),items.len(),included.len(),count("covered"),count("partial"),count("gap"),fail.len());
    Ok(fail.is_empty())
}

pub fn command(args: &[String]) -> ExitCode {
    let result = match args {
        [] => check(false),
        [g] if g == "--gaps" => check(true),
        [cmd, rest @ ..] if cmd == "generate" => return generate::command(rest),
        [m] if m == "manifest" => manifest::render().map(|text| {
            println!("{text}");
            true
        }),
        _ => Err("usage: handbook [--gaps | manifest | generate [--ref SHA] [--check]]".into()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(msg) => {
            eprintln!("{msg}");
            ExitCode::FAILURE
        }
    }
}
