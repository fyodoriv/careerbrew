//! `POST /api/pm/send` (#1280, `daylog.send_pm`): post the owner's PM update
//! to Slack and learn from it.
//!
//! None hands the request to Python, so every such exit comes before the
//! send. After the send call nothing forwards: Python would post a second
//! message.

use crate::acts::text_field;
use crate::json::{self, J};
use crate::views::Answer;
use careerbrew_day::{pm_checks, pm_learn, promises::ProsePromises, strip};
use careerbrew_sources::transport::{self, Transport};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use serde_json::{Map, Value};

/// Where the update is posted.
pub const URL: &str = "https://slack.com/api/chat.postMessage";

/// The token a `token:` reference names; None when it does not resolve.
pub type Secret<'a> = &'a dyn Fn(&str) -> Option<String>;
/// One POST of these bytes with a bearer token. The answer is the response
/// bytes; the error is the text the refusal shows.
pub type Sender<'a> = &'a mut dyn FnMut(&str, &str, &str) -> Result<Vec<u8>, String>;

/// What the machine says about the way to Slack.
pub struct Route {
    pub proxied: bool,
    /// The host policy; None when it could not be read.
    pub allowed: Option<Option<Vec<String>>>,
}

/// A send that passed every check.
pub struct Message {
    pub token: String,
    /// The request body, byte for byte what Python sends.
    pub body: String,
    target: String,
    text: String,
    day: String,
    again: bool,
}

/// A send that may go over this machine's own network.
pub struct Live {
    pub message: Message,
    allowed: Option<Vec<String>>,
}

/// False when a source or connector list does not read as Python reads it.
pub fn lists_read(ctx: &Context) -> bool {
    slack_token(ctx).is_some()
}

/// `decide` with this machine's proxy, host policy and secrets.
fn decide_live(
    ctx: &Context,
    body: &Map<String, Value>,
    web: bool,
) -> Option<Result<Live, (u16, String)>> {
    let route = Route {
        proxied: Transport::from_env().proxied("slack.com"),
        allowed: careerbrew_sources::allowed_hosts().ok(),
    };
    let secret = |reference: &str| transport::secret(reference).ok();
    let message = match decide_request(ctx, body, &route, &secret, web)? {
        Ok(message) => message,
        Err(refusal) => return Some(Err(refusal)),
    };
    let allowed = route.allowed.flatten();
    Some(Ok(Live { message, allowed }))
}

/// A send that passed every check, for the command: None leaves it, refusals
/// included, to Python.
pub fn prepare(ctx: &Context, body: &Map<String, Value>) -> Option<Live> {
    decide_live(ctx, body, false)?.ok()
}

/// Prepare a command send, including connection and destination diagnostics.
pub fn prepare_cli(ctx: &Context, body: &Map<String, Value>) -> Option<Result<Live, String>> {
    Some(decide_live(ctx, body, false)?.map_err(|(_, message)| message))
}

/// Post a prepared update to Slack.
pub fn send_live(ctx: &Context, live: &Live) -> Result<Sent, Failure> {
    let network = Transport::from_env();
    let mut send = |url: &str, token: &str, sent: &str| {
        network
            .post_text(
                url,
                &[("Authorization", format!("Bearer {token}"))],
                sent,
                live.allowed.as_deref(),
            )
            .map_err(|error| error.message)
    };
    send_marked(ctx, &live.message, &mut send)
}

pub(crate) fn post(ctx: &Context, body: &Map<String, Value>) -> Option<Answer> {
    Some(match decide_live(ctx, body, true)? {
        Ok(live) => answer(
            &live.message.target,
            forget_preview(ctx, send_live(ctx, &live)),
        ),
        Err(refusal) => Err(refusal),
    })
}

/// A page send ends the preview a command saved: it showed an older message.
fn forget_preview(ctx: &Context, sent: Result<Sent, Failure>) -> Result<Sent, Failure> {
    if sent.is_ok() {
        let path = ctx.root.join("day/slack-preview.json");
        if let Ok(_lock) = careerbrew_vault::lock::acquire_parent(&path) {
            // The update is out. A preview that stays only asks for a new one.
            let _ = std::fs::remove_file(path);
        }
    }
    sent
}

