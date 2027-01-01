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
use std::os::unix::fs::MetadataExt;

/// The proposal kind that can open tasks without changing other planner inputs.
const ACCEPTED: &str = "agent-task";
/// Question kinds whose effects the native day view has checked.
const ANSWERED: &[&str] = &["competency", "impact", "memory"];
/// The same words as the web front's, for a change that stopped half-way.
const HALF: &str =
    "server error: the change started but did not finish; check it before you repeat it";
const NOT_SAVED: &str = "could not update the inbox (breaks US-74)";

/// The status and, for 200, the body; else the error message.
type Answer = (u16, String);

fn refused(stop: Stop) -> Option<Answer> {
    match stop {
        Stop::Raise {
            class: "InboxError",
            message,
        } => Some((400, message)),
        Stop::Raise {
            class: "InboxChanged",
            message,
        } => Some((409, message)),
        _ => None,
    }
}

/// A stop after a write never goes to Python: it would decide the rest in a
/// second run.
/// Whether the project a staged source changes keeps the rebuild native. A
/// decision that changes no project does.
fn open_gates(plan: &inbox::Plan<'_>, id: &str) -> Option<bool> {
    let Some(projects) = plan.updated_projects() else {
        return Some(true);
    };
    // A shown row that is gone, or a member of another kind, names no project.
    let Some(name) = plan
        .item(id)
        .and_then(|item| cstr(inbox::get(item, "data")?, "project"))
    else {
        return Some(true);
    };
    let project = inbox::get(inbox::get(&projects, "projects")?, name)?;
    Some(match cstr(project, "kind") {
        None | Some("" | "project" | "promise") => true,
        // Undated prep has no scheduled gate blocks (projects::gate_blocks_in).
        Some("prep") => {
            inbox::get(project, "event_on").is_none() || cstr(project, "event_on").is_some()
        }
        _ => false,
    })
}

fn stopped(stop: Stop) -> Option<Answer> {
    if careerbrew_vault::write_mark::started() {
        return Some((500, HALF.into()));
    }
    refused(stop)
}

/// `{**head, **daylog_view()}` after the decision's two `daylog.save()` calls.
fn view(ctx: &Ctx, key: &str, head: &J, calendar: &daylog_web::DecisionCalendar) -> Answer {
    let failed = || {
        (
            500,
            "the decision is saved, but the day log could not be read".to_owned(),
        )
    };
    let saved =
        daylog::save_web(ctx, calendar.wall, true, &calendar.preview(), |_| Some(())).flatten();
    let Some(view) = saved.and_then(|_| daylog_web::after_inbox_decision(calendar)) else {
        return failed();
    };
    let head = json::dumps(head);
    match view.strip_prefix('{') {
        Some(rest) => (200, format!("{{\"{key}\": {head}, {rest}")),
        None => failed(),
    }
}

pub fn web_inbox(path: &str, body: &str) -> Option<Answer> {
    careerbrew_day::meetings::forget_link();
    let answer = decide(path, body);
    // A damaged calendar names its file, line and repair, as the web server does.
    if let Some(error) = careerbrew_day::meetings::damage::take_problem() {
        return Some((400, error));
    }
    answer.or_else(|| {
        careerbrew_day::meetings::link_was_read().then(|| {
            (
                500,
                careerbrew_day::meetings::link_stop(careerbrew_day::meetings::CalendarRead::Web)
                    .into(),
            )
        })
    })
}

