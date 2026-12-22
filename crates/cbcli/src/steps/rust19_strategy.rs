//! Season planning. Build and render both outputs before touching either file.
use super::*;
use crate::steps::rust28f::{company_key, py_round, tracker_paths};
use careerbrew_career::when;
use careerbrew_vault::{atomic::StoreError, transfer::Context};
use std::collections::{BTreeMap, BTreeSet};

struct Report {
    id: String,
    company: String,
    key: String,
    title: String,
    want: Option<f64>,
    url: String,
    expired: bool,
}

fn key(name: &str) -> Option<String> {
    (name.is_ascii() && !name.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c)))
        .then(|| company_key(name))
}

// career_ops._score. Reject non-ASCII numerals we cannot classify.
fn score(text: &str) -> Option<Option<f64>> {
    let text: String = text
        .replace("**", "")
        .chars()
        .map(|c| match c {
            '０'..='９' => (b'0' + (c as u32 - '０' as u32) as u8) as char,
            '．' | ',' | '，' => '.',
            _ => c,
        })
        .collect();
    let Some((number, rest)) = text.trim().split_once('/') else {
        return Some(None);
    };
    let number = number.trim_end();
    let Some(rest) = rest.trim_start().strip_prefix('5') else {
        return Some(None);
    };
    if !number.is_ascii() || rest.chars().any(|c| !c.is_ascii() && c.is_numeric()) {
        return None;
    }
    if rest
        .strip_prefix('.')
        .unwrap_or(rest)
        .starts_with(|c: char| c.is_ascii_digit())
        || !number
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Some(None);
    }
    Some(
        number
            .parse::<f64>()
            .ok()
            .filter(|v| *v <= 5.0)
            .map(|v| py_round(v * 20.0, 1)),
    )
}

// Both choice and ranking use the last score field in the report header.
pub(super) fn report_score(file: &ReportFile) -> Option<Option<f64>> {
    match file
        .text
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("**Score:**").filter(|s| !s.is_empty()))
    {
        Some(value) => score(value),
        None => Some(None),
    }
}

fn reports(ctx: &Ctx, files: Vec<ReportFile>) -> Option<Vec<Report>> {
    let mut rows = Vec::new();
    for file in files {
        let want = report_score(&file)?;
        let mut url = String::new();
        for line in file.text.lines().take(40) {
            if let Some(value) = line.strip_prefix("**URL:**").filter(|s| !s.is_empty()) {
                url = value.trim().to_owned();
                // Python parses the port even with no liveness records.
                let authority = url
                    .split_once("://")
                    .map(|(_, tail)| tail.split(['/', '?', '#']).next().unwrap_or(""));
                if url.is_empty()
                    || url.contains(['[', ']', '\t'])
                    || authority.is_some_and(|host| !host.is_ascii() || host.contains(':'))
                {
                    return None;
                }
            }
        }
        rows.push(Report {
            id: file.id,
            key: key(&file.company)?,
            company: file.company,
            title: file.title,
            want,
            url,
            expired: false,
        });
    }
    let checks = ctx.root.join("career-ops/data/liveness-checks.tsv");
    if checks.try_exists().ok()? {
        // Limit native comparisons to plain URLs and one verdict per key.
        let mut expired = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for line in std::fs::read_to_string(checks).ok()?.lines() {
            if !report_text(line) {
                return None;
            }
            if line.is_empty() || line.starts_with("url\t") {
                continue;
            }
            let mut fields = line.split('\t');
            let url = url_key(fields.next()?.trim())?;
            let stamp = fields.next()?;
            when::date(stamp).ok()?;
            if stamp.starts_with("0000") || !seen.insert(url.clone()) {
                return None;
            }
            match fields.next()? {
                "expired" => {
                    expired.insert(url);
                }
                "active" => {}
                _ => return None,
            }
        }
        for row in &mut rows {
            row.expired = !row.url.is_empty() && expired.contains(&url_key(&row.url)?);
        }
    }
    Some(rows)
}

fn url_key(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        || host.ends_with('.')
        || path.contains(['?', '#'])
    {
        return None;
    }
    Some(format!(
        "{}/{}",
        host.to_ascii_lowercase(),
        path.strip_suffix('/').unwrap_or(path)
    ))
}

struct Application {
    company: String,
    tier: String,
    stage: String,
    at: String,
    notion: bool,
}

fn stage(status: &str) -> Option<&'static str> {
    match status
        .replace('*', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
        .as_str()
    {
        "applied" | "sent" | "aplicado" | "aplicada" | "enviada" => Some("applied"),
        "responded" | "assessment" | "respondido" | "respondida" | "contestada" | "screening"
        | "online assessment" | "online screening" => Some("screen"),
        "interview" | "entrevista" => Some("onsite"),
        "offer" | "hired" | "oferta" | "accepted" | "accept" | "contratado" | "contratada" => {
            Some("offer")
        }
        "rejected" | "rechazado" | "rechazada" => Some("rejected"),
        "discarded" | "descartado" | "descartada" | "lapsed" => Some("withdrawn"),
        _ => None,
    }
}

