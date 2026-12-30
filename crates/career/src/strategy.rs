//! Season planning (`jobs/strategy.py`), shared by the CLI and the web
//! server. Build and render both outputs before touching either file.
use crate::career_ops::{
    company_key, digits_id, plain_spaces, plugin_tutor_knowledge, report_files_utf8,
    report_files_utf8_listed, report_id, report_text, tracker_stages, tracker_stages_utf8,
    ReportFile,
};
use crate::clock::py_now_utc;
use crate::stored::{
    float_repr, get, j_write, pairs, pct, plain_path, py_round, py_text, score_of, text_or, unique,
    J,
};
use crate::when;
use careerbrew_vault::atomic::StoreError;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const COOLDOWN_DAYS: i64 = 365;
pub const TIERS: &[&str] = &["dream", "target", "practice"];
type Pairs = Vec<(Canon, Canon)>;

pub(crate) struct Report {
    pub id: String,
    pub company: String,
    pub key: String,
    pub title: String,
    pub want: Option<f64>,
    pub url: String,
    pub expired: bool,
    pub location: String,
    pub advertised_comp: Option<String>,
}

// The strategy ranks reports on a 100-point scale.
fn report_score(file: &ReportFile) -> Option<Option<f64>> {
    Some(file.score()?.map(|value| py_round(value * 20.0, 1)))
}

pub(crate) fn reports(root: &Path, files: Vec<ReportFile>) -> Option<Vec<Report>> {
    let mut rows = Vec::new();
    for file in files {
        let want = report_score(&file)?;
        let mut url = String::new();
        for line in file.text.lines().take(40) {
            if let Some(value) = line.strip_prefix("**URL:**").filter(|s| !s.is_empty()) {
                url = value.trim().to_owned();
                // Python parses the HTTP port even with no liveness records.
                let http = url.split_once("://").is_some_and(|(scheme, _)| {
                    scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
                });
                if url.is_empty()
                    || url.contains('\t')
                    || (http && !no_host(&url) && url_key(&url).is_none())
                {
                    return None;
                }
            }
        }
        let (location, advertised_comp) = report_summary(&file.text);
        rows.push(Report {
            id: file.id,
            key: company_key(&file.company),
            company: file.company,
            title: file.title,
            want,
            url,
            expired: false,
            location,
            advertised_comp,
        });
    }
    let checks = root.join("career-ops/data/liveness-checks.tsv");
    if checks.try_exists().ok()? {
        let mut verdicts = BTreeMap::new();
        for line in std::fs::read_to_string(checks).ok()?.lines() {
            let line = &plain_spaces(line);
            if !report_text(line) {
                return None;
            }
            if line.trim().is_empty() || line.starts_with("url\t") {
                continue;
            }
            let mut fields = line.split('\t');
            let raw_url = fields.next().unwrap_or_default().trim();
            // A link of another scheme has no key, so its verdict marks nothing.
            let web = raw_url.split_once("://").is_some_and(|(scheme, _)| {
                scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
            });
            if !web || no_host(raw_url) {
                continue;
            }
            let url = url_key(raw_url)?;
            let stamp = fields.next().unwrap_or_default().trim();
            let expired = match fields.next() {
                Some("expired") => true,
                Some("active") => false,
                _ => continue,
            };
            // Career-ops liveness uses a date or whole seconds with an
            // optional numeric offset. Other records do not give a verdict.
            if stamp.starts_with("0000")
                || !matches!(stamp.len(), 10 | 19 | 25)
                || (stamp.len() > 10 && stamp.as_bytes()[10] != b'T')
                || (stamp.len() == 25 && stamp.as_bytes()[22] != b':')
            {
                continue;
            }
            let Ok((date, offset)) = when::parse(stamp) else {
                continue;
            };
            let at = match offset {
                Some(offset) => when::fixed(date, offset),
                None => when::attach(date, when::zone(&crate::clock::zone_name(root)?).ok()?),
            };
            if verdicts.get(&url).is_none_or(|(old, _)| *old <= at) {
                verdicts.insert(url, (at, expired));
            }
        }
        for row in &mut rows {
            row.expired = url_key(&row.url)
                .and_then(|url| verdicts.get(&url))
                .is_some_and(|(_, expired)| *expired);
        }
    }
    Some(rows)
}

