//! Native job-hunt views (rust-29i, #452): the Job hunt strategy and board and the
//! interview loops, answered here instead of by the Python handler.
//!
//! Served now:
//! - `GET /api/jobs`: the saved strategy and the imported Notion board.
//! - `GET /api/interviews`: every sourced company loop with its last prep
//!   score, and the shared loop patterns (`server.interviews`).
//! - `GET /api/interviews/<company>`: one company's loop, or the shared
//!   default loop for an unknown company, with its cited sources and the
//!   stale mark (`server.interview_detail`); an empty name is Python's 400.
//!
//! Each one answers exactly like its Python view, or returns None, and the
//! front forwards the request to the Python handler. None comes for any
//! shape Python would read another way or crash on: an unsupported plugin
//! resource, a map with a key twice or a key that is not text,
//! a field of an unexpected type, a number too large for 64 bits, a company
//! name Python would fold another way, or an unreadable
//! file. A view here only reads: it makes the folders Python's `paths.sub`
//! makes, and nothing else.
//!
//! `GET /api/jobs/search` is native too (`search`, cached by
//! `response_cache`) for supported career-ops and job news inputs. Saved job-switch plans are read
//! natively too, broken ones included.
//!
//! `POST /api/jobs/choose` and `/api/jobs/unchoose` are native too (`post`).
//! They build the new strategy before the first write, and forward when
//! `careerbrew_career::strategy` cannot build it as Python would.

use crate::json::{self, J};
use crate::views::Answer;
use careerbrew_career::career_ops::{report_files_listed, report_files_utf8};
use careerbrew_career::search::J as Center;
use careerbrew_career::strategy::{self, Choice, TIERS};
use careerbrew_policy::text::{is_alnum, is_space};
use careerbrew_teacher::interview::{complete_for_median, default_loop, uncovered, Patterns};
use careerbrew_tutor::casefold;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use serde_json::Value;
use std::io::{ErrorKind, Write};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

type Pairs = Vec<(Canon, Canon)>;

/// A served GET view, or None to forward. `dist` is the `--dist` folder,
/// `REPO_ROOT/web/dist` when Python starts the front.
pub fn read(ctx: &Context, dist: &Path, path: &str) -> Option<Answer> {
    if !(path == "/api/jobs" || path == "/api/interviews" || path.starts_with("/api/interviews/")) {
        return None;
    }
    std::panic::catch_unwind(AssertUnwindSafe(|| serve_get(ctx, dist, path)))
        .ok()
        .flatten()
}

fn serve_get(ctx: &Context, dist: &Path, path: &str) -> Option<Answer> {
    let k = Know {
        ctx,
        knowledge: repo(dist)?.join("knowledge"),
    };
    if let Some(name) = path.strip_prefix("/api/interviews/") {
        return k.interview_detail(&unquote(name)?);
    }
    match path {
        "/api/interviews" => k.interviews_view().map(Ok),
        "/api/jobs" => k.jobs_view().map(Ok),
        _ => None,
    }
}

/// Resolve marks without opening any company's prep history. The detail
/// resolver prefers IDs, so a changed display name must link by the right ID.
pub(crate) fn changed_interviews(ctx: &Context, dist: &Path) -> Option<J> {
    use careerbrew_vault::atomic::StoreError;

    let prep = ctx.root.join("prep");
    let empty = || json::obj(vec![("changed", J::List(Vec::new()))]);
    let dir = match std::fs::symlink_metadata(&prep) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Some(empty()),
        Ok(_) => prep.canonicalize().ok()?,
        Err(_) => return None,
    };
    if !dir.starts_with(ctx.root.canonicalize().ok()?) || !dir.is_dir() {
        return None;
    }
    let raw = match ctx
        .store()
        .read_text_nofollow(&dir.join("stale.json"), false)
    {
        Ok(text) => text,
        Err(StoreError::Io(e)) if e.kind() == ErrorKind::NotFound => return Some(empty()),
        Err(_) => return None,
    };
    let marks: std::collections::BTreeMap<String, Value> = serde_json::from_str(&raw).ok()?;
    if marks.is_empty() {
        return Some(empty());
    }
    let companies = Know {
        ctx,
        knowledge: repo(dist)?.join("knowledge"),
    }
    .companies()?;
    let changed: Vec<_> = marks
        .iter()
        .filter_map(|(key, mark)| {
            let name = marked_name(key, mark)?;
            let (label, target) = reminder_target(&companies, key, name)?;
            if matches!(target, "" | "." | "..") || target.trim_matches(is_space) != target {
                return None;
            }
            Some(json::obj(vec![
                ("name", json::s(label)),
                ("target", json::s(target)),
            ]))
        })
        .collect();
    // Only a wholly damaged record set is a read failure. One ambiguous
    // name cannot hide a second company's independently verified link.
    if changed.is_empty()
        && marks
            .iter()
            .all(|(key, mark)| marked_name(key, mark).is_none())
    {
        return None;
    }
    let incomplete = changed.len() != marks.len();
    let mut response = vec![("changed", J::List(changed))];
    if incomplete {
        response.push(("incomplete", J::Bool(true)));
    }
    Some(json::obj(response))
}

fn marked_name<'a>(key: &'a str, mark: &'a Value) -> Option<&'a str> {
    // Older marks have only the folded key and the reason.
    let fields = mark.as_object()?;
    let name = match fields.get("company") {
        Some(value) => value.as_str()?,
        None => key,
    };
    if name.is_empty()
        || name.trim_matches(is_space) != name
        || casefold(name) != key
        || ["reason", "at"]
            .iter()
            .any(|k| fields.get(*k).is_some_and(|v| !v.is_string()))
    {
        return None;
    }
    Some(name)
}

