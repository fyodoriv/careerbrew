//! Count identified edits without logging records or creating keys.
//! One invocation owns the shared locks, input signatures and message index.
use careerbrew_day::{difflib, parse_iso, pm_learn, strip, truthy, Stamp};
use careerbrew_setup::{plugins, value::from_canon};
use careerbrew_vault::{canon::Canon, keyfile, store::Store, synthetic::key_for_data};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, Timelike};
use chrono_tz::Tz;
use regex::Regex;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    io::{self, IsTerminal},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::LazyLock,
    time::{Duration, Instant},
};

const EVENTS: &str = "work/feed/events.jsonl";
const ORIGINALS: &str = "work/feed/originals.jsonl";
const DENIED: &str = "PM coverage audit requires an owner terminal or business-read policy";
static RECEIPT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^slack:[CDG][A-Z0-9]+:[0-9]+\.[0-9]+$").unwrap());

fn owner_terminal() -> bool {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return false;
    }
    let Ok(tty) = File::open("/dev/tty") else {
        return false;
    };
    // SAFETY: the descriptor is borrowed from a live file. Neither call takes ownership.
    unsafe { libc::tcgetpgrp(tty.as_raw_fd()) == libc::getpgrp() }
}

struct Inputs<'a> {
    root: &'a Path,
    store: Store<'a>,
}

impl Inputs<'_> {
    fn json(&self, relative: &str, default: Canon) -> Option<Value> {
        Some(from_canon(
            &self
                .store
                .read_json(&self.root.join(relative), default, false)
                .ok()?,
        ))
    }
    fn yaml(&self, relative: &Path) -> Option<Value> {
        Some(from_canon(
            &self
                .store
                .read_yaml(&self.root.join(relative), Canon::Map(vec![]), false)
                .ok()?,
        ))
    }
    fn rows(&self, relative: &str) -> Option<Vec<Value>> {
        self.store
            .read_jsonl(&self.root.join(relative), false)
            .ok()?
            .iter()
            .map(|raw| {
                let row = from_canon(raw);
                row.is_object().then_some(row)
            })
            .collect()
    }

    // The ordinary installed-plugin loader may create directories or keys.
    // Read existing manifests only, with the same validation and policy merge.
    fn authorized(&self) -> Option<bool> {
        let lock = self.json(
            "plugins.lock.json",
            Canon::Map(vec![(Canon::Str("plugins".into()), Canon::Map(vec![]))]),
        )?;
        let mut manifests = Vec::new();
        for (name, entry) in lock["plugins"].as_object()? {
            if !entry.is_object()
                || name.is_empty()
                || name == "."
                || name == ".."
                || name.contains('/')
            {
                return None;
            }
            let folder = Path::new("plugins").join(name);
            let manifest = self.yaml(&folder.join(plugins::MANIFEST))?;
            plugins::validate_manifest(&manifest, &self.root.join(&folder)).ok()?;
            manifests.push(manifest);
        }
        Some(plugins::merge_policy(&manifests, &BTreeMap::new())["agent_may_read_business"] == true)
    }
}

struct Feed {
    zone: Tz,
    target: String,
    events: Vec<Value>,
    originals: BTreeMap<String, Value>,
}

fn string(value: &Value) -> Option<&str> {
    if truthy(Some(value)) {
        value.as_str().map(strip)
    } else {
        Some("")
    }
}

impl Feed {
    fn read(input: &Inputs<'_>) -> Option<Self> {
        let cfg = input.yaml(Path::new("settings.yaml"))?;
        cfg.as_object()?;
        let zone = if truthy(cfg.get("timezone")) {
            cfg["timezone"].as_str()?.parse().ok()?
        } else {
            careerbrew_memory::memory_sync::system_zone()
        };
        let mut originals = BTreeMap::new();
        for row in input.rows(ORIGINALS)? {
            originals.insert(row["id"].as_str()?.to_owned(), row);
        }
        Some(Self {
            zone,
            target: string(&cfg["pm_slack"])?.into(),
            events: input.rows(EVENTS)?,
            originals,
        })
    }