/// The Command center shows text fields from the last Machine Summary.
fn report_summary(text: &str) -> (String, Option<String>) {
    let mut location = String::new();
    let mut compensation = None;
    // Python reads the file with universal newlines.
    let text = text.replace("\r\n", "\n");
    if let Some((_, summary)) = text.rsplit_once("\n## Machine Summary\n") {
        if let Some(block) = summary
            .trim_start()
            .strip_prefix("```yaml\n")
            .and_then(|body| {
                body.match_indices("\n```").find_map(|(index, fence)| {
                    let after = &body[index + fence.len()..];
                    (after.is_empty() || after.starts_with('\n')).then(|| &body[..index])
                })
            })
        {
            for line in block.lines() {
                let Some((field, value)) = line.split_once(':') else {
                    continue;
                };
                if !matches!(field, "posting_location" | "advertised_comp") {
                    continue;
                }
                if let Ok(Canon::Str(value)) =
                    careerbrew_vault::json_yaml::yaml_read(value.trim_start())
                {
                    let value = value.trim();
                    if !value.is_empty() {
                        if field == "posting_location" {
                            location = value.to_owned();
                        } else {
                            compensation = Some(value.to_owned());
                        }
                    }
                }
            }
        }
    }
    (location, compensation)
}

/// `jobs.strategy.report_rows()` as (company, want): the scored reports, by
/// report number. None where Python might read a report another way.
pub fn scored_companies(root: &Path) -> Option<Vec<(String, f64)>> {
    let mut rows = reports(root, report_files_utf8(root)?)?;
    rows.sort_by_key(|row| row.id.parse::<u64>().unwrap_or(0));
    Some(
        rows.into_iter()
            .filter_map(|row| row.want.map(|want| (row.company, want)))
            .collect(),
    )
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct PostingUrlKey {
    host: String,
    port: Option<u16>,
    path: String,
    query: Vec<(String, String)>,
}

/// A link with a scheme and no host has no key, so it marks nothing.
fn no_host(url: &str) -> bool {
    let rest = url.split_once("://").map_or("", |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    host.split(':').next().unwrap_or_default().is_empty()
}

fn url_key(url: &str) -> Option<PostingUrlKey> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let rest = rest.split_once('#').map_or(rest, |(location, _)| location);
    let (location, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (authority, path) = location.split_once('/').unwrap_or((location, ""));
    let authority = authority.rsplit('@').next()?;
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, tail) = bracketed.split_once(']')?;
        host.parse::<std::net::Ipv6Addr>().ok()?;
        let port = if tail.is_empty() {
            ""
        } else {
            tail.strip_prefix(':')?
        };
        (host, port)
    } else {
        let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
        if host.is_empty()
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        {
            return None;
        }
        let host = if host.ends_with("..") {
            host
        } else {
            host.strip_suffix('.').unwrap_or(host)
        };
        (host, port)
    };
    let port = if port.is_empty() {
        None
    } else {
        if !port.bytes().all(|digit| digit.is_ascii_digit()) {
            return None;
        }
        Some(port.parse::<u16>().ok()?).filter(|port| *port != 0)
    };
    let decode = |field: &str| {
        percent_encoding::percent_decode_str(&field.replace('+', " "))
            .decode_utf8_lossy()
            .into_owned()
    };
    let mut query = query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            (decode(key), decode(value))
        })
        .filter(|(key, _)| {
            let key = key.to_ascii_lowercase();
            !key.starts_with("utm_")
                && !matches!(
                    key.as_str(),
                    "gh_src"
                        | "fbclid"
                        | "gclid"
                        | "mc_cid"
                        | "mc_eid"
                        | "igshid"
                        | "_hsenc"
                        | "_hsmi"
                        | "trk"
                        | "trackingid"
                        | "msclkid"
                        | "gbraid"
                        | "wbraid"
                        | "yclid"
                        | "ttclid"
                        | "twclid"
                        | "li_fat_id"
                        | "mkt_tok"
                )
        })
        .collect::<Vec<_>>();
    query.sort();
    Some(PostingUrlKey {
        host: host.to_ascii_lowercase(),
        port,
        path: path.strip_suffix('/').unwrap_or(path).to_owned(),
        query,
    })
}

struct Application {
    company: String,
    tier: String,
    stage: String,
    at: String,
    notion: bool,
}

/// The tracker's rows as applications, keyed by company, with the owner's tier.
fn tracker(
    root: &Path,
    reports: &[ReportFile],
    picks: &[(Canon, Canon)],
    apps: &mut Vec<Application>,
    any_name: bool,
) -> Option<()> {
    let stages = if any_name {
        tracker_stages_utf8(root, reports)?
    } else {
        tracker_stages(root, reports)?
    };
    for row in stages {
        apps.push(Application {
            company: company_key(&row.company),
            tier: text_or(picks, &row.report, "")?,
            stage: row.stage,
            at: row.at,
            notion: false,
        });
    }
    Some(())
}