fn reminder_target<'a>(
    companies: &'a [(String, Pairs)],
    key: &str,
    name: &'a str,
) -> Option<(&'a str, &'a str)> {
    let mut exact = companies.iter().filter_map(|(id, company)| {
        let label = match get(company, "name") {
            Some(Canon::Str(label)) => label,
            None => id,
            _ => return None,
        };
        (casefold(label) == key).then_some((label.as_str(), id.as_str()))
    });
    match (exact.next(), exact.next()) {
        (Some(link), None) => Some(link),
        // A company without a saved loop uses the shared interview detail.
        // An ambiguous name or an alias of another company is unsafe to link.
        (None, None) if matches!(find_company(companies, name)?, CompanyMatch::Missing) => {
            Some((name, name))
        }
        _ => None,
    }
}

/// `GET /api/jobs/search`; None forwards.
pub fn search(ctx: &Context, dist: &Path, terms: &[String]) -> Option<J> {
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        let knowledge = repo(dist)?.join("knowledge");
        center_j(&careerbrew_career::center::build(
            ctx,
            Some(&knowledge),
            &public_cards(&knowledge),
            terms,
            check_measurement,
        )?)
    }))
    .ok()
    .flatten()
}

/// `public.cards_dir()`: `CAREERBREW_PUBLIC_CARDS` when set and not empty.
fn public_cards(knowledge: &Path) -> PathBuf {
    std::env::var_os("CAREERBREW_PUBLIC_CARDS")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| knowledge.join("cards"), PathBuf::from)
}

fn check_measurement(command: &str) -> Option<Option<&'static str>> {
    const BAD_PREFIX: &str = "the command is not a careerbrew command";
    const BAD_ARGV: &str = "careerbrew does not know this command or one of its arguments";
    let Ok(argv) = careerbrew_voice::shlex::split(command) else {
        return Some(Some(BAD_PREFIX));
    };
    let ["careerbrew", _, ..] = argv.iter().map(String::as_str).collect::<Vec<_>>()[..] else {
        return Some(Some(BAD_PREFIX));
    };
    if argv[1..] == ["jobs", "week"] {
        return Some(None);
    }
    let request = serde_json::to_vec(&argv[1..]).ok()?;
    if request.len() >= 65_536 {
        return None;
    }
    let mut child = Command::new(crate::actions_run::native_bin()?)
        .arg("__check-measurement")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let wrote = child.stdin.take()?.write_all(&request);
    if wrote.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    match child.wait().ok()?.code()? {
        0 => Some(None),
        2 => Some(Some(BAD_ARGV)),
        _ => None,
    }
}

/// The same interview rounds the guide uses, without its display fields or events.
pub fn planning_loops(
    ctx: &Context,
    repo: &Path,
) -> std::rc::Rc<dyn careerbrew_teacher::seams::Loops> {
    struct Planning {
        ctx: Context,
        knowledge: PathBuf,
    }

    impl careerbrew_teacher::seams::Loops for Planning {
        fn loop_steps(
            &self,
            company: &str,
        ) -> careerbrew_teacher::Result<careerbrew_teacher::seams::InterviewLoop> {
            use careerbrew_teacher::{err, seams::InterviewLoop};
            let unread = || err("ValueError", "the saved interview rounds cannot be read");
            let know = Know {
                ctx: &self.ctx,
                knowledge: self.knowledge.clone(),
            };
            let companies = know.companies().ok_or_else(unread)?;
            know.steps().ok_or_else(unread)?;
            let company = company.trim_matches(is_space);
            let found = find_company(&companies, company).ok_or_else(unread)?;
            let (steps, uncovered, known) = match found {
                CompanyMatch::Found(row) => {
                    let steps = loop_steps(row)
                        .ok_or_else(unread)?
                        .into_iter()
                        .map(|(step, _)| step)
                        .collect::<Vec<_>>();
                    let uncovered = if matches!(get(row, "complete"), Some(Canon::Bool(true))) {
                        Vec::new()
                    } else {
                        uncovered(&know.patterns(&companies).ok_or_else(unread)?, &steps, 3)
                    };
                    (steps, uncovered, true)
                }
                CompanyMatch::Missing => (
                    default_loop(&know.patterns(&companies).ok_or_else(unread)?, 3),
                    Vec::new(),
                    false,
                ),
                CompanyMatch::Ambiguous(_) => return Err(unread()),
            };
            Ok(InterviewLoop {
                steps,
                uncovered,
                known,
            })
        }
    }

    std::rc::Rc::new(Planning {
        ctx: ctx.clone(),
        knowledge: repo.join("knowledge"),
    })
}

fn center_j(value: &Center) -> Option<J> {
    Some(match value {
        Center::Null => J::Null,
        Center::Bool(b) => J::Bool(*b),
        Center::Int(n) => J::Num(n.to_string()),
        Center::Float(x) => float_j(*x)?,
        Center::Str(text) => J::Str(text.clone()),
        Center::List(items) => J::List(items.iter().map(center_j).collect::<Option<_>>()?),
        Center::Map(pairs) => J::Obj(
            pairs
                .iter()
                .map(|(key, value)| Some((key.clone(), center_j(value)?)))
                .collect::<Option<_>>()?,
        ),
    })
}