    fn matches_target(&self, event: &Value, original: &Value) -> bool {
        if let Some(name) = self.target.strip_prefix('#') {
            let mapper = icu_casemap::CaseMapper::new();
            return mapper.fold_string(event["channel"].as_str().unwrap_or_default())
                == mapper.fold_string(name);
        }
        let channel = &original["original"]["channel"];
        channel["is_im"] == true
            && channel.get("is_mpim").is_none_or(|v| v == false)
            && channel["name"] == self.target
    }

    fn sent(&self, input: &Inputs<'_>, day: &str, shown: &str) -> Option<String> {
        let saved = input
            .store
            .read_text(&input.root.join(pm_learn::sent_relative(day)), None, false)
            .ok()?
            .unwrap_or_default();
        let saved = strip(&saved);
        let receipt = input.json(&pm_learn::receipt_relative(day), Canon::Null)?;
        let id = if receipt.is_null() {
            if !saved.is_empty() || self.target.is_empty() {
                return Some(String::new());
            }
            None
        } else {
            let valid = receipt
                .as_object()
                .filter(|o| o.len() == 1)
                .and_then(|o| o.get("id")?.as_str())
                .filter(|s| RECEIPT.is_match(s));
            if saved.is_empty() || valid.is_none() {
                return Some(String::new());
            }
            valid
        };
        let mut matches = BTreeSet::new();
        for e in &self.events {
            let Some(ident) = e["id"].as_str().filter(|s| RECEIPT.is_match(s)) else {
                continue;
            };
            if e["source"] != "slack" || e["actor"] != "me" || truthy(e.get("personal")) {
                continue;
            }
            let Some(at) = e["at"].as_str().and_then(event_time) else {
                continue;
            };
            if at.with_timezone(&self.zone).date_naive().to_string() != day {
                continue;
            }
            let Some(original) = self.originals.get(ident) else {
                continue;
            };
            if let Some(expected) = id {
                if ident != expected {
                    continue;
                }
            } else if !self.matches_target(e, original) {
                continue;
            }
            if let Some(body) = original["text"]
                .as_str()
                .map(strip)
                .filter(|s| !s.is_empty())
            {
                if id.is_some() || difflib::ratio(body, shown) >= pm_learn::SENT_LIKE {
                    matches.insert((ident, body));
                }
            }
        }
        Some(match matches.len() {
            1 => matches.first()?.1.to_owned(),
            0 if id.is_some() => saved.to_owned(),
            _ => String::new(),
        })
    }
}

fn event_time(raw: &str) -> Option<DateTime<FixedOffset>> {
    // Retained events can also use a space, or the compact ISO representation.
    let at = match parse_iso(raw) {
        Some(Stamp::Aware(at)) => at,
        Some(Stamp::Naive(_)) => return None,
        None => {
            let text = raw
                .strip_suffix('Z')
                .map(|s| format!("{s}+0000"))
                .unwrap_or_else(|| raw.to_owned());
            [
                "%Y-%m-%d %H:%M:%S%.f%z",
                "%Y-%m-%d %H:%M%z",
                "%Y%m%dT%H%M%S%.f%z",
            ]
            .iter()
            .find_map(|fmt| DateTime::parse_from_str(&text, fmt).ok())?
        }
    };
    // Chrono represents leap seconds with an extra billion nanoseconds.
    (at.nanosecond() < 1_000_000_000 && (1..=9999).contains(&at.year())).then_some(at)
}