fn today(ctx: &Context) -> String {
    crate::token::local_now(ctx).format("%Y-%m-%d").to_string()
}

fn refused<T>(message: impl Into<String>) -> Option<Result<T, (u16, String)>> {
    Some(Err((400, message.into())))
}

fn emit(ctx: &Context, event: &str, fields: &[(&str, &str)]) {
    let fields = fields
        .iter()
        .map(|(key, value)| (*key, Canon::Str((*value).to_owned())))
        .collect();
    crate::server::emit(&ctx.root, event, fields);
}

/// The `token:` of the first Slack source, then connector, as
/// `evidence.sources_list` orders them: it reads both lists before the choice.
/// `Some(None)`: no Slack is connected.
fn slack_token(ctx: &Context) -> Option<Option<String>> {
    let store = ctx.store();
    let mut rows = Vec::new();
    for (file, list) in [
        ("work/sources.yaml", "sources"),
        ("work/connectors.yaml", "connectors"),
    ] {
        let top = match store
            .read_yaml(&ctx.root.join(file), Canon::Map(Vec::new()), false)
            .ok()?
        {
            Canon::Null => continue,
            Canon::Map(top) => top,
            _ => return None,
        };
        match top
            .into_iter()
            .find(|(key, _)| *key == Canon::Str(list.into()))
        {
            None => {}
            // Python iterates an empty map as no rows.
            Some((_, Canon::Map(found))) if found.is_empty() => {}
            Some((_, Canon::List(found))) => {
                for row in found {
                    let Canon::Map(row) = row else {
                        return None;
                    };
                    rows.push(row);
                }
            }
            Some(_) => return None,
        }
    }
    if careerbrew_setup::plugins::lock_path(&ctx.root).exists() {
        rows = careerbrew_feed::sources::inventory(&ctx.root)
            .ok()?
            .iter()
            .map(|row| match careerbrew_setup::value::to_canon(row) {
                Canon::Map(pairs) => Some(pairs),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
    }
    for row in rows {
        let held = |name: &str| {
            row.iter()
                .find(|(key, _)| *key == Canon::Str(name.to_owned()))
                .map(|(_, value)| value)
        };
        // Python words the KeyError of a row with no kind.
        if *held("kind")? == Canon::Str("slack".into()) {
            return match held("token") {
                Some(Canon::Str(token)) => Some(Some(token.clone())),
                _ => None,
            };
        }
    }
    Some(None)
}

/// Give the same refusal for an unlinked reference in a draft or a send.
pub(crate) fn check_refs(
    text: &str,
    ranking: &Value,
    emit_at: Option<&Context>,
) -> Option<Option<String>> {
    use careerbrew_projects::project_priority;
    match ranking {
        Value::Null => {}
        Value::Array(projects) if projects.iter().all(Value::is_string) => {}
        _ => return None,
    }
    let entries = project_priority::entries_from(ranking);
    let lines = pm_checks::unlinked_lines(text, &entries);
    if lines.is_empty() {
        return Some(None);
    }
    if let Some(ctx) = emit_at {
        crate::server::emit(
            &ctx.root,
            "day.pm.draft",
            vec![
                ("status", Canon::Str("refused".into())),
                ("unlinked", Canon::Int(lines.len().into())),
            ],
        );
    }
    let count = lines.len();
    let shown = lines.join("\n  ");
    Some(Some(format!(
        "{count} line(s) name a PR or ticket with no link; add a link (for example [#12](https://...)) or remove the number:\n  {shown}"
    )))
}

/// Everything before the send, and no way to send. None hands the request to
/// Python; an error is the refusal to answer with.
pub fn decide(
    ctx: &Context,
    body: &Map<String, Value>,
    route: &Route,
    secret: Secret,
) -> Option<Result<Message, (u16, String)>> {
    decide_request(ctx, body, route, secret, false)
}

fn decide_request(
    ctx: &Context,
    body: &Map<String, Value>,
    route: &Route,
    secret: Secret,
    web: bool,
) -> Option<Result<Message, (u16, String)>> {
    // A page from before this check would post to whatever the setting says now.
    let Some(Value::String(to)) = body.get("to") else {
        return refused("this page is old: reload the page, then send (nothing was sent)");
    };
    let sent = text_field(body, "text")?;
    let shown = strip(to);
    let text = strip(&sent);
    if text.is_empty() {
        return refused("the update is empty");
    }
    // Sending may derive promises in the projects file. Refuse a file whose
    // records cannot be read before reserving a send.
    if !careerbrew_projects::projects::load(&ctx.root)
        .ok()?
        .is_object()
    {
        return None;
    }
    let settings = crate::views::effective_values(ctx)?;
    let value = |name: &str| {
        settings
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    };
    if let Some(refusal) = check_refs(text, value("project_priority")?, web.then_some(ctx))? {
        return refused(refusal);
    }
    pm_learn::rules(&ctx.root, None).ok()?;
    let target = strip(value("pm_slack")?.as_str()?).to_owned();
    if target.is_empty() {
        return refused(
            "no Slack destination (fix: careerbrew config set pm_slack <#channel or member id>)",
        );
    }
    if shown != target {
        return refused(format!(
            "the destination is now {target}, not {shown}; reload and check it (nothing was sent)"
        ));
    }
    // Python words a proxy or a host policy refusal.
    if route.proxied
        || careerbrew_sources::http::check_host(URL, route.allowed.as_ref()?.as_deref()).is_err()
    {
        return None;
    }
    let Some(reference) = slack_token(ctx)? else {
        return refused(
            "Slack is not connected (fix: careerbrew connect slack, with a user token that has chat:write)",
        );
    };
    let day = today(ctx);
    for marked in [&day, &pm_learn::day_before(&day).ok()?] {
        let readable = pm_learn::send_marks(&ctx.root, marked).is_ok_and(|marks| {
            marks.values().all(|attempts| {
                attempts
                    .as_object()
                    .is_some_and(|attempts| attempts.values().all(Value::is_boolean))
            })
        });
        if !readable {
            return Some(Err((
                503,
                "the PM delivery record is unavailable; check the earlier send before you retry"
                    .into(),
            )));
        }
    }
    let token = secret(&reference)?;
    // `json.dumps`: non-ASCII goes as `\uXXXX`.
    let sent = json::dumps(&json::obj(vec![
        ("channel", json::s(target.as_str())),
        ("text", json::s(text)),
    ]));
    Some(Ok(Message {
        token,
        body: sent,
        target,
        text: text.to_owned(),
        day,
        again: body.get("again") == Some(&Value::Bool(true)),
    }))
}

/// A send that reached Slack.
pub struct Sent {
    pub to: String,
    pub ts: String,
    /// False: the message is out, and its receipt was not saved.
    pub saved: bool,
}

/// Why nothing, or nothing known, was sent.
pub enum Failure {
    /// The send could not be marked, so it was not made.
    Mark,
    /// An earlier attempt is marked and nobody asked for another.
    Already(String),
    /// Slack could not be reached, or refused.
    Send(String),
    /// The answer is not JSON.
    Json,
    /// The answer is JSON and not an object: this Python type.
    NotObject(&'static str),
}

/// What the owner reads after a failed receipt write.
pub const NOT_SAVED: &str = "sent, but the receipt was not saved";

/// Python's words for an answer that is not JSON.
pub const NOT_JSON: &str = "Expecting value: line 1 column 1 (char 0)";

/// `send_marked` as the web route answers it.
pub fn deliver(ctx: &Context, message: &Message, send: Sender) -> Answer {
    answer(
        &message.target,
        forget_preview(ctx, send_marked(ctx, message, send)),
    )
}

fn answer(target: &str, sent: Result<Sent, Failure>) -> Answer {
    let sent = match sent {
        Ok(sent) => sent,
        Err(Failure::Mark) => {
            return Err((500, "server error: the send could not be marked".into()))
        }
        Err(Failure::Already(text)) => return Err((409, text)),
        Err(Failure::Send(text)) if text.starts_with("Slack refused") => return Err((400, text)),
        Err(Failure::Send(_) | Failure::Json | Failure::NotObject(_)) => {
            return Err((
                502,
                "Slack delivery is uncertain. Check the conversation before you send again.".into(),
            ))
        }
    };
    let mut out = vec![
        ("via", json::s("slack")),
        ("to", json::s(target)),
        ("ts", J::Str(sent.ts)),
    ];
    if !sent.saved {
        out.push((
            "warning",
            json::s(format!(
                "{NOT_SAVED}. Check the conversation before you send again."
            )),
        ));
    }
    Ok(json::obj(vec![("sent", json::obj(out))]))
}

/// Mark, send, then learn from it. Nothing forwards from here.
pub fn send_marked(ctx: &Context, message: &Message, send: Sender) -> Result<Sent, Failure> {
    careerbrew_vault::write_mark::mark();
    let (day, text) = (message.day.as_str(), message.text.as_str());
    let Ok(mark) = pm_learn::mark_send(&ctx.root, day, &message.target, text, message.again) else {
        return Err(Failure::Mark);
    };
    if let Some(finished) = mark.earlier {
        let done = if finished {
            format!("this update was already sent to {} today", message.target)
        } else {
            format!(
                "this update may be sent already: an earlier send did not finish, so check {}",
                message.target
            )
        };
        return Err(Failure::Already(format!(
            "{done}; confirm to send it again (nothing was sent now)"
        )));
    }
    let raw = match send(URL, &message.token, &message.body) {
        Ok(raw) => raw,
        Err(error) => {
            return Err(Failure::Send(format!(
                "Slack could not be reached: {error}"
            )))
        }
    };
    // Python's `json.loads` error reaches the handler's bad-input answer.
    let answer = match serde_json::from_slice::<Value>(&raw) {
        Ok(answer) if answer.is_object() => answer,
        // `resp.get` on a list, a string or a number: Python's handler fails.
        Ok(other) => {
            let kind = match other {
                Value::Array(_) => "list",
                Value::String(_) => "str",
                Value::Bool(_) => "bool",
                Value::Null => "NoneType",
                Value::Number(n) if n.is_f64() => "float",
                _ => "int",
            };
            return Err(Failure::NotObject(kind));
        }
        Err(_) => return Err(Failure::Json),
    };
    if answer.get("ok").and_then(Value::as_bool) != Some(true) {
        let _ = pm_learn::settle_send(&ctx.root, day, &mark.key, &mark.attempt, false);
        let error = answer
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        return Err(Failure::Send(format!(
            "Slack refused the message: {error} (fix: check pm_slack and that the token has chat:write)"
        )));
    }
    let held = |name: &str| answer.get(name).and_then(Value::as_str).unwrap_or("");
    let receipt = pm_learn::Receipt {
        channel: held("channel"),
        ts: held("ts"),
    };
    // The message is out: no failed write below may read as a failed send, and
    // the mark stays. The receipt comes first.
    let learning_failed = || {
        emit(
            ctx,
            "day.source.error",
            &[("source_kind", "pm-sent"), ("error", "OSError")],
        );
    };
    // A send across midnight belongs to the day it arrived.
    let arrived = today(ctx);
    let saved = pm_learn::save_sent(&ctx.root, &arrived, text, Some(&receipt), &ProsePromises);
    if saved.is_err() {
        learning_failed();
    }
    let _ = pm_learn::settle_send(&ctx.root, day, &mark.key, &mark.attempt, true);
    emit(
        ctx,
        "day.pm.send",
        &[("status", "ok"), ("source_kind", "slack")],
    );
    let saved = saved.is_ok();
    // The lesson is extra: a failure here never fails a send that worked.
    if saved && pm_learn::learn_sent(&ctx.root, &arrived, &ProsePromises).is_err() {
        learning_failed();
    }
    Ok(Sent {
        to: message.target.clone(),
        ts: receipt.ts.to_owned(),
        saved,
    })
}