/// One employer's interview results across the dated rows in a report.
/// A rejection before a screen is not an interview, except on import (#835).
#[derive(Default)]
pub struct Interview {
    screened: bool,
    outcome: Option<bool>,
}

impl Interview {
    pub fn record(&mut self, stage: &str, notion: bool) {
        match stage {
            "screen" => self.screened = true,
            "onsite" | "offer" => self.outcome = Some(true),
            "rejected" | "withdrawn" if self.screened || (stage == "rejected" && notion) => {
                self.outcome.get_or_insert(false);
            }
            // Another application at this employer can be for a different role.
            _ => {}
        }
    }

    pub fn result(&self) -> Option<bool> {
        self.outcome
    }
}

#[derive(Default)]
struct History {
    tier: String,
    in_loop: bool,
    interview: Interview,
    used: bool,
}

/// Cooldowns use the last year. Pass rates count each company once across
/// all years, even if a later rejection ended the interview.
fn applications(
    root: &Path,
    vault: &Context,
    reports: &[ReportFile],
    picks: &[(Canon, Canon)],
    now: when::At,
    any_name: bool,
) -> Option<BTreeMap<String, History>> {
    let since = when::iso(&now.checked_sub_signed(chrono::Duration::days(COOLDOWN_DAYS))?);
    let mut apps = Vec::new();
    for row in vault
        .store()
        .read_jsonl(&root.join("jobs/applications.jsonl"), false)
        .ok()?
    {
        let fields = pairs(row)?;
        if !unique(&fields) {
            return None;
        }
        let field = |name| match get(&fields, name)? {
            Canon::Str(s) => Some(s.as_str()),
            _ => None,
        };
        apps.push(Application {
            company: company_key(field("company")?),
            tier: field("tier")?.to_owned(),
            stage: field("stage")?.to_owned(),
            at: match get(&fields, "at") {
                None | Some(Canon::Null) => String::new(),
                Some(Canon::Str(at)) if at.is_ascii() => at.clone(),
                _ => return None,
            },
            notion: field("origin") == Some("notion"),
        });
    }
    tracker(root, reports, picks, &mut apps, any_name)?;
    Some(history(apps, &since))
}

fn history(mut apps: Vec<Application>, since: &str) -> BTreeMap<String, History> {
    apps.sort_by(|a, b| a.at.cmp(&b.at));
    let mut history = BTreeMap::<String, History>::new();
    for application in apps {
        let h = history.entry(application.company).or_default();
        if !application.tier.is_empty() && (application.tier != "history" || h.tier.is_empty()) {
            h.tier = application.tier
        }
        let interview = matches!(application.stage.as_str(), "screen" | "onsite" | "offer");
        let looped = interview || (application.notion && application.stage == "rejected");
        h.interview.record(&application.stage, application.notion);
        if (looped || (application.stage != "applied" && h.in_loop)) && !application.at.is_empty() {
            h.used |= application.at.as_str() >= &since[..since.len().min(application.at.len())];
        }
        h.in_loop = interview;
    }
    history
}

/// Cooldowns for Command center rows, including rows with no assigned tier.
pub(crate) fn spent(rows: &[Pairs], now: when::At) -> Option<BTreeSet<String>> {
    let since = when::iso(&now.checked_sub_signed(chrono::Duration::days(COOLDOWN_DAYS))?);
    let field = |row: &Pairs, name| match get(row, name) {
        None | Some(Canon::Null) => Some(String::new()),
        Some(Canon::Str(text)) => Some(text.clone()),
        _ => None,
    };
    let apps = rows
        .iter()
        .map(|row| {
            Some(Application {
                company: company_key(&field(row, "company")?),
                tier: String::new(),
                stage: field(row, "stage")?,
                at: field(row, "at")?,
                notion: field(row, "origin")? == "notion",
            })
        })
        .collect::<Option<_>>()?;
    Some(
        history(apps, &since)
            .into_iter()
            .filter_map(|(key, h)| h.used.then_some(key))
            .collect(),
    )
}

fn used_this_season(
    root: &Path,
    vault: &Context,
    files: &[ReportFile],
    company: &str,
) -> Option<bool> {
    // A tier affects pass rates only. Check the cooldown before opening chosen.json.
    let history = applications(root, vault, files, &[], py_now_utc(root)?, true)?;
    Some(history.get(&company_key(company)).is_some_and(|h| h.used))
}

