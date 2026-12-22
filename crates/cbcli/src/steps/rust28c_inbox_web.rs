//! `POST /api/inbox/*` and `/api/inbox-group/*` for the native web front
//! (#1280): `server.post`. The front runs this binary for them, as for
//! `GET /api/daylog`. None hands the request to Python, so every check runs
//! before the decision is written. After it, a failure answers 500.
use super::{daylog, daylog_web, Ctx};
use crate::steps::rust16::{inbox_event, inbox_now, inbox_vault};
use crate::{events, registry::Registry, Env};
use careerbrew_day::inbox::{self, cstr, Stop};
use careerbrew_web::acts::{canon_j, unquote};
use careerbrew_web::json::{self, J};
use serde_json::Value;

/// Kinds whose accept stays Python: the owner's browser applies a goal, and
/// the two feed kinds are not ported.
const PYTHON_ACCEPTS: &[&str] = &["goal", "feed-task", "feed-rule"];
const NOT_SAVED: &str = "could not update the inbox (breaks US-74)";

/// The status and, for 200, the body; else the error message.
type Answer = (u16, String);

fn refused(stop: Stop) -> Option<Answer> {
    match stop {
        Stop::Raise {
            class: "InboxError",
            message,
        } => Some((400, message)),
        _ => None,
    }
}

/// `{**head, **daylog_view()}` after the decision's two `daylog.save()` calls.
fn view(ctx: &Ctx, key: &str, head: &J) -> Answer {
    let failed = || {
        (
            500,
            "the decision is saved, but the day log could not be read".to_owned(),
        )
    };
    let saved =
        super::wall_now(ctx).and_then(|wall| daylog::save_today(ctx, wall, false, |_| Some(()))?);
    let Some(view) = saved.and_then(|_| daylog_web::web_daylog()) else {
        return failed();
    };
    let head = json::dumps(head);
    match view.strip_prefix('{') {
        Some(rest) => (200, format!("{{\"{key}\": {head}, {rest}")),
        None => failed(),
    }
}

pub fn web_inbox(path: &str, body: &str) -> Option<Answer> {
    let parts = path.split('/').collect::<Vec<_>>();
    let ["", "api", family, id, action] = parts.as_slice() else {
        return None;
    };
    let group = match *family {
        "inbox" => false,
        "inbox-group" => true,
        _ => return None,
    };
    let accept = *action == "accept";
    if !(accept || *action == "dismiss" || (!group && matches!(*action, "answer" | "reopen"))) {
        return None;
    }
    let id = unquote(id)?;
    let body: Value = serde_json::from_str(body).ok()?;
    let body = body.as_object()?;
    let mut shown = Vec::new();
    if group {
        if body.get("yes") != Some(&Value::Bool(true)) {
            return Some((
                400,
                format!("{action} all decides every suggestion of the group: confirm it (send yes: true)"),
            ));
        }
        let ids = body.get("ids").and_then(Value::as_array).and_then(|ids| {
            ids.iter()
                .map(|id| id.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        });
        match ids {
            Some(ids) if !ids.is_empty() => shown = ids,
            _ => {
                return Some((
                    400,
                    format!("{action} all decides the suggestions you confirmed: send their ids (the group's ids)"),
                ))
            }
        }
    }
    let text = match body.get("text") {
        None => "",
        Some(Value::String(text)) => text,
        Some(_) => return None,
    };

    let env = Env {
        columns: None,
        stdout_is_terminal: false,
        caps: events::Caps::from_env(|key| std::env::var(key).ok()),
    };
    let reg = Registry::load().ok()?;
    let root = env.caps.data_root()?;
    let ctx = Ctx {
        env: &env,
        root,
        reg: &reg,
    };
    // Every refusal of the day log comes before the decision.
    daylog_web::ready()?;
    let root = ctx.root.as_path();
    let (now, utc) = inbox_now(root)?;
    let context = inbox_vault()?;
    let store = context.store();
    if accept {
        let (_, items) = inbox::load(&store, root).ok()?;
        let python = items.iter().any(|item| {
            let chosen = cstr(item, "id").is_some_and(|held| {
                if group {
                    shown.iter().any(|shown| shown == held)
                } else {
                    held == id
                }
            });
            chosen && cstr(item, "kind").is_some_and(|kind| PYTHON_ACCEPTS.contains(&kind))
        });
        if python {
            return None;
        }
    }
    let mut emit = |event: &inbox::Event| inbox_event(&ctx, event);

    if group {
        std::fs::create_dir_all(root.join("day")).ok()?;
        let done = inbox::decide_group(&store, root, &now, utc, &id, accept, &shown, &mut emit);
        let (done, saved) = match done {
            Ok(done) => done,
            Err(stop) => return refused(stop),
        };
        if saved.is_err() {
            return Some((500, NOT_SAVED.into()));
        }
        let failed = done
            .failed
            .into_iter()
            .map(|(id, error)| json::obj(vec![("id", json::s(id)), ("error", json::s(error))]))
            .collect();
        let result = json::obj(vec![
            ("group", json::s(id.clone())),
            ("action", json::s(*action)),
            ("kind", json::s(done.kind)),
            ("decided", J::Int(i64::try_from(done.decided).ok()?)),
            ("failed", J::List(failed)),
            ("left", J::Int(i64::try_from(done.left).ok()?)),
        ]);
        return Some(view(&ctx, "result", &result));
    }

    let decision = match *action {
        "accept" => inbox::Action::Accept,
        "dismiss" => inbox::Action::Dismiss,
        "reopen" => inbox::Action::Reopen,
        _ => inbox::Action::Answer(text),
    };
    let mut plan = match inbox::decide(&store, root, &now, &id, decision) {
        Ok(plan) => plan,
        Err(stop) => return refused(stop),
    };
    let item = canon_j(plan.item(&id)?)?;
    if plan.commit(&mut emit).ok()?.is_err() {
        return Some((500, NOT_SAVED.into()));
    }
    // The locks go before the day log reads the same files.
    drop(plan);
    Some(view(&ctx, "item", &item))
}
