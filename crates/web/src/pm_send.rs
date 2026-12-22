//! `POST /api/pm/send` (#1280, `daylog.send_pm`): post the owner's PM update
//! to Slack and learn from it.
//!
//! None hands the request to Python, so every such exit comes before the
//! send. After the send call nothing forwards: Python would post a second
//! message.

use crate::acts::{reads_like_python, text_field};
use crate::json::{self, J};
use crate::views::Answer;
use careerbrew_day::{pm_checks, pm_learn, promises::ProsePromises};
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
}

pub(crate) fn post(ctx: &Context, body: &Map<String, Value>) -> Option<Answer> {
    let network = Transport::from_env();
    let route = Route {
        proxied: network.proxied("slack.com"),
        allowed: careerbrew_sources::allowed_hosts().ok(),
    };
    let secret = |reference: &str| transport::secret(reference).ok();
    let message = match decide(ctx, body, &route, &secret)? {
        Ok(message) => message,
        Err(refusal) => return Some(Err(refusal)),
    };
    let allowed = route.allowed.flatten();
    let mut send = |url: &str, token: &str, sent: &str| {
        network
            .post_text(
                url,
                &[("Authorization", format!("Bearer {token}"))],
                sent,
                allowed.as_deref(),
            )
            .map_err(|error| error.message)
    };
    Some(deliver(ctx, &message, &mut send))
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
/// `evidence.sources_list` orders them. `Some(None)`: no Slack is connected.
fn slack_token(ctx: &Context) -> Option<Option<String>> {
    let store = ctx.store();
    for (file, list) in [
        ("work/sources.yaml", "sources"),
        ("work/connectors.yaml", "connectors"),
    ] {
        let Canon::Map(top) = store
            .read_yaml(&ctx.root.join(file), Canon::Map(Vec::new()), false)
            .ok()?
        else {
            return None;
        };
        let held = |pairs: &[(Canon, Canon)], name: &str| {
            pairs
                .iter()
                .find(|(key, _)| *key == Canon::Str(name.to_owned()))
                .map(|(_, value)| value.clone())
        };
        let rows = match held(&top, list) {
            None => continue,
            Some(Canon::List(rows)) => rows,
            Some(_) => return None,
        };
        for row in rows {
            let Canon::Map(row) = row else {
                return None;
            };
            if held(&row, "kind") == Some(Canon::Str("slack".into())) {
                return match held(&row, "token") {
                    Some(Canon::Str(token)) => Some(Some(token)),
                    _ => None,
                };
            }
        }
    }
    Some(None)
}

/// Everything before the send, and no way to send. None hands the request to
/// Python; an error is the refusal to answer with.
pub fn decide(
    ctx: &Context,
    body: &Map<String, Value>,
    route: &Route,
    secret: Secret,
) -> Option<Result<Message, (u16, String)>> {
    // Python words a proxy or a host policy refusal.
    if route.proxied
        || careerbrew_sources::http::check_host(URL, route.allowed.as_ref()?.as_deref()).is_err()
    {
        return None;
    }
    let sent = text_field(body, "text")?;
    if !reads_like_python(&sent) || sent.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c)) {
        return None;
    }
    let text = sent.trim();
    if text.is_empty() {
        return refused("the update is empty");
    }
    // A plugin or a ranked project changes which words are ticket keys, and a
    // projects file is one the learning step may rewrite differently.
    for file in ["plugins.lock.json", "work/projects.yaml"] {
        if ctx.root.join(file).try_exists().ok()? {
            return None;
        }
    }
    let settings = crate::views::effective_values(ctx)?;
    let value = |name: &str| {
        settings
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    };
    if value("project_priority")?
        .as_array()
        .is_none_or(|rows| !rows.is_empty())
    {
        return None;
    }
    // Python words the refusal of a reference with no link.
    if pm_checks::unlinked_refs(text) > 0 {
        return None;
    }
    pm_learn::rules(&ctx.root, None).ok()?;
    let target = value("pm_slack")?.as_str()?;
    // `str.strip` takes these too, and `trim` does not.
    if target.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c)) {
        return None;
    }
    let target = target.trim().to_owned();
    if target.is_empty() {
        return refused(
            "no Slack destination (fix: careerbrew config set pm_slack <#channel or member id>)",
        );
    }
    let Some(reference) = slack_token(ctx)? else {
        return refused(
            "Slack is not connected (fix: careerbrew connect slack, with a user token that has chat:write)",
        );
    };
    let token = secret(&reference)?;
    let day = crate::token::local_now(ctx).format("%Y-%m-%d").to_string();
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
    }))
}

/// Send a decided message, then learn from it. A failure answers; nothing
/// forwards from here.
pub fn deliver(ctx: &Context, message: &Message, send: Sender) -> Answer {
    let failed = |text: String| Err((400, text));
    careerbrew_vault::write_mark::mark();
    let raw = match send(URL, &message.token, &message.body) {
        Ok(raw) => raw,
        Err(error) => return failed(format!("Slack could not be reached: {error}")),
    };
    // Python's `json.loads` error reaches the handler's bad-input answer.
    let answer = match serde_json::from_slice::<Value>(&raw) {
        Ok(answer) if answer.is_object() => answer,
        Ok(_) => return failed("bad request: the Slack answer is not an object".into()),
        Err(_) => return failed("bad request: Expecting value: line 1 column 1 (char 0)".into()),
    };
    if answer.get("ok").and_then(Value::as_bool) != Some(true) {
        let error = answer
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        return failed(format!(
            "Slack refused the message: {error} (fix: check pm_slack and that the token has chat:write)"
        ));
    }
    emit(
        ctx,
        "day.pm.send",
        &[("status", "ok"), ("source_kind", "slack")],
    );
    let held = |name: &str| answer.get(name).and_then(Value::as_str).unwrap_or("");
    let receipt = pm_learn::Receipt {
        channel: held("channel"),
        ts: held("ts"),
    };
    let (day, text) = (message.day.as_str(), message.text.as_str());
    // The lesson is extra: a failure here never fails a send that worked.
    if pm_learn::save_sent(&ctx.root, day, text, Some(&receipt), &ProsePromises)
        .and_then(|()| pm_learn::learn_sent(&ctx.root, day, &ProsePromises))
        .is_err()
    {
        emit(
            ctx,
            "day.source.error",
            &[("source_kind", "pm-sent"), ("error", "OSError")],
        );
    }
    Ok(json::obj(vec![(
        "sent",
        json::obj(vec![
            ("via", json::s("slack")),
            ("to", json::s(message.target.as_str())),
            ("ts", J::Str(receipt.ts.to_owned())),
        ]),
    )]))
}