fn readiness(root: &Path, vault: &Context, knowledge: &Path, now: when::At) -> Option<f64> {
    let settings = pairs(
        vault
            .store()
            .read_yaml(&root.join("settings.yaml"), Canon::Map(vec![]), false)
            .ok()?,
    )?;
    if !unique(&settings) || knowledge.join("knowledge").exists() {
        return None;
    }
    let level = if let Some(value) = get(&settings, "target_level") {
        py_text(value)?
    } else {
        let team = get(&settings, "selected_team");
        careerbrew_setup::team_settings::layers(vault, team, false)
            .ok()?
            .get("target_level")
            .map_or_else(|| Some("senior".to_owned()), |(value, _)| py_text(value))?
    };
    let generated = vault
        .store()
        .read_yaml(
            &root.join(careerbrew_tutor::engine::gap_items_path()),
            Canon::Map(vec![]),
            false,
        )
        .ok()?;
    let generated = pairs(generated)?;
    match get(&generated, "items") {
        Some(Canon::List(items)) => {
            for item in items {
                let Canon::Map(fields) = item else {
                    return None;
                };
                if !matches!(get(fields, "id"), Some(Canon::Str(_)))
                    || !matches!(get(fields, "topic"), Some(Canon::Str(_)))
                {
                    return None;
                }
            }
        }
        Some(_) => return None,
        None => {}
    }
    let cards = vault
        .store()
        .read_json(&root.join("tutor/cards.json"), Canon::Map(vec![]), false)
        .ok()?;
    let cards = pairs(cards)?;
    if !unique(&cards) {
        return None;
    }
    for attempt in vault
        .store()
        .read_jsonl(&root.join("tutor/attempts.jsonl"), false)
        .ok()?
    {
        let fields = pairs(attempt)?;
        if !unique(&fields)
            || !matches!(get(&fields, "item"), Some(Canon::Str(_)))
            || !(0.0..=1.0).contains(&score_of(get(&fields, "score")?)?.0)
        {
            return None;
        }
    }
    let topics = careerbrew_tutor::engine::target_topics(&level);
    let items = plugin_tutor_knowledge()?;
    let ready =
        careerbrew_tutor::engine::readiness(root, knowledge.parent()?, &items, &[], &topics, now)
            .ok()?;
    (0.0..=1.0).contains(&ready).then_some(ready)
}

struct Entry<'a> {
    report: &'a Report,
    want: f64,
    offer: f64,
    ev: f64,
}

fn obj(fields: Vec<(&str, J)>) -> J {
    J::Map(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}
fn number(n: usize) -> J {
    J::Int(n.to_string())
}
fn string(s: &str) -> J {
    J::Str(s.to_owned())
}

impl<'a> Entry<'a> {
    fn new(report: &'a Report, tier: usize, ready: f64) -> Option<Self> {
        let want = report.want?;
        let offer = py_round([0.15, 0.25, 0.35][tier] * (0.5 + ready), 3);
        Some(Self {
            report,
            want,
            offer,
            ev: py_round(offer * want, 1),
        })
    }
    fn json(&self, chosen: bool) -> J {
        let r = self.report;
        let mut fields = vec![
            ("company", string(&r.company)),
            ("posting_id", string(&r.id)),
            ("title", string(&r.title)),
            ("want", J::Float(self.want)),
            ("skills", J::List(vec![])),
            ("url", string(&r.url)),
            ("expired", J::Bool(r.expired)),
        ];
        if chosen {
            fields.push(("chosen", J::Bool(true)))
        }
        fields.extend([("p_offer", J::Float(self.offer)), ("ev", J::Float(self.ev))]);
        obj(fields)
    }
}

type Groups<'a> = [Vec<Entry<'a>>; 3];

fn groups(rows: &Groups, chosen: bool) -> J {
    obj(TIERS
        .iter()
        .zip(rows)
        .map(|(&tier, entries)| {
            (
                tier,
                J::List(entries.iter().map(|e| e.json(chosen)).collect()),
            )
        })
        .collect())
}

/// `shlex.quote`.
fn shell_quote(word: &str) -> String {
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b);
    if !word.is_empty() && word.bytes().all(safe) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', "'\"'\"'"))
}