fn decide(path: &str, body: &str) -> Option<Answer> {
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
        reason: Default::default(),
    };
    let root = ctx.root.as_path();
    let clock = || inbox_now(root).ok_or(Stop::Refuse("the inbox decision clock cannot be read"));
    let context = inbox_vault()?;
    let store = context.store();
    let inbox_path = root.join("day/inbox.json");
    let revision = || {
        std::fs::symlink_metadata(&inbox_path).ok().map(|file| {
            (
                file.dev(),
                file.ino(),
                file.len(),
                file.mtime(),
                file.mtime_nsec(),
            )
        })
    };
    let submitted_revision = revision();
    let submitted = inbox::load(&store, root).ok()?.1;
    let calendar = std::cell::RefCell::new(None);
    let check = |items: &[&careerbrew_vault::canon::Canon]| {
        // The inbox lock covers the preflight and the decision. A writer that
        // finished while this request waited may have changed the rebuild input.
        let unavailable = Stop::Refuse("the day log cannot be rebuilt for this inbox decision");
        let changed = || Stop::Raise {
            class: "InboxChanged",
            message: concat!(
                "the inbox changed while this request waited; ",
                "reload Today and review the suggestion again"
            )
            .into(),
        };
        let changed_target = |id: &str, current: Option<&careerbrew_vault::canon::Canon>| {
            submitted.iter().find(|item| cstr(item, "id") == Some(id)) != current
        };
        // A confirmed open row can have changed groups while we waited.
        let target_changed = if group {
            items
                .iter()
                .any(|item| cstr(item, "id").is_some_and(|id| changed_target(id, Some(item))))
        } else {
            changed_target(&id, items.first().copied())
        };
        if target_changed {
            return Err(changed());
        }
        let changes_log = items
            .iter()
            .copied()
            .filter(|item| cstr(item, "status") == Some("open"));
        if accept {
            for item in changes_log.filter(|item| cstr(item, "type") == Some("proposal")) {
                match cstr(item, "kind") {
                    // The rebuild below reads the opened task as the day log does.
                    Some(ACCEPTED | "new-task") => {}
                    Some("source" | "task-done" | "feed-task" | "feed-rule" | "goal") if !group => {
                    }
                    Some("source") => {
                        let data = inbox::get(item, "data").ok_or(unavailable.clone())?;
                        if ["project", "ref"]
                            .iter()
                            .any(|key| cstr(data, key).is_none_or(str::is_empty))
                        {
                            return Err(unavailable);
                        }
                    }
                    Some("plugin") => {
                        let data = inbox::get(item, "data").ok_or(unavailable.clone())?;
                        if cstr(data, "plugin").is_none_or(str::is_empty) {
                            return Err(unavailable);
                        }
                    }
                    _ => return Err(unavailable),
                }
            }
        } else if *action == "answer"
            && changes_log
                .filter(|item| cstr(item, "type") == Some("question"))
                .any(|item| cstr(item, "kind").is_none_or(|kind| !ANSWERED.contains(&kind)))
        {
            return Err(unavailable);
        }
        let Some(snapshot) = daylog_web::ready(&ctx, &context) else {
            return Err(if revision() == submitted_revision {
                unavailable
            } else {
                changed()
            });
        };
        calendar.replace(Some(snapshot));
        Ok(())
    };
    let validate = |plan: &inbox::Plan<'_>, goals: Option<Vec<Value>>| -> Option<()> {
        let utc =
            careerbrew_vault::clock::aware_at(plan.decision_stamp())?.with_timezone(&chrono::Utc);
        let preview = plan.preview(utc).ok()?;
        careerbrew_web::views::canon_to_j(&preview)?;
        super::real::questions_in(&store, root, plan.items(), true)?;
        let tasks = plan.updated_tasks();
        let feed = plan.updated_feed();
        let projects = plan.updated_projects();
        if tasks.is_some() || feed.is_some() || goals.is_some() || projects.is_some() {
            daylog_web::ready_with_changes(
                tasks,
                feed,
                goals,
                projects,
                calendar.borrow().as_ref()?,
            )?;
        }
        Some(())
    };
    // Called once, after each reason to hand over and before the first write.
    let fetch = || -> Option<()> {
        let wall = calendar.borrow().as_ref()?.wall;
        let whole = daylog_web::fetch(&ctx, &context, wall)?;
        calendar.replace(Some(whole));
        Some(())
    };
    careerbrew_vault::write_mark::reset();
    let mut emit = |event: &inbox::Event| inbox_event(&ctx, event);

    if group {
        std::fs::create_dir_all(root.join("day")).ok()?;
        let done = inbox::decide_group_checked(
            &store,
            root,
            clock,
            &id,
            accept,
            &shown,
            |_| Ok(()), // The web page confirms the intersection with the shown ids.
            check,
            |plan| {
                if !shown.iter().all(|id| open_gates(plan, id) == Some(true)) {
                    return Err(Stop::Refuse("a source that could change a prep gate"));
                }
                validate(plan, None)
                    .and_then(|()| fetch())
                    .ok_or(Stop::Refuse("the group result cannot rebuild the day log"))
            },
            &mut emit,
            None,
        );
        let (done, saved) = match done {
            Ok(done) => done,
            Err(stop) => return stopped(stop),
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
        return Some(view(&ctx, "result", &result, calendar.borrow().as_ref()?));
    }

    let decision = match *action {
        "accept" => inbox::Action::AcceptWeb,
        "dismiss" => inbox::Action::Dismiss,
        "reopen" => inbox::Action::Reopen,
        _ => inbox::Action::Answer(text),
    };
    let stamp = || clock().map(|(stamp, _)| stamp);
    let mut plan = match inbox::decide_checked(&store, root, stamp, &id, decision, |item| {
        check(item.as_slice())
    }) {
        Ok(plan) => plan,
        Err(stop) => return stopped(stop),
    };
    let item = plan.item(&id)?;
    if !open_gates(&plan, &id)? {
        return None;
    }
    // A goal's preview plans the day, so it needs the whole calendar.
    if plan.accepted_goal().is_none() {
        validate(&plan, None)?;
    }
    fetch()?;
    let goal = if let Some(proposal) = plan.accepted_goal() {
        let repo = crate::steps::rust21::repo()?;
        Some(careerbrew_web::goals_act::prepare_inbox_goal(
            &context,
            &repo,
            proposal,
            Some(&calendar.borrow().as_ref()?.calendar),
        )?)
    } else {
        None
    };
    if let Some(goal) = &goal {
        validate(&plan, Some(goal.goals()))?;
    }
    let item = canon_j(item)?;
    if let Some(goal) = goal {
        if let Err(error) = goal.save(&context) {
            return Some(error);
        }
    }
    if plan.commit(&mut emit).ok()?.is_err() {
        return Some((500, NOT_SAVED.into()));
    }
    // The locks go before the day log reads the same files.
    drop(plan);
    Some(view(&ctx, "item", &item, &calendar.into_inner()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No run from outside reaches a stop after a write, so the rule is
    /// checked here.
    #[test]
    fn a_stop_after_a_write_answers_500_and_never_forwards() {
        let stop = || Stop::Raise {
            class: "InboxError",
            message: "synthetic".into(),
        };
        careerbrew_vault::write_mark::reset();
        assert_eq!(stopped(stop()), Some((400, "synthetic".into())));
        assert_eq!(stopped(Stop::Refuse("synthetic")), None);
        careerbrew_vault::write_mark::mark();
        assert_eq!(stopped(stop()), Some((500, HALF.into())));
        assert_eq!(stopped(Stop::Refuse("synthetic")), Some((500, HALF.into())));
    }
}