fn link_id(link: &str) -> Option<String> {
    for (i, _) in link.char_indices() {
        for (prefix, end) in [("[#", ']'), ("[", ']'), ("reports/", '-')] {
            if let Some((digits, _)) = link[i..]
                .strip_prefix(prefix)
                .and_then(|s| s.split_once(end))
            {
                if let Some(id) = digits_id(digits)? {
                    return Some(id);
                }
            }
        }
    }
    Some(String::new())
}

/// Join status-log.tsv transitions to tracker rows before appending the
/// current stage. A report link takes precedence over the tracker company.
fn tracker(
    ctx: &Ctx,
    reports: &[ReportFile],
    picks: &[(Canon, Canon)],
    apps: &mut Vec<Application>,
) -> Option<()> {
    let Some(path) = tracker_paths(ctx).into_iter().find(|p| p.is_file()) else {
        return Some(());
    };
    let ledger = path.with_file_name("status-log.tsv");
    let mut history = BTreeMap::<String, Vec<_>>::new();
    if ledger.is_file() {
        let text = std::fs::read_to_string(ledger).ok()?;
        if !text.is_ascii() || !report_text(&text) {
            return None;
        }
        for line in text.lines() {
            let cols: Vec<_> = line.split('\t').collect();
            if cols.len() >= 4 {
                if let Some(id) = digits_id(cols[0].trim())? {
                    history.entry(id).or_default().push((
                        cols[1].trim().to_owned(),
                        stage(cols[2]),
                        stage(cols[3]),
                    ));
                }
            }
        }
    }
    let text = std::fs::read_to_string(path).ok()?;
    if !text.is_ascii() || !report_text(&text) {
        return None;
    }
    let mut header = BTreeMap::new();
    for line in text.lines().map(str::trim).filter(|s| s.starts_with('|')) {
        let cells: Vec<_> = line.trim_matches('|').split('|').map(str::trim).collect();
        if header.is_empty() {
            for (i, cell) in cells.iter().enumerate() {
                let mut name = cell.to_ascii_lowercase();
                if name == "#" {
                    name = "num".into()
                }
                if [
                    "num", "date", "company", "role", "score", "status", "report", "notes",
                ]
                .contains(&name.as_str())
                {
                    header.insert(name, i);
                }
            }
            continue;
        }
        let col = |name: &str| {
            header
                .get(name)
                .and_then(|&i| cells.get(i))
                .copied()
                .unwrap_or("")
        };
        let Some(num) = digits_id(col("num").trim_start_matches('#'))? else {
            continue;
        };
        let Some(now) = stage(col("status")) else {
            continue;
        };
        let events = history.entry(num.clone()).or_default();
        events.sort_by(|a, b| a.0.cmp(&b.0));
        if now == "withdrawn"
            && !events.is_empty()
            && !events.iter().any(|(_, from, to)| {
                [from, to]
                    .into_iter()
                    .any(|s| s.is_some_and(|s| s != "withdrawn"))
            })
        {
            continue;
        }
        let id = link_id(col("report"))?;
        let company = match reports.iter().rev().find(|r| r.id == id) {
            Some(r) => key(&r.company)?,
            None if matches!(col("company"), "" | "?") => format!("? #{num}"),
            None => key(col("company"))?,
        };
        let tier = text_or(picks, &id, "")?;
        let mut push = |stage: &str, at: &str| {
            apps.push(Application {
                company: company.clone(),
                tier: tier.clone(),
                stage: stage.into(),
                at: at.into(),
                notion: false,
            })
        };
        let mut last = None;
        let mut date = col("date");
        for (at, _, to) in events.iter() {
            date = date.max(at);
            if let Some(s) = to {
                push(s, at);
                last = *to
            }
        }
        if last != Some(now) {
            push(now, date)
        }
    }
    Some(())
}

#[derive(Default)]
struct History {
    tier: String,
    in_loop: bool,
    looped: bool,
    passed: bool,
    used: bool,
}