fn steps(
    phase: &str,
    percent: &str,
    tiers: &Groups,
    stale: &BTreeSet<&str>,
    reports: &[Report],
) -> Vec<String> {
    let mut out = Vec::new();
    if tiers.iter().all(Vec::is_empty) {
        out.push("First: choose the jobs you want. careerbrew only suggests: `careerbrew jobs choose <report number> dream|target|practice` (or Job hunt in the web app).".into());
    }
    let count = tiers[2]
        .iter()
        .map(|entry| &entry.report.key)
        .collect::<BTreeSet<_>>()
        .len()
        .min(5);
    let noun = if count == 1 { "company" } else { "companies" };
    for (name, step) in [
        ("learn", format!("Learn: close the top skill gaps (the core topics; career-ops upskill names role gaps) with `careerbrew drill` daily until readiness >= 50% (now {percent}).")),
        ("practice", format!("Practice: apply to {count} practice {noun}; track each one in career-ops (its tracker; `careerbrew jobs log` only for a company with no career-ops report).")),
        ("target", "Target: after >= 3 practice loops with pass rate >= 50% and readiness >= 70%, apply to target companies by expected value.".into()),
        ("dream", "Dream: only when readiness >= 80% and target pass rate >= 50%. One loop per company per season; do not spend it early.".into()),
    ] {
        out.push(if name == phase { format!("NOW → {step}") } else { step });
    }
    if !stale.is_empty() {
        let commands = stale
            .iter()
            .map(|id| format!("`careerbrew jobs unchoose {}`", shell_quote(id)))
            .collect::<Vec<_>>()
            .join(", ");
        out.push(format!(
            "Saved choices without a scored report: {}. To remove them, run {commands}.",
            stale.len()
        ));
    }
    let mut counts = BTreeMap::new();
    for r in reports {
        *counts.entry(&r.id).or_insert(0) += 1;
    }
    for r in reports {
        let id = &r.id;
        if let Some(n) = counts.remove(id).filter(|n| *n > 1) {
            out.push(format!("{n} reports share number {id}: `careerbrew jobs choose {id}` refuses it until one of them has a free number."));
        }
    }
    out
}

fn render(
    phase: &str,
    percent: &str,
    generated: &str,
    steps: &[String],
    tiers: &Groups,
    suggested: &Groups,
) -> Option<String> {
    let mut out=format!("# Job-search strategy\n\nPhase now: **{phase}** · readiness {percent} · generated {generated}\n\n## Steps\n");
    for (i, s) in steps.iter().enumerate() {
        out.push_str(&format!("{}. {s}\n", i + 1))
    }
    out.push_str("\n## Skill gaps\n- none\n");
    for (name, rows) in ["Dream", "Target", "Practice"].iter().zip(tiers) {
        out.push_str(&format!("\n## {name} companies (your choice)\n\n| Company | Role | Score x 20 | P(offer) | EV |\n|---|---|---|---|---|\n"));
        if rows.is_empty() {
            out.push_str("| none chosen | | | | |\n")
        }
        let mut order = rows.iter().collect::<Vec<_>>();
        order.sort_by(|a, b| b.ev.total_cmp(&a.ev));
        for row in order {
            let r = row.report;
            let closed = if r.expired { " (posting closed)" } else { "" };
            out.push_str(&format!(
                "| {}{closed} | {} | {} | {} | {} |\n",
                r.company,
                r.title,
                float_repr(row.want)?,
                pct(row.offer)?,
                float_repr(row.ev)?
            ));
        }
    }
    out.push_str("\n## Suggestions (not chosen: choose with `careerbrew jobs choose <report number> <tier>`)\n\n| Suggested tier | Company | Role | Report | Score x 20 |\n|---|---|---|---|---|\n");
    for (tier, entries) in TIERS.iter().zip(suggested) {
        for e in entries {
            let r = e.report;
            out.push_str(&format!(
                "| {tier} | {} | {} | `{}` | {} |\n",
                r.company,
                r.title,
                r.id,
                float_repr(e.want)?
            ));
        }
    }
    Some(out)
}

pub struct Plan {
    stored: Canon,
    markdown: String,
    pub phase: &'static str,
    /// Readiness as `format(x, ".0%")`.
    pub percent: String,
    pub steps: Vec<String>,
    /// The number of chosen jobs in each tier of `TIERS`.
    pub chosen: [usize; 3],
    /// The suggested report ids and their scores in each tier.
    pub suggested: [Vec<(String, f64)>; 3],
    /// The plan as `json.dumps(plan, indent=2)`.
    pub json: String,
    /// `out/strategy.md`.
    pub path: PathBuf,
}

impl Plan {
    pub(crate) fn into_saved_value(self) -> Canon {
        self.stored
    }

    /// Writes both outputs. The caller logs `jobs.strategy`.
    pub fn save(&self, root: &Path, vault: &Context) -> Result<(), StoreError> {
        self.save_plan(root, vault)?;
        Ok(self.save_page(root)?)
    }

    /// The first output, `jobs/strategy.json`.
    pub fn save_plan(&self, root: &Path, vault: &Context) -> Result<(), StoreError> {
        for dir in ["jobs", "out", "tutor"] {
            std::fs::create_dir_all(root.join(dir))?;
        }
        vault
            .store()
            .write_json(&root.join("jobs/strategy.json"), &self.stored)?;
        Ok(())
    }