/// The `choose` and `unchoose` branch of `server.post`; None forwards.
pub fn post(ctx: &Context, dist: &Path, path: &str, body: &Value) -> Option<Answer> {
    let body = body.as_object()?;
    // `json.loads` refuses a very long number that serde keeps, so only
    // the scalars both read the same way are served.
    let scalar = |v: &Value| match v {
        Value::Null | Value::Bool(_) | Value::String(_) => true,
        Value::Number(n) => n.is_i64() || n.is_u64(),
        _ => false,
    };
    if !body.values().all(scalar) {
        return None;
    }
    // `str(KeyError(name)).strip("'\"")`.
    let missing = |name: &str| Some(Err((404, name.to_owned())));
    if !body.contains_key("posting_id") {
        return missing("posting_id");
    }
    let posting = crate::acts::text_field(body, "posting_id")?;
    let tier = if path == "/api/jobs/choose" {
        let Some(tier) = body.get("tier") else {
            return missing("tier");
        };
        // `str()` of another type is never a tier name.
        match tier.as_str().filter(|tier| TIERS.contains(tier)) {
            Some(tier) => Some(tier),
            None => {
                let message = format!("tier must be one of {}", TIERS.join(", "));
                return Some(crate::acts::bad_request(&message));
            }
        }
    } else {
        None
    };
    let root = &ctx.root;
    let current = root.join("jobs/chosen.json");
    let unavailable = || {
        Some(Err((
            409,
            "the saved job choices are unavailable; check the selections before you retry".into(),
        )))
    };
    // Share the lock with the CLI. Reread the selection after getting it.
    let Ok(_lock) = careerbrew_vault::lock::acquire_parent(&current) else {
        return unavailable();
    };
    match std::fs::symlink_metadata(&current) {
        Ok(meta) if !meta.is_file() => return unavailable(),
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return unavailable(),
        _ => {}
    }
    match ctx
        .store()
        .read_json(&current, Canon::Map(Vec::new()), false)
    {
        Ok(Canon::Map(pairs))
            if plain(&pairs)
                && pairs.iter().all(
                    |(_, tier)| matches!(tier, Canon::Str(tier) if TIERS.contains(&tier.as_str())),
                ) => {}
        Ok(other) if !truthy(&other) => {}
        _ => return unavailable(),
    }

    let snapshot = root.join("jobs/strategy.json");
    let available = match std::fs::symlink_metadata(&snapshot) {
        Ok(meta) => meta.is_file(),
        Err(error) => error.kind() == ErrorKind::NotFound,
    };
    if !available {
        return Some(Err((
            409,
            "the saved job strategy is unavailable; check the strategy record before you retry"
                .into(),
        )));
    }

    let (file, picks) = match tier {
        Some(tier) => match strategy::choose(root, ctx, &posting, tier)? {
            Choice::Unknown(message) => return Some(Err((404, message))),
            Choice::Refused(message) => return Some(crate::acts::bad_request(&message)),
            Choice::Picked(file, picks) => (file, picks),
        },
        None => strategy::unchoose(root, ctx, &posting)?,
    };
    let chosen = picks
        .iter()
        .map(|pick| match pick {
            (Canon::Str(id), Canon::Str(tier)) => Some((id.clone(), json::s(tier.as_str()))),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    // `build()` reads the file as `write_json` leaves it: keys sorted.
    let mut saved = picks.clone();
    saved.sort_by(|a, b| match (&a.0, &b.0) {
        (Canon::Str(a), Canon::Str(b)) => a.cmp(b),
        _ => std::cmp::Ordering::Equal,
    });
    let knowledge = repo(dist)?.join("knowledge");
    let plan = strategy::prepare(root, ctx, &knowledge, report_files_utf8(root)?, Some(saved))?;

    if plan.save_with_choice(root, ctx, &file, picks).is_err() {
        return Some(Err((
            500,
            "the job choice could not be saved; check the saved choices before you retry".into(),
        )));
    }
    if let Some(tier) = tier {
        emit(root, "jobs.choose", tier);
    }
    let started = Instant::now();
    if let Err(error) = plan.save_page(root) {
        page_failed(root, path, started, &error);
        return Some(Ok(json::obj(vec![
            ("chosen", J::Obj(chosen)),
            ("warning", json::s("Choice saved. The strategy page could not be written. Check write access and run `careerbrew jobs strategy`.")),
        ])));
    }
    emit(root, "jobs.strategy", plan.phase);
    Some(Ok(json::obj(vec![("chosen", J::Obj(chosen))])))
}

/// Keep the page failure event separate from the successful choice.
fn page_failed(root: &Path, path: &str, started: Instant, error: &std::io::Error) {
    let class = match error.kind() {
        ErrorKind::IsADirectory => "IsADirectoryError",
        ErrorKind::PermissionDenied => "PermissionError",
        _ => "OSError",
    };
    let text = |value: &str| Canon::Str(value.to_owned());
    let ms = started.elapsed().as_millis() as i64;
    crate::server::emit(
        root,
        "web.api",
        vec![
            ("status", text("error")),
            ("route", text(&crate::server::act_route(path))),
            ("error", text(class)),
            ("ms", Canon::Int(ms.into())),
        ],
    );
}

fn emit(root: &Path, event: &str, tier: &str) {
    let text = |value: &str| Canon::Str(value.to_owned());
    crate::server::emit(
        root,
        event,
        vec![("status", text("ok")), ("tier", text(tier))],
    );
}

// ---------- value helpers ----------

fn s(text: &str) -> Canon {
    Canon::Str(text.to_owned())
}

/// A dict lookup by text key.
fn get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
    pairs.iter().find_map(|(k, v)| match k {
        Canon::Str(name) if name == key => Some(v),
        _ => None,
    })
}

/// `d[key] = value`: in place when the key is there, else at the end.
fn put(pairs: &mut Pairs, key: &str, value: Canon) {
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
    {
        Some(slot) => slot.1 = value,
        None => pairs.push((s(key), value)),
    }
}

/// A map whose keys are all text and none twice: the only maps read here.
fn plain(pairs: &[(Canon, Canon)]) -> bool {
    pairs.iter().enumerate().all(|(i, (k, _))| {
        matches!(k, Canon::Str(_)) && !pairs[..i].iter().any(|(have, _)| have == k)
    })
}

fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(b) => *b,
        Canon::Int(n) => n.to_string() != "0",
        Canon::Float(f) => *f != 0.0,
        Canon::Str(t) => !t.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => true,
        Canon::List(items) => !items.is_empty(),
        Canon::Map(pairs) => !pairs.is_empty(),
    }
}