/// Cooldowns use the last year. Pass rates count each company once across
/// all years, even if a later rejection ended the interview.
fn applications(
    ctx: &Ctx,
    io: &Io,
    reports: &[ReportFile],
    picks: &[(Canon, Canon)],
    now: when::At,
) -> Option<BTreeMap<String, History>> {
    let since = when::iso(&now.checked_sub_signed(chrono::Duration::days(COOLDOWN_DAYS))?);
    let mut apps = Vec::new();
    for row in io
        .store()
        .read_jsonl(&ctx.root.join("jobs/applications.jsonl"), false)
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
            company: key(field("company")?)?,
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
    tracker(ctx, reports, picks, &mut apps)?;
    apps.sort_by(|a, b| a.at.cmp(&b.at));
    let mut history = BTreeMap::<String, History>::new();
    for application in apps {
        let h = history.entry(application.company).or_default();
        if !application.tier.is_empty() && (application.tier != "history" || h.tier.is_empty()) {
            h.tier = application.tier
        }
        let interview = matches!(application.stage.as_str(), "screen" | "onsite" | "offer");
        let looped = interview || (application.notion && application.stage == "rejected");
        h.looped |= looped;
        h.passed |= matches!(application.stage.as_str(), "onsite" | "offer");
        if (looped || (application.stage != "applied" && h.in_loop)) && !application.at.is_empty() {
            h.used |= application.at.as_str() >= &since[..since.len().min(application.at.len())];
        }
        h.in_loop = interview;
    }
    Some(history)
}

pub(super) fn used_this_season(
    ctx: &Ctx,
    io: &Io,
    files: &[ReportFile],
    company: &str,
) -> Option<bool> {
    // A tier affects pass rates only. Check the cooldown before opening chosen.json.
    let history = applications(ctx, io, files, &[], py_now_utc(ctx)?)?;
    Some(history.get(&key(company)?).is_some_and(|h| h.used))
}

