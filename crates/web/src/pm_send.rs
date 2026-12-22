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
use serde_json::{json, Map, Value};

/// Where the update is posted.
pub const URL: &str = "https://slack.com/api/chat.postMessage";

/// The token a `token:` reference names; None when it does not resolve.
pub type Secret<'a> = &'a dyn Fn(&str) -> Option<String>;
/// One POST with a bearer token. The error is the text the answer shows.
pub type Sender<'a> = &'a mut dyn FnMut(&str, &str, &Value) -> Result<Value, String>;

pub(crate) fn post(ctx: &Context, body: &Map<String, Value>) -> Option<Answer> {
    let network = Transport::from_env();
    let allowed = careerbrew_sources::allowed_hosts().ok()?;
    // Python words a proxy or a host policy refusal.
    if network.proxied("slack.com")
        || careerbrew_sources::http::check_host(URL, allowed.as_deref()).is_err()
    {
        return None;
    }
    let mut send = |url: &str, token: &str, message: &Value| {
        network
            .post_json(
                url,
                &[("Authorization", format!("Bearer {token}"))],
                message,
                allowed.as_deref(),
            )
            .map_err(|error| error.message)
    };
    post_with(
        ctx,
        body,
        &|reference| transport::secret(reference).ok(),
        &mut send,
    )
}

fn refused(message: impl Into<String>) -> Option<Answer> {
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

/// `post` with the token reader and the sender given, so a test counts sends.
pub fn post_with(
    ctx: &Context,
    body: &Map<String, Value>,
    secret: Secret,
    send: Sender,
) -> Option<Answer> {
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
    let target = value("pm_slack")?.as_str()?.trim().to_owned();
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

    // From here a failure answers; it never forwards.
    careerbrew_vault::write_mark::mark();
    let answer = match send(URL, &token, &json!({"channel": target, "text": text})) {
        Ok(answer) => answer,
        Err(error) => return refused(format!("Slack could not be reached: {error}")),
    };
    if answer.get("ok").and_then(Value::as_bool) != Some(true) {
        let error = answer
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        return refused(format!(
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
    // The lesson is extra: a failure here never fails a send that worked.
    if pm_learn::save_sent(&ctx.root, &day, text, Some(&receipt), &ProsePromises)
        .and_then(|()| pm_learn::learn_sent(&ctx.root, &day, &ProsePromises))
        .is_err()
    {
        emit(
            ctx,
            "day.source.error",
            &[("source_kind", "pm-sent"), ("error", "OSError")],
        );
    }
    Some(Ok(json::obj(vec![(
        "sent",
        json::obj(vec![
            ("via", json::s("slack")),
            ("to", json::s(target)),
            ("ts", J::Str(receipt.ts.to_owned())),
        ]),
    )])))
}