/// `value or {}` as a plain map; None for a truthy value that is not one.
fn or_map(value: Canon) -> Option<Pairs> {
    match value {
        Canon::Map(pairs) if plain(&pairs) => Some(pairs),
        other if !truthy(&other) => Some(Vec::new()),
        _ => None,
    }
}

/// `(d.get(key) or {})` as a plain map.
fn map_at(pairs: &[(Canon, Canon)], key: &str) -> Option<Pairs> {
    match get(pairs, key) {
        None => Some(Vec::new()),
        Some(value) => or_map(value.clone()),
    }
}

/// A list of text, or None.
fn texts(value: &Canon) -> Option<Vec<String>> {
    match value {
        Canon::List(items) => items
            .iter()
            .map(|item| match item {
                Canon::Str(t) => Some(t.clone()),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// Characters Python's `str.strip` and `str.split` treat as space and Rust does not.
/// A float in `json.dumps` form; a non-finite one is `null` (`server._finite`).
fn float_j(value: f64) -> Option<J> {
    if !value.is_finite() {
        return Some(J::Null);
    }
    Some(J::Num(
        careerbrew_vault::json_yaml::json_compact_python(&Canon::Float(value)).ok()?,
    ))
}

/// A `YYYY-MM-DD` date as `str(date)` (`json.dumps(default=str)`).
fn iso_date(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

/// A stored value as response JSON in its stored key order. A date reads as
/// its text; a time stamp, or a map that is not plain, returns None.
fn cj(value: &Canon) -> Option<J> {
    Some(match value {
        Canon::Null => J::Null,
        Canon::Bool(b) => J::Bool(*b),
        Canon::Int(n) => J::Num(n.to_string()),
        Canon::Float(f) => float_j(*f)?,
        Canon::Str(t) => J::Str(t.clone()),
        Canon::Date(t) if iso_date(t) => J::Str(t.clone()),
        Canon::List(items) => J::List(items.iter().map(cj).collect::<Option<_>>()?),
        Canon::Map(pairs) if plain(pairs) => J::Obj(
            pairs
                .iter()
                .map(|(k, v)| match k {
                    Canon::Str(k) => Some((k.clone(), cj(v)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}

fn obj(pairs: &[(Canon, Canon)]) -> Option<J> {
    cj(&Canon::Map(pairs.to_vec()))
}

/// `repr(float)` for a finite value Python prints without an exponent.
fn float_repr(value: f64) -> Option<String> {
    if value == 0.0 {
        return Some(
            if value.is_sign_negative() {
                "-0.0"
            } else {
                "0.0"
            }
            .into(),
        );
    }
    if !(1e-4..1e16).contains(&value.abs()) {
        return None;
    }
    let text = format!("{value}");
    Some(if text.contains('.') {
        text
    } else {
        text + ".0"
    })
}

/// `str(value)` for the scalars whose text is certain.
fn py_text(value: &Canon) -> Option<String> {
    Some(match value {
        Canon::Null => "None".into(),
        Canon::Bool(true) => "True".into(),
        Canon::Bool(false) => "False".into(),
        Canon::Int(n) => n.to_string(),
        Canon::Float(f) => float_repr(*f)?,
        Canon::Str(t) => t.clone(),
        Canon::Date(t) if iso_date(t) => t.clone(),
        _ => return None,
    })
}

/// `urllib.parse.unquote` for an ASCII path part whose escapes decode to
/// UTF-8; None for anything else (Python would put U+FFFD in it).
fn unquote(part: &str) -> Option<String> {
    if !part.is_ascii() {
        return None;
    }
    let bytes = part.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        if bytes[i] == b'%' {
            if let (Some(hi), Some(lo)) = (
                bytes.get(i + 1).copied().and_then(hex),
                bytes.get(i + 2).copied().and_then(hex),
            ) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

// ---------- paths and files ----------

/// The checkout whose `knowledge/` Python reads (`paths.REPO_ROOT`): the
/// one the console script names, the one `--dist` sits in, else the
/// checkout this binary was built from.
fn repo(dist: &Path) -> Option<PathBuf> {
    if let Ok(named) = std::env::var("CAREERBREW_NATIVE_REPO") {
        return named.starts_with('/').then(|| PathBuf::from(named));
    }
    if dist.ends_with("web/dist") {
        if let Some(root) = dist.parent().and_then(Path::parent) {
            if root.join("knowledge").is_dir() {
                return Some(root.to_path_buf());
            }
        }
    }
    let built = careerbrew_vault::checkout::root().canonicalize().ok()?;
    built.join("knowledge").is_dir().then_some(built)
}

/// `paths.extra_knowledge()`.
fn extra_knowledge() -> bool {
    std::env::var("CAREERBREW_EXTRA_KNOWLEDGE").map_or(true, |value| value != "0")
}

struct Know<'a> {
    ctx: &'a Context,
    knowledge: PathBuf,
}

fn bump<K: PartialEq>(counts: &mut Vec<(K, i64)>, key: K) {
    match counts.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 += 1,
        None => counts.push((key, 1)),
    }
}

/// `round(k / n, 2)`, or None on a decimal tie at the third place.
fn round2(k: usize, n: usize) -> Option<f64> {
    let scaled = k * 200;
    if scaled.is_multiple_of(n) && !(scaled / n).is_multiple_of(2) {
        return None;
    }
    format!("{:.2}", k as f64 / n as f64).parse().ok()
}

/// The step ids of a company loop (`[s["step"] for s in c["loop"]]`).
fn loop_steps(c: &[(Canon, Canon)]) -> Option<Vec<(String, Pairs)>> {
    let Canon::List(items) = get(c, "loop")? else {
        return None;
    };
    items
        .iter()
        .map(|item| match item {
            Canon::Map(step) if plain(step) => match get(step, "step") {
                Some(Canon::Str(id)) => Some((id.clone(), step.clone())),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// `prep.history_path` file name: the casefolded name, every character that
/// is not a letter or digit a dash, dashes trimmed.
fn prep_slug(name: &str) -> String {
    let slug: String = casefold(name)
        .chars()
        .map(|c| if is_alnum(c) { c } else { '-' })
        .collect();
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "company".into()
    } else {
        slug.into()
    }
}

impl Know<'_> {
    fn root(&self) -> &Path {
        &self.ctx.root
    }

    /// `paths.sub(*parts)`: the parent folder is made even for a read.
    fn sub(&self, rel: &str) -> Option<PathBuf> {
        let path = self.root().join(rel);
        std::fs::create_dir_all(path.parent()?).ok()?;
        Some(path)
    }

    /// `store.read_yaml(path, {}) or {}` as a plain map.
    fn yaml_map(&self, path: &Path) -> Option<Pairs> {
        let value = self
            .ctx
            .store()
            .read_yaml(path, Canon::Map(Vec::new()), true)
            .ok()?;
        or_map(value)
    }

    /// `store.read_json(path, default)`.
    fn json(&self, path: &Path, default: Canon) -> Option<Canon> {
        self.ctx.store().read_json(path, default, true).ok()
    }

    /// `interview.sources()`: id to source mapping, later files overriding.
    fn sources(&self) -> Option<Vec<(String, Pairs)>> {
        let files: &[&str] = if extra_knowledge() {
            &["sources-extra.yaml", "sources.yaml"]
        } else {
            &["sources.yaml"]
        };
        let mut out: Vec<(String, Pairs)> = Vec::new();
        for file in files {
            let data = self.yaml_map(&self.knowledge.join(file))?;
            for (key, value) in map_at(&data, "sources")? {
                let (Canon::Str(key), Canon::Map(value)) = (key, value) else {
                    return None;
                };
                if !plain(&value) {
                    return None;
                }
                match out.iter_mut().find(|(have, _)| *have == key) {
                    Some(slot) => slot.1 = value,
                    None => out.push((key, value)),
                }
            }
        }
        Some(out)
    }

    /// `interview.steps()`.
    fn steps(&self) -> Option<Pairs> {
        let data = self.yaml_map(&self.knowledge.join("interview/steps.yaml"))?;
        match get(&data, "steps") {
            None => Some(Vec::new()),
            Some(Canon::Map(steps)) if plain(steps) => Some(steps.clone()),
            _ => None,
        }
    }

    /// `interview._company_files()`: built-in company files followed by the
    /// installed plugins' matching knowledge resources.
    fn company_files(&self) -> Option<Vec<PathBuf>> {
        let base = &self.knowledge;
        // `plugins.resources("knowledge")` also lists this base folder.
        if base.join("knowledge").symlink_metadata().is_ok() {
            return None;
        }
        let dirs: &[&str] = if extra_knowledge() {
            &["companies-extra", "companies"]
        } else {
            &["companies"]
        };
        let mut found: Vec<(String, String)> = Vec::new();
        for dir in dirs {
            let path = base.join(dir);
            match std::fs::metadata(&path) {
                Ok(meta) if meta.is_dir() => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                _ => return None,
            }
            for entry in std::fs::read_dir(&path).ok()? {
                let name = entry.ok()?.file_name().into_string().ok()?;
                if !name.ends_with(".yaml") {
                    continue;
                }
                if name.starts_with('.') || !std::fs::metadata(path.join(&name)).ok()?.is_file() {
                    return None;
                }
                found.push(((*dir).to_owned(), name));
            }
        }
        found.sort();
        let mut files = found
            .into_iter()
            .map(|(dir, name)| base.join(dir).join(name))
            .collect::<Vec<_>>();
        let installed = careerbrew_setup::plugins::installed_in(self.ctx, true).ok()?;
        let resources = careerbrew_setup::redaction::plugin_resources(&installed, "knowledge")?;
        files.extend(resources.into_iter().filter_map(|(_, path)| {
            let company_file = path.file_name()?.to_str()?.starts_with("company-");
            let company_folder = path.parent()?.file_name()?.to_str()? == "companies";
            (company_file || company_folder).then_some(path)
        }));
        Some(files)
    }

    /// `interview.companies()`: casefolded id to company mapping.
    fn companies(&self) -> Option<Vec<(String, Pairs)>> {
        let mut out: Vec<(String, Pairs)> = Vec::new();
        for file in self.company_files()? {
            let data = self.yaml_map(&file)?;
            if !get(&data, "loop").is_some_and(truthy) {
                continue;
            }
            let id = match get(&data, "id") {
                None => file
                    .file_name()?
                    .to_str()?
                    .strip_suffix(".yaml")?
                    .to_owned(),
                Some(Canon::Str(id)) => id.clone(),
                Some(Canon::Int(id)) => id.to_string(),
                _ => return None,
            };
            let key = casefold(&id);
            match out.iter_mut().find(|(have, _)| *have == key) {
                Some(slot) => slot.1 = data,
                None => out.push((key, data)),
            }
        }
        Some(out)
    }

    /// `interview::patterns` over the companies of this view.
    fn patterns(&self, cs: &[(String, Pairs)]) -> Option<Patterns> {
        let n = cs.len().max(1);
        let mut freq: Vec<(String, i64)> = Vec::new();
        let mut lengths = Vec::new();
        let mut positions: Vec<(String, Vec<f64>)> = Vec::new();
        let mut pairs_seen: Vec<((String, String), i64)> = Vec::new();
        let mut ai: Vec<(String, i64)> = Vec::new();
        for (_, c) in cs {
            let steps: Vec<String> = loop_steps(c)?.into_iter().map(|(id, _)| id).collect();
            if complete_for_median(c, &steps) {
                lengths.push(steps.len());
            }
            let denom = steps.len().saturating_sub(1).max(1) as f64;
            let mut unique: Vec<&String> = Vec::new();
            for step in &steps {
                if !unique.contains(&step) {
                    unique.push(step);
                }
            }
            for (i, step) in unique.iter().enumerate() {
                bump(&mut freq, (*step).clone());
                let at = i as f64 / denom;
                match positions.iter_mut().find(|(k, _)| k == *step) {
                    Some(slot) => slot.1.push(at),
                    None => positions.push(((*step).clone(), vec![at])),
                }
            }
            for pair in steps.windows(2) {
                bump(&mut pairs_seen, (pair[0].clone(), pair[1].clone()));
            }
            let policy = match get(c, "ai_policy") {
                Some(value) if truthy(value) => match value {
                    Canon::Map(policy) if plain(policy) => match get(policy, "allowed") {
                        None => "unknown".to_owned(),
                        Some(value) => py_text(value)?,
                    },
                    _ => return None,
                },
                _ => "unknown".to_owned(),
            };
            bump(&mut ai, policy);
        }
        let mut ranked = freq.clone();
        ranked.sort_by_key(|(_, count)| -count);
        let median = |step: &str| -> f64 {
            let mut values = positions
                .iter()
                .find(|(k, _)| k == step)
                .map(|(_, v)| v.clone())
                .unwrap_or_default();
            values.sort_by(|a, b| a.total_cmp(b));
            values[values.len() / 2]
        };
        let mut typical: Vec<(String, f64)> = ranked
            .iter()
            .filter(|(_, count)| careerbrew_teacher::interview::used_by_most(*count as usize, n))
            .map(|(step, _)| (step.clone(), median(step)))
            .collect();
        typical.sort_by(|a, b| a.1.total_cmp(&b.1));
        let share = ranked
            .iter()
            .map(|(step, count)| Some((step.clone(), round2(*count as usize, n)?)))
            .collect::<Option<Vec<_>>>()?;
        pairs_seen.sort_by_key(|(_, count)| -count);
        let transitions = pairs_seen
            .into_iter()
            .take(8)
            .map(|((a, b), k)| (a, b, k))
            .collect();
        let strategy = self.yaml_map(&self.knowledge.join("strategy.yaml"))?;
        let shared = get(&strategy, "ai_shared_patterns")
            .cloned()
            .unwrap_or(Canon::List(Vec::new()));
        Some(Patterns {
            companies: cs.len(),
            median_length: careerbrew_teacher::interview::median_length(&mut lengths),
            share,
            typical: typical.into_iter().map(|(step, _)| step).collect(),
            transitions,
            ai,
            shared,
        })
    }

    // ---------- GET /api/interviews ----------

    fn interviews_view(&self) -> Option<J> {
        let mut cs = self.companies()?;
        let pt = self.patterns(&cs)?;
        cs.sort_by(|a, b| a.0.cmp(&b.0));
        let mut comps = Vec::new();
        for (cid, c) in &cs {
            let name = get(c, "name").cloned().unwrap_or_else(|| s(cid));
            let Canon::Str(name_text) = &name else {
                return None;
            };
            let path = self.sub(&format!("prep/{}.json", prep_slug(name_text)))?;
            let hist = or_map(self.json(&path, Canon::Map(Vec::new()))?)?;
            let runs = match get(&hist, "runs") {
                None => Vec::new(),
                Some(Canon::List(items)) => items.clone(),
                Some(other) if !truthy(other) => Vec::new(),
                Some(_) => return None,
            };
            let score = match runs.last() {
                None => J::Null,
                Some(Canon::Map(run)) if plain(run) => cj(get(run, "score")?)?,
                Some(_) => return None,
            };
            let steps = loop_steps(c)?
                .into_iter()
                .map(|(id, _)| json::s(id))
                .collect();
            let ai = match get(c, "ai_policy") {
                Some(value) if truthy(value) => match value {
                    Canon::Map(policy) if plain(policy) => match get(policy, "allowed") {
                        None => json::s("unknown"),
                        Some(value) => cj(value)?,
                    },
                    _ => return None,
                },
                _ => json::s("unknown"),
            };
            comps.push(json::obj(vec![
                ("id", json::s(cid.clone())),
                ("name", cj(&name)?),
                ("steps", J::List(steps)),
                ("ai", ai),
                ("checked", get(c, "checked").map_or(Some(J::Null), cj)?),
                ("prep_score", score),
            ]));
        }
        Some(json::obj(vec![
            ("companies", J::List(comps)),
            ("patterns", patterns_j(&pt)?),
        ]))
    }

    // ---------- GET /api/interviews/<company> ----------

    fn interview_detail(&self, raw: &str) -> Option<Answer> {
        let started = Instant::now();
        let company = raw.trim_matches(is_space);
        if company.is_empty() {
            return Some(Err((
                400,
                "bad request: name a company, e.g. careerbrew interview Stripe".into(),
            )));
        }
        let cs = self.companies()?;
        let selected = match find_company(&cs, company)? {
            CompanyMatch::Found(record) => Some(record),
            CompanyMatch::Missing => None,
            CompanyMatch::Ambiguous(ids) => {
                crate::server::emit(
                    &self.ctx.root,
                    "web.api",
                    vec![
                        ("status", s("error")),
                        ("route", s("interviews.company")),
                        ("error", s("ValueError")),
                        ("ms", Canon::Int(started.elapsed().as_millis().into())),
                    ],
                );
                let message = format!(
                    "server error: Ambiguous company. Choose an id from {}",
                    ids.join(", ")
                );
                return Some(Err((500, message.chars().take(300).collect())));
            }
        };
        let all_steps = self.steps()?;
        let step_base = |id: &str| -> Option<Pairs> {
            match get(&all_steps, id) {
                None => Some(Vec::new()),
                Some(Canon::Map(step)) if plain(step) => Some(step.clone()),
                _ => None,
            }
        };
        let mut info: Pairs = Vec::new();
        let mut ai_shared: Option<Canon> = None;
        match selected {
            Some(c) => {
                let mut rows = Vec::new();
                let steps = loop_steps(c)?;
                let missing = if matches!(get(c, "complete"), Some(Canon::Bool(true))) {
                    Vec::new()
                } else {
                    let ids: Vec<_> = steps.iter().map(|(id, _)| id.clone()).collect();
                    uncovered(&self.patterns(&cs)?, &ids, 3)
                };
                for (id, step) in steps {
                    let mut row = step_base(&id)?;
                    put(&mut row, "id", s(&id));
                    put(
                        &mut row,
                        "company_notes",
                        get(&step, "notes").cloned().unwrap_or_else(|| s("")),
                    );
                    put(
                        &mut row,
                        "company_sources",
                        get(&step, "sources")
                            .cloned()
                            .unwrap_or(Canon::List(Vec::new())),
                    );
                    rows.push(Canon::Map(row));
                }
                let or_list = |key: &str| get(c, key).cloned().unwrap_or(Canon::List(Vec::new()));
                let or_null = |key: &str| get(c, key).cloned().unwrap_or(Canon::Null);
                info.push((
                    s("company"),
                    get(c, "name").cloned().unwrap_or_else(|| s(company)),
                ));
                info.push((s("known"), Canon::Bool(true)));
                info.push((s("loop"), Canon::List(rows)));
                info.push((
                    s("uncovered"),
                    Canon::List(missing.iter().map(|id| s(id)).collect()),
                ));
                info.push((s("company_tips"), or_list("company_tips")));
                info.push((s("values"), or_list("values_or_principles")));
                info.push((s("sources"), or_list("sources")));
                info.push((s("remote_policy"), or_null("remote_policy")));
                info.push((s("local_presence"), or_null("local_presence")));
                info.push((s("ai_policy"), or_null("ai_policy")));
                info.push((s("checked"), or_null("checked")));
            }
            None => {
                let pt = self.patterns(&cs)?;
                let mut rows = Vec::new();
                for id in default_loop(&pt, 3) {
                    let mut row = step_base(&id)?;
                    put(&mut row, "id", s(&id));
                    put(&mut row, "company_notes", s(""));
                    put(&mut row, "company_sources", Canon::List(Vec::new()));
                    rows.push(Canon::Map(row));
                }
                info.push((s("company"), s(company)));
                info.push((s("known"), Canon::Bool(false)));
                info.push((s("loop"), Canon::List(rows)));
                info.push((s("company_tips"), Canon::List(Vec::new())));
                info.push((s("values"), Canon::List(Vec::new())));
                info.push((s("sources"), Canon::List(Vec::new())));
                info.push((s("ai_shared"), pt.shared.clone()));
                info.push((s("checked"), Canon::Null));
                ai_shared = Some(pt.shared);
            }
        }
        // The cited source ids.
        let mut ids: Vec<String> = Vec::new();
        let mut add = |list: Option<&Canon>| -> Option<()> {
            let items = match list {
                None => Vec::new(),
                Some(value) => texts(value)?,
            };
            for id in items {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            Some(())
        };
        let Some(Canon::List(rows)) = get(&info, "loop") else {
            return None;
        };
        for row in rows {
            let Canon::Map(row) = row else { return None };
            add(get(row, "company_sources"))?;
            add(get(row, "sources"))?;
            for key in ["tips", "traps"] {
                let advice = match get(row, key) {
                    None => continue,
                    Some(Canon::List(advice)) => advice,
                    _ => return None,
                };
                for note in advice {
                    let Canon::Map(note) = note else { return None };
                    add(get(note, "sources"))?;
                }
            }
        }
        add(get(&info, "sources"))?;
        if let Some(shared) = &ai_shared {
            let Canon::List(items) = shared else {
                return None;
            };
            for item in items {
                let Canon::Map(p) = item else { return None };
                if !plain(p) {
                    return None;
                }
                add(get(p, "sources"))?;
            }
        }
        let src = self.sources()?;
        let mut cited: Vec<(String, String, &Pairs)> = Vec::new();
        for id in &ids {
            if let Some((_, value)) = src.iter().find(|(have, _)| have == id) {
                let title = match get(value, "title") {
                    None => String::new(),
                    Some(title) => casefold(&py_text(title)?),
                };
                cited.push((title, id.clone(), value));
            }
        }
        cited.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        let source_list = J::Obj(
            cited
                .into_iter()
                .map(|(_, id, value)| Some((id, obj(value)?)))
                .collect::<Option<_>>()?,
        );
        // `prep.stale_mark(info["company"])`.
        let Some(Canon::Str(name)) = get(&info, "company") else {
            return None;
        };
        let name = name.clone();
        let marks = or_map(self.json(&self.sub("prep/stale.json")?, Canon::Map(Vec::new()))?)?;
        let stale = if marks.is_empty() {
            J::Null
        } else {
            get(&marks, &casefold(&name)).map_or(Some(J::Null), cj)?
        };
        let Some(J::Obj(mut out)) = obj(&info) else {
            return None;
        };
        out.push(("source_list".into(), source_list));
        out.push(("stale".into(), stale));
        Some(Ok(J::Obj(out)))
    }

    // ---------- GET /api/jobs ----------

    fn jobs_view(&self) -> Option<J> {
        let plan = cj(&careerbrew_career::center::strategy_snapshot(
            self.ctx,
            &self.knowledge,
        )?)?;
        let mut view = vec![("strategy", plan), ("board", self.board()?)];
        let (_, unread) = report_files_listed(&self.ctx.root)?;
        if !unread.is_empty() {
            let unread = unread.into_iter().map(J::Str).collect();
            view.push(("unread_reports", J::List(unread)));
        }
        Some(json::obj(view))
    }

    /// `notion_import.jobs_board()`, each row cut to the board's fields.
    fn board(&self) -> Option<J> {
        let data = self.json(
            &self.sub("jobs/notion-board.json")?,
            Canon::List(Vec::new()),
        )?;
        let rows = match data {
            Canon::List(rows) => rows,
            other if !truthy(&other) => Vec::new(),
            _ => return None,
        };
        let mut out = Vec::new();
        for row in &rows {
            let Canon::Map(j) = row else { return None };
            if !plain(j) {
                return None;
            }
            out.push(J::Obj(
                BOARD_KEYS
                    .iter()
                    .map(|k| Some(((*k).to_owned(), get(j, k).map_or(Some(J::Null), cj)?)))
                    .collect::<Option<_>>()?,
            ));
        }
        Some(J::List(out))
    }
}

const BOARD_KEYS: [&str; 12] = [
    "id",
    "company",
    "role",
    "stage",
    "want",
    "salary",
    "location",
    "remote",
    "url",
    "reason_no",
    "last_their_contact",
    "created",
];

fn patterns_j(pt: &Patterns) -> Option<J> {
    Some(json::obj(vec![
        ("companies", J::Int(pt.companies as i64)),
        (
            "step_share",
            J::Obj(
                pt.share
                    .iter()
                    .map(|(step, v)| Some((step.clone(), float_j(*v)?)))
                    .collect::<Option<_>>()?,
            ),
        ),
        (
            "typical_order",
            J::List(pt.typical.iter().map(|t| json::s(t.clone())).collect()),
        ),
        (
            "transitions",
            J::List(
                pt.transitions
                    .iter()
                    .map(|(a, b, k)| {
                        J::List(vec![json::s(a.clone()), json::s(b.clone()), J::Int(*k)])
                    })
                    .collect(),
            ),
        ),
        (
            "ai_policy",
            J::Obj(pt.ai.iter().map(|(k, n)| (k.clone(), J::Int(*n))).collect()),
        ),
        ("ai_shared_patterns", cj(&pt.shared)?),
    ]))
}

enum CompanyMatch<'a> {
    Found(&'a Pairs),
    Missing,
    Ambiguous(Vec<&'a str>),
}

/// `interview.find_company(name)` prefers a saved id, then an exact name.
fn find_company<'a>(cs: &'a [(String, Pairs)], name: &str) -> Option<CompanyMatch<'a>> {
    let key = casefold(name);
    let key = key.trim_matches(is_space);
    if let Some((_, company)) = cs.iter().find(|(id, _)| id == key) {
        return Some(CompanyMatch::Found(company));
    }
    let normalized = |value: &str| {
        careerbrew_career::career_ops::company_key(value)
            .chars()
            .filter(|c| is_alnum(*c))
            .collect::<String>()
    };
    let wanted = normalized(key);
    let mut exact = Vec::new();
    let mut matches = Vec::new();
    for (id, company) in cs {
        let folded = match get(company, "name") {
            None => String::new(),
            Some(Canon::Str(name)) => casefold(name),
            _ => return None,
        };
        if key == folded {
            exact.push((id.as_str(), company));
        }
        let aliases = match get(company, "aliases") {
            Some(Canon::List(aliases)) => aliases.as_slice(),
            _ => &[],
        };
        if !wanted.is_empty()
            && (normalized(id) == wanted
                || normalized(&folded) == wanted
                || aliases
                    .iter()
                    .any(|alias| matches!(alias, Canon::Str(alias) if normalized(alias) == wanted)))
        {
            matches.push((id.as_str(), company));
        }
    }
    let preferred = if exact.is_empty() { matches } else { exact };
    match preferred.as_slice() {
        [(_, company)] => Some(CompanyMatch::Found(company)),
        [] => Some(CompanyMatch::Missing),
        _ => {
            let mut ids: Vec<_> = preferred.into_iter().map(|(id, _)| id).collect();
            ids.sort_unstable();
            Some(CompanyMatch::Ambiguous(ids))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_and_slugs_follow_python() {
        assert_eq!(round2(2, 5), Some(0.4));
        assert_eq!(round2(1, 8), None);
        assert_eq!(prep_slug("Équipe Co."), "équipe-co");
        assert_eq!(prep_slug("!!"), "company");
        assert_eq!(unquote("Example%20Co").as_deref(), Some("Example Co"));
    }

    #[test]
    fn company_names_fold_and_normalize_as_python_does() {
        let cs = vec![(
            "acme".to_owned(),
            vec![
                (s("name"), s("Acme Corp")),
                (s("loop"), Canon::List(vec![])),
            ],
        )];
        assert!(matches!(
            find_company(&cs, " ACME ").unwrap(),
            CompanyMatch::Found(_)
        ));
        assert!(matches!(
            find_company(&cs, "acme corp").unwrap(),
            CompanyMatch::Found(_)
        ));
        assert!(matches!(
            find_company(&cs, "Caf\u{e9}").unwrap(),
            CompanyMatch::Missing
        ));
        assert!(matches!(
            find_company(&cs, "\u{212a}acme").unwrap(),
            CompanyMatch::Missing
        ));
    }
}