    /// Save the selection and its new snapshot as a pair.
    pub fn save_with_choice(
        &self,
        root: &Path,
        vault: &Context,
        file: &Path,
        picks: Pairs,
    ) -> Result<(), StoreError> {
        for dir in ["jobs", "out", "tutor"] {
            std::fs::create_dir_all(root.join(dir))?;
        }
        vault.store().write_json_pair(
            (file, &Canon::Map(picks)),
            (&root.join("jobs/strategy.json"), &self.stored),
        )
    }

    /// The second output, `out/strategy.md`.
    pub fn save_page(&self, root: &Path) -> std::io::Result<()> {
        std::fs::write(root.join("out/strategy.md"), &self.markdown)
    }
}

/// The team layers of the saved settings (`team_settings.layers`). None:
/// Python raises on them, or Rust cannot read them or `settings.yaml`. A
/// `settings.yaml` that is not a map is the handler's to refuse.
pub fn team_layers(root: &Path) -> Option<careerbrew_setup::team_settings::Layers> {
    let vault = Context::from_env().ok()?;
    if vault.root != root {
        return None;
    }
    // A missing file reads as null. A file that cannot be read refuses.
    let settings = vault
        .store()
        .read_yaml(&root.join("settings.yaml"), Canon::Null, false)
        .ok()?;
    let selected = match &settings {
        Canon::Map(items) => items
            .iter()
            .find(|(key, _)| matches!(key, Canon::Str(key) if key == "selected_team"))
            .map(|(_, value)| value),
        _ => None,
    };
    careerbrew_setup::team_settings::layers(&vault, selected, false).ok()
}

pub fn team_defaults_present(root: &Path) -> bool {
    let team_plugin = root.join("plugins.lock.json").is_file()
        && careerbrew_setup::plugins::installed_with_check(false).map_or(true, |plugins| {
            plugins
                .iter()
                .any(|p| p.manifest.get("team_settings").is_some())
        });
    team_plugin || team_layers(root).is_none()
}

/// What `jobs choose` does with a report number.
pub enum Choice {
    /// Python's `KeyError`: no report holds the number.
    Unknown(String),
    /// Python's `ValueError`.
    Refused(String),
    /// The picks to save to the path. Nothing is written yet.
    Picked(PathBuf, Pairs),
}

/// `strategy.chosen()`: `store.read_json(path, {}) or {}`, as pairs.
fn saved(root: &Path, vault: &Context) -> Option<(PathBuf, Pairs)> {
    let path = root.join("jobs/chosen.json");
    // `paths.sub` makes the parent folder even for a read.
    std::fs::create_dir_all(path.parent()?).ok()?;
    let value = vault
        .store()
        .read_json(&path, Canon::Map(Vec::new()), true)
        .ok()?;
    let picks = pairs(value)?;
    unique(&picks).then_some((path, picks))
}

/// `career_ops.report_id` of any typed text. None for the digits of another
/// script, which Python's `int` reads.
fn posting_id(value: &str) -> Option<String> {
    if let Some(id) = report_id(value) {
        return Some(id);
    }
    let separator = |c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c);
    let v = value.trim_matches(separator).trim_start_matches('#');
    if v.chars().any(|c| c.is_numeric() && !c.is_ascii()) {
        return None;
    }
    Some(digits_id(v)?.unwrap_or_else(|| v.to_owned()))
}