type Signature = (u64, u64, i64, i64);
fn signatures(paths: &[PathBuf]) -> Option<Vec<Option<Signature>>> {
    paths
        .iter()
        .map(|p| match fs::metadata(p) {
            Ok(m) => Some(Some((m.ino(), m.len(), m.mtime(), m.mtime_nsec()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Some(None),
            Err(_) => None,
        })
        .collect()
}

fn stable_read<T>(root: &Path, days: &[String], read: impl FnOnce() -> Option<T>) -> Option<T> {
    let mut paths = vec![
        root.join("work/feed/.lock"),
        root.join("day/.pm-edits.jsonl.lock"),
    ];
    paths.extend(
        days.iter()
            .map(|d| root.join(format!("day/.pm-sent-{d}.lock"))),
    );
    let lock_count = paths.len();
    paths.extend(["settings.yaml", pm_learn::HISTORY, EVENTS, ORIGINALS].map(|s| root.join(s)));
    for day in days {
        paths.extend(
            [
                pm_learn::shown_relative(day),
                pm_learn::sent_relative(day),
                pm_learn::receipt_relative(day),
            ]
            .map(|s| root.join(s)),
        );
    }
    let before = signatures(&paths)?;
    let mut guards = Vec::new();
    // Share one wait budget across the feed, edits and all requested days.
    let deadline = Instant::now() + Duration::from_millis(250);
    for path in &paths[..lock_count] {
        match File::open(path) {
            Ok(file) => {
                loop {
                    match file.try_lock_shared() {
                        Ok(()) => break,
                        Err(fs::TryLockError::WouldBlock) => {
                            let remaining = deadline.checked_duration_since(Instant::now())?;
                            std::thread::sleep(remaining.min(Duration::from_millis(5)));
                        }
                        Err(_) => return None,
                    }
                }
                guards.push(file);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(_) => return None,
        }
    }
    let result = read()?;
    (before == signatures(&paths)?).then_some(result)
}

fn counts(input: &Inputs<'_>, days: &[String]) -> Option<Value> {
    let feed = Feed::read(input)?;
    let history = input.rows(pm_learn::HISTORY)?;
    let mut by_day: BTreeMap<&str, Vec<Option<&str>>> = BTreeMap::new();
    for row in &history {
        if row["from"] == "sent" {
            by_day
                .entry(row["day"].as_str()?)
                .or_default()
                .push(row["body"].as_str().map(strip));
        }
    }
    let (mut no_draft, mut unidentified, mut unchanged) = (0, 0, 0);
    let (mut missing, mut stale, mut elsewhere, mut duplicates) = (0, 0, 0, 0);
    let (mut eligible, mut covered) = (0, 0);
    for day in days {
        let draft = input.json(&pm_learn::shown_relative(day), Canon::Map(vec![]))?;
        let shown = string(draft.as_object()?.get("shown").unwrap_or(&Value::Null))?;
        if shown.is_empty() {
            no_draft += 1;
            continue;
        }
        let sent = feed.sent(input, day, shown)?;
        if sent.is_empty() {
            unidentified += 1;
            continue;
        }
        if sent == shown {
            unchanged += 1;
            continue;
        }
        eligible += 1;
        let expected = Some(sent.as_str());
        if let Some(rows) = by_day.get(day.as_str()) {
            duplicates += i32::from(rows.len() > 1);
            if rows.last() == Some(&expected) {
                covered += 1;
            } else {
                stale += 1;
            }
        } else if by_day.values().any(|rows| rows.contains(&expected)) {
            elsewhere += 1;
        } else {
            missing += 1;
        }
    }
    Some(json!({
        "status":if eligible>0 {"ok"} else {"insufficient_data"},
        "covered":covered,"eligible":eligible,
        "rate":(eligible>0).then(||f64::from(covered)/f64::from(eligible)),
        "excluded":{"no_shown_draft":no_draft,"unidentified_source":unidentified,"unchanged":unchanged},
        "defects":{"missing_history":missing,"stale_history":stale,"wrong_day_history":elsewhere,"duplicate_days":duplicates}
    }))
}

enum Report {
    Denied,
    Counts(Value),
}

fn audit(input: &Inputs<'_>, days: &[String], owner: bool) -> Option<Report> {
    if !owner && !input.authorized()? {
        return Some(Report::Denied);
    }
    stable_read(input.root, days, || counts(input, days)).map(Report::Counts)
}

fn run(days: &[String]) -> Option<Report> {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| keyfile::current_user().map(|(_, h)| h))?;
    let root = match env::var_os("CAREERBREW_HOME") {
        Some(path) if path.to_string_lossy().trim().is_empty() => return None,
        Some(path) => careerbrew_setup::expand_user(Path::new(&path), &home),
        None => Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()?
            .parent()?
            .join("private"),
    };
    let key = keyfile::key_path(env::var("CAREERBREW_KEY_FILE").ok().as_deref(), &home).ok()?;
    let keys = |_| key_for_data(&root, &key, false);
    let store = Store::new(
        &root,
        env::var("CAREERBREW_ENCRYPT").as_deref() != Ok("off"),
        &keys,
    );
    audit(&Inputs { root: &root, store }, days, owner_terminal())
}

fn parse_day(arg: &str) -> Option<NaiveDate> {
    let day = ["%Y-%m-%d", "%Y%m%d", "%G-W%V-%u", "%GW%V%u"]
        .iter()
        .find_map(|fmt| {
            NaiveDate::parse_from_str(arg, fmt)
                .ok()
                .filter(|d| d.format(fmt).to_string() == arg)
        })?;
    (1..=9999).contains(&day.year()).then_some(day)
}

fn window(args: &[String]) -> Option<Vec<String>> {
    let (mut start, mut end, mut json) = (None, None, false);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == "--json" {
            json = true;
            continue;
        }
        let (name, value) = match arg.split_once('=') {
            Some(pair) => pair,
            None => (arg.as_str(), it.next()?.as_str()),
        };
        match name {
            "--from" => start = Some(parse_day(value)?),
            "--to" => end = Some(parse_day(value)?),
            _ => return None,
        }
    }
    let start = start?;
    let span = (end? - start).num_days() + 1;
    if !json || !(1..=366).contains(&span) {
        return None;
    }
    Some(
        start
            .iter_days()
            .take(span as usize)
            .map(|d| d.to_string())
            .collect(),
    )
}

fn main() -> ExitCode {
    const USAGE: &str = "Usage: pm-sent-coverage --from YYYY-MM-DD --to YYYY-MM-DD --json";
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}\nReport aggregate coverage of sent PM edits from local records.");
        return ExitCode::SUCCESS;
    }
    let Some(days) = window(&args) else {
        eprintln!("{USAGE}\nuse an inclusive date window of 1 to 366 days");
        return ExitCode::from(2);
    };
    match run(&days) {
        Some(Report::Denied) => {
            eprintln!("{DENIED}");
            ExitCode::from(2)
        }
        Some(Report::Counts(report)) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        None => {
            println!(r#"{{"status":"incomplete"}}"#);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_after_read_discard_the_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let day = "2026-11-01";
        let path = root.join(pm_learn::shown_relative(day));
        fs::create_dir(root.join("day")).unwrap();
        fs::write(&path, r#"{"shown":"first"}"#).unwrap();
        let input = Inputs {
            root,
            store: Store::new(root, true, &|_| panic!("unexpected key read")),
        };
        let days = [day.to_owned()];
        let result = stable_read(root, &days, || {
            let report = counts(&input, &days)?;
            fs::write(&path, r#"{"shown":"concurrent replacement"}"#).unwrap();
            Some(report)
        });
        assert!(result.is_none());
    }

    #[test]
    fn no_authorization_stops_before_business_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::write(root.join("settings.yaml"), careerbrew_vault::MAGIC).unwrap();
        let input = Inputs {
            root,
            store: Store::new(root, true, &|_| panic!("unauthorized key access")),
        };
        assert!(matches!(
            audit(&input, &["2026-11-01".into()], false),
            Some(Report::Denied)
        ));
    }

    #[test]
    fn inclusive_day_limit_and_required_arguments() {
        let args = |end: &str| ["--from", "2026-01-01", "--to", end, "--json"].map(str::to_owned);
        assert_eq!(window(&args("2027-01-01")).unwrap().len(), 366);
        for invalid in ["2027-01-02", "2025-12-31", "2026-02-29", "0000-01-01"] {
            assert!(window(&args(invalid)).is_none());
        }
        assert!(window(&args("2026-01-02")[..4]).is_none());
        assert_eq!(window(&args("20260102")).unwrap().len(), 2);
    }
}