fn readiness(ctx: &Ctx, io: &Io, now: when::At) -> Option<f64> {
    let settings = pairs(
        io.store()
            .read_yaml(&ctx.root.join("settings.yaml"), Canon::Map(vec![]), false)
            .ok()?,
    )?;
    let level = ascii_fold(&text_or(&settings, "target_level", "senior")?)?;
    if !unique(&settings)
        || ctx.team_defaults_present()
        || get(&settings, "selected_team").is_some()
        || knowledge().join("knowledge").exists()
        || ctx.root.join("tutor/gap-items.yaml").try_exists().ok()?
        || level.replace(['-', '_'], " ").split_whitespace().any(|w| {
            matches!(
                w,
                "staff" | "staff+" | "principal" | "distinguished" | "fellow"
            )
        })
    {
        return None;
    }
    let cards = io
        .store()
        .read_json(
            &ctx.root.join("tutor/cards.json"),
            Canon::Map(vec![]),
            false,
        )
        .ok()?;
    let cards = pairs(cards)?;
    if !unique(&cards) {
        return None;
    }
    for attempt in io
        .store()
        .read_jsonl(&ctx.root.join("tutor/attempts.jsonl"), false)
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
    let topics = ["data structures", "system design", "behavioral"].map(String::from);
    let plugins = careerbrew_setup::redaction::installed()?;
    let items = careerbrew_setup::redaction::plugin_resources(&plugins, "knowledge")?;
    let ready = careerbrew_tutor::engine::readiness(
        &ctx.root,
        knowledge().parent()?,
        &items,
        &[],
        &topics,
        now,
    )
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
    for (name, step) in [
        ("learn", format!("Learn: close the top skill gaps (the core topics; career-ops upskill names role gaps) with `careerbrew drill` daily until readiness >= 50% (now {percent}).")),
        ("practice", format!("Practice: apply to {} practice companies; track each one in career-ops (its tracker; `careerbrew jobs log` only for a company with no career-ops report).", tiers[2].len().min(5))),
        ("target", "Target: after >= 3 practice loops with pass rate >= 50% and readiness >= 70%, apply to target companies by expected value.".into()),
        ("dream", "Dream: only when readiness >= 80% and target pass rate >= 50%. One loop per company per season; do not spend it early.".into()),
    ] {
        out.push(if name == phase { format!("NOW → {step}") } else { step });
    }
    if !stale.is_empty() {
        let commands = stale
            .iter()
            .map(|id| format!("`careerbrew jobs unchoose {id}`"))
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

fn summary(
    phase: &str,
    percent: &str,
    steps: &[String],
    tiers: &Groups,
    suggested: &Groups,
    path: &str,
    terms: &[String],
) -> Option<String> {
    // One `say` per text, redacted here: the plan is saved before it prints.
    let say = |text: &str| say_text(text, terms);
    let mut out = say(&format!("phase: {phase}  readiness: {percent}"));
    for s in steps {
        out.push_str(&say(&format!("- {s}")))
    }
    out.push_str(&say(&format!(
        "tiers: dream={}, target={}, practice={}",
        tiers[0].len(),
        tiers[1].len(),
        tiers[2].len()
    )));
    if suggested.iter().any(|rows| !rows.is_empty()) {
        out.push_str(&say(
            "suggestions (choose with `careerbrew jobs choose <report number> <tier>`):",
        ));
        for (tier, rows) in TIERS.iter().zip(suggested) {
            if rows.is_empty() {
                continue;
            }
            let mut names = Vec::new();
            for e in rows.iter().take(5) {
                names.push(format!("{} (Want {})", e.report.id, float_repr(e.want)?))
            }
            if rows.len() > 5 {
                names.push(format!("+{} more", rows.len() - 5))
            }
            out.push_str(&say(&format!("  {tier}: {}", names.join(", "))));
        }
    }
    out.push_str(&say(&format!("full plan: {path}")));
    Some(out)
}

pub(super) fn run(args: &Parsed, ctx: &Ctx, io: &Io, terms: &[String]) -> Option<Outcome> {
    let plan = prepare(ctx, io, report_files(ctx)?, Some(args), terms)?;
    if plan.save(ctx, io.ctx).is_err() {
        return Some(crate::steps::rust14::cli_error(
            ctx,
            "jobs.strategy",
            "OSError",
            "could not save the job-search strategy",
        ));
    }
    ok(plan.stdout, 0)
}

/// Refuse before changes.check writes its snapshot. With no evaluation
/// reports Python skips the build entirely, including its settings reads.
pub(in crate::steps) fn prepare_page_strategy(ctx: &Ctx, vault: &Context) -> Option<Option<Plan>> {
    let files = report_files(ctx)?;
    if files.is_empty() {
        return Some(None);
    }
    if !personal(ctx) || !same_repo() {
        return None;
    }
    prepare(ctx, &Io { ctx: vault }, files, None, &[]).map(Some)
}

pub(in crate::steps) struct Plan {
    stored: Canon,
    markdown: String,
    phase: &'static str,
    stdout: String,
}

impl Plan {
    pub(in crate::steps) fn save(&self, ctx: &Ctx, vault: &Context) -> Result<(), StoreError> {
        for dir in ["jobs", "out", "tutor"] {
            std::fs::create_dir_all(ctx.root.join(dir))?;
        }
        vault
            .store()
            .write_json(&ctx.root.join("jobs/strategy.json"), &self.stored)?;
        std::fs::write(ctx.root.join("out/strategy.md"), &self.markdown)?;
        emit(
            ctx,
            "jobs.strategy",
            &[("status", "ok"), ("tier", self.phase)],
        );
        Ok(())
    }
}

fn prepare(
    ctx: &Ctx,
    io: &Io,
    files: Vec<ReportFile>,
    cli: Option<&Parsed>,
    terms: &[String],
) -> Option<Plan> {
    let raw = io
        .store()
        .read_json(
            &ctx.root.join("jobs/chosen.json"),
            Canon::Map(vec![]),
            false,
        )
        .ok()?;
    let picks = pairs(raw)?;
    if !unique(&picks) {
        return None;
    }
    let now = py_now_utc(ctx)?;
    let history = applications(ctx, io, &files, &picks, now)?;
    let reports = reports(ctx, files)?;
    let ready = readiness(ctx, io, now)?;
    let percent = pct(ready)?;
    let mut rates = Vec::new();
    let mut phase = if ready >= 0.5 { "practice" } else { "learn" };
    for &tier in TIERS.iter().rev() {
        let mut loops: usize = 0;
        let mut passes: usize = 0;
        for h in history.values().filter(|h| h.tier == tier && h.looped) {
            loops += 1;
            passes += usize::from(h.passed);
        }
        let rate = py_round(passes as f64 / loops.max(1) as f64, 3);
        rates.push((
            tier,
            obj(vec![
                ("loops", number(loops)),
                ("pass_rate", J::Float(rate)),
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
            if id.is_empty()
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b))
            {
                return None;
            }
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
    let path = ctx.root.join("out/strategy.md");
    let snapshot = ctx.root.join("jobs/strategy.json");
    if !plain_path(ctx.root.to_str()?) {
        return None;
    }
    for file in [&path, &snapshot] {
        if file.is_symlink()
            || (file.try_exists().ok()?
                && (!file.is_file() || file.metadata().ok()?.permissions().readonly()))
        {
            return None;
        }
        let dir = file.parent()?;
        if dir.is_symlink()
            || (dir.try_exists().ok()?
                && (!dir.is_dir() || dir.metadata().ok()?.permissions().readonly()))
        {
            return None;
        }
    }
    let stdout = match cli {
        Some(args) if args.flag("json") => json + "\n",
        Some(_) => summary(
            phase,
            &percent,
            &steps,
            &tiers,
            &suggested,
            path.to_str()?,
            terms,
        )?,
        None => String::new(),
    };
    Some(Plan {
        stored,
        markdown,
        phase,
        stdout,
    })
}