/// `strategy.choose` up to its write. `posting` is the text the owner gave
/// and `tier` is one of `TIERS`. None: Python must answer.
pub fn choose(root: &Path, vault: &Context, posting: &str, tier: &str) -> Option<Choice> {
    let rid = posting_id(posting)?;
    let (files, unread) = report_files_utf8_listed(root)?;
    // This answer is written down: a file that cannot be read may be a
    // second report with this number.
    let same_number = |path: &&String| {
        let name = path.rsplit('/').next().unwrap_or_default();
        let number = name.split_once('-').map(|(digits, _)| digits);
        number.and_then(|n| digits_id(n).flatten()).as_deref() == Some(rid.as_str())
    };
    if let Some(path) = unread.iter().find(same_number) {
        return Some(Choice::Refused(format!("{path} cannot be read and has report number {rid}, so it cannot name one job; repair or remove that file, then choose again")));
    }
    let matching: Vec<_> = files.iter().filter(|file| file.id == rid).collect();
    let Some(report) = matching.first() else {
        // Python prints `str(KeyError(message))` without its outer quotes.
        let message = format!(
            "unknown career-ops report {posting} (evaluate the job first: `careerbrew ops mode oferta`)"
        );
        return Some(Choice::Unknown(
            crate::py::repr(&message)
                .trim_matches(['\'', '"'])
                .to_owned(),
        ));
    };
    if matching.len() > 1 {
        let names = matching
            .iter()
            .map(|file| file.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Some(Choice::Refused(format!("reports {names} share number {rid}, so it cannot name one job; give one of them a free number, then choose again")));
    }
    if report_score(report)?.is_none() {
        return Some(Choice::Refused(format!("report {rid} has no score yet, so it would never show in a tier; finish its evaluation first (`careerbrew ops mode oferta`)")));
    }
    if used_this_season(root, vault, &files, &report.company)? {
        return Some(Choice::Refused(format!("report {rid}: its company used its interview loop this season (a screen or later in the last {COOLDOWN_DAYS} days), so it would never show in a tier")));
    }
    let (path, mut picks) = saved(root, vault)?;
    let value = Canon::Str(tier.to_owned());
    match picks
        .iter_mut()
        .find(|(key, _)| matches!(key, Canon::Str(k) if *k == rid))
    {
        Some((_, old)) => *old = value,
        None => picks.push((Canon::Str(rid), value)),
    }
    Some(Choice::Picked(path, picks))
}

/// `strategy.unchoose` up to its write.
pub fn unchoose(root: &Path, vault: &Context, posting: &str) -> Option<(PathBuf, Pairs)> {
    let rid = posting_id(posting)?;
    let (path, picks) = saved(root, vault)?;
    let kept = picks
        .into_iter()
        .filter(|(key, _)| !matches!(key, Canon::Str(k) if *k == rid))
        .collect();
    Some((path, kept))
}

/// `strategy.build()` without its writes. `chosen` stands for the saved
/// picks when the caller has not written them yet; its keys must be in the
/// order the store writes them. None: Python must build this plan.
pub fn prepare(
    root: &Path,
    vault: &Context,
    knowledge: &Path,
    files: Vec<ReportFile>,
    chosen: Option<Pairs>,
) -> Option<Plan> {
    let saving_choice = chosen.is_some();
    let picks = match chosen {
        Some(picks) => picks,
        None => pairs(
            vault
                .store()
                .read_json(&root.join("jobs/chosen.json"), Canon::Map(vec![]), false)
                .ok()?,
        )?,
    };
    if !unique(&picks) {
        return None;
    }
    let now = py_now_utc(root)?;
    let history = applications(root, vault, &files, &picks, now, true)?;
    let reports = reports(root, files)?;
    let ready = readiness(root, vault, knowledge, now)?;
    let percent = pct(ready)?;
    let mut rates = Vec::new();
    let mut phase = if ready >= 0.5 { "practice" } else { "learn" };
    for &tier in TIERS.iter().rev() {
        let mut loops: usize = 0;
        let mut passes: usize = 0;
        for passed in history
            .values()
            .filter(|h| h.tier == tier)
            .filter_map(|h| h.interview.result())
        {
            loops += 1;
            passes += usize::from(passed);
        }
        let rate = py_round(passes as f64 / loops.max(1) as f64, 3);
        rates.push((
            tier,
            obj(vec![
                ("loops", number(loops)),
                (
                    "pass_rate",
                    if loops == 0 { J::Null } else { J::Float(rate) },
                ),
            ]),
        ));
        if tier == "practice" && loops >= 3 && rate >= 0.5 && ready >= 0.7 {
            phase = "target"
        }
        if tier == "target" && loops > 0 && rate >= 0.5 && ready >= 0.8 {
            phase = "dream"
        }
    }
    // Duplicate warnings follow filename order. Ranking uses stable numeric order.
    let mut ordered = reports.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|r| (r.id.len(), &r.id));
    let mut used = BTreeSet::new();
    let mut by_id = BTreeMap::new();
    let mut best: Vec<&Report> = Vec::new();
    let mut positions = BTreeMap::new();
    let spent = |r: &Report| history.get(&r.key).is_some_and(|h| h.used);
    for r in ordered.into_iter().filter(|r| r.want.is_some()) {
        by_id.insert(&r.id, r);
        if spent(r) {
            used.insert(&r.company);
            continue;
        }
        if r.expired {
            continue;
        }
        // A better report replaces its company in place, preserving ties.
        let index = *positions.entry(&r.key).or_insert(best.len());
        if index == best.len() {
            best.push(r);
        } else if r.want > best[index].want {
            best[index] = r;
        }
    }
    best.sort_by(|a, b| {
        b.want
            .partial_cmp(&a.want)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let dream = (best.len() as f64 * 0.2).round().max(1.0) as usize;
    let target = dream + (best.len() as f64 * 0.4).round() as usize;
    let mut suggested: Groups = Default::default();
    for (i, r) in best.into_iter().enumerate() {
        let t = usize::from(i >= dream) + usize::from(i >= target);
        suggested[t].push(Entry::new(r, t, ready)?);
    }
    let mut tiers: Groups = Default::default();
    let mut stale = BTreeSet::new();
    for (id, tier) in &picks {
        let (Canon::Str(id), Canon::Str(tier)) = (id, tier) else {
            return None;
        };
        let t = TIERS.iter().position(|&s| s == tier)?;
        if let Some(r) = by_id.get(id) {
            if !spent(r) {
                tiers[t].push(Entry::new(r, t, ready)?)
            }
        } else {
            stale.insert(id.as_str());
        }
    }
    let steps = steps(phase, &percent, &tiers, &stale, &reports);
    let generated = when::iso_seconds(&now);
    let plan = obj(vec![
        ("generated_at", string(&generated)),
        ("phase", string(phase)),
        ("readiness", J::Float(ready)),
        (
            "gates",
            obj(vec![
                ("practice", J::Float(0.5)),
                ("target", J::Float(0.7)),
                ("dream", J::Float(0.8)),
                ("pass_rate", J::Float(0.5)),
                ("min_practice_loops", number(3)),
            ]),
        ),
        ("pass_rates", obj(rates)),
        ("tiers", groups(&tiers, true)),
        ("suggested", groups(&suggested, false)),
        ("chosen", number(tiers.iter().map(Vec::len).sum())),
        ("stale", number(stale.len())),
        ("skill_gaps", J::List(vec![])),
        (
            "used_this_season",
            J::List(used.into_iter().map(|s| string(s)).collect()),
        ),
        ("steps", J::List(steps.iter().map(|s| string(s)).collect())),
    ]);
    let mut json = String::new();
    j_write(&plan, 0, &mut json)?;
    // stdout preserves insertion order. The vault sorts storage keys.
    let stored = careerbrew_vault::json_yaml::json_read(&json).ok()?;
    let markdown = render(phase, &percent, &generated, &steps, &tiers, &suggested)?;
    let path = root.join("out/strategy.md");
    let snapshot = root.join("jobs/strategy.json");
    if !plain_path(root.to_str()?) {
        return None;
    }
    for file in [&path, &snapshot] {
        if file.is_symlink() {
            return None;
        }
        if file.try_exists().ok()? {
            let metadata = file.metadata().ok()?;
            // A directory at the generated page blocks only save_page.
            // The web caller can still save both records and report that failure.
            let blocked_page = saving_choice && file == &path && metadata.is_dir();
            if !blocked_page && (!metadata.is_file() || metadata.permissions().readonly()) {
                return None;
            }
        }
        let dir = file.parent()?;
        if dir.is_symlink()
            || (dir.try_exists().ok()?
                && (!dir.is_dir() || dir.metadata().ok()?.permissions().readonly()))
        {
            return None;
        }
    }
    let ids = |rows: &[Entry]| {
        rows.iter()
            .map(|e| (e.report.id.clone(), e.want))
            .collect::<Vec<_>>()
    };
    Some(Plan {
        stored,
        markdown,
        phase,
        percent,
        steps,
        chosen: [tiers[0].len(), tiers[1].len(), tiers[2].len()],
        suggested: [ids(&suggested[0]), ids(&suggested[1]), ids(&suggested[2])],
        json,
        path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::career_ops::report_files;

    #[test]
    fn a_report_gives_its_number_company_role_link_and_score() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/career-ops");
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("career-ops/reports");
        std::fs::create_dir_all(&folder).unwrap();
        for entry in std::fs::read_dir(fixture.join("reports")).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), folder.join(entry.file_name())).unwrap();
        }
        // No number, then no company: neither is a report.
        std::fs::write(folder.join("notes.md"), "# Evaluation: A — B\n").unwrap();
        std::fs::write(folder.join("004-x.md"), "**Score:** N/A\n").unwrap();
        let rows = reports(root.path(), report_files(root.path()).unwrap()).unwrap();
        let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["1", "2", "3"]);
        let first = &rows[0];
        assert_eq!(first.company, "Example Shop");
        assert_eq!(first.title, "Staff Engineer");
        assert_eq!(
            first.url,
            "https://jobs.example.com/example-shop/staff-engineer"
        );
        assert_eq!(first.want, Some(92.0));
    }
}
