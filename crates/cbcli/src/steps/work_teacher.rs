//! One terminal for the existing growth lane. No background reader or chat history copy.
use super::{rust21, rust30, rust31, Ctx};
use crate::{args::Parsed, Outcome};
use careerbrew_teacher::{daily, seams, teacher, Ctx as Teacher};
use careerbrew_tutor as data;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Duration;
use uuid::Uuid;
use wait_timeout::ChildExt;

pub const COMMANDS: &[&str] = &["work.teacher"];
pub const STEP: super::Step = super::Step {
    id: "work-teacher",
    commands: COMMANDS,
    run,
};

const SET_GOAL: &str = "To start lessons, run careerbrew goals set \"Grow\" --kind grow --topics \"ai engineering\" --minutes 15.";
const ANSWER: &str =
    "Lesson still open. Type Answer: followed by your answer in today's teaching chat.";
const DONE: &str = "Lesson done for today.";

pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name != "work.teacher" {
        return None;
    }
    let message = session(ctx, args).unwrap_or_else(|| {
        "Could not read or save today's lesson. Continue work and check your learning records."
            .into()
    });
    Some(Outcome {
        stdout: format!("{message}\n"),
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

fn session(ctx: &Ctx, args: &Parsed) -> Option<String> {
    let session_id = args.text("session");
    let grade = args.text("grade");
    let request = args.text("change");
    if grade.is_some() && request.is_some() {
        return Some("Change the lesson or grade an answer in separate calls.".into());
    }
    let repo = rust21::repo()?;
    let growth = careerbrew_setup::value::from_canon(&rust30::report(ctx, &repo, false)?);
    if growth["goal"].is_null() {
        return Some(SET_GOAL.into());
    }
    let Some(left) = growth["lane"]["minutes_left"].as_i64() else {
        return Some("No AI lesson for the current study goal.".into());
    };
    if left == 0 {
        return Some(DONE.into());
    }
    if !daily::enabled(&ctx.root).ok()? {
        return Some(
            "Lessons are off. To enable them run careerbrew config set daily_lesson true.".into(),
        );
    }
    let cards = rust21::public_cards(&repo)?;
    let vault = data::context().ok()?;
    let teacher = careerbrew_web::teach_view::daily_context(&vault, repo, cards);
    let Some(pick) = daily::lesson(&teacher, &job_talk).ok()? else {
        return Some("No lesson due today.".into());
    };
    // Serialize the claim and completion across concurrent /work calls. Never
    // hold the lock while launching Orca or waiting for input.
    let lock = careerbrew_vault::lock::acquire_parent(&ctx.root.join(daily::STATE)).ok()?;
    let mut lesson = data::read_json(&ctx.root, daily::STATE, Value::Null).ok()?;
    if lesson["date"] != pick["date"] || lesson["work"] != pick["work"] {
        return None;
    }
    if lesson["done"] == true {
        return Some(DONE.into());
    }
    let current = lesson["session"].as_str();
    if let Some(id) = session_id {
        if current != Some(id) {
            return Some("Use today's teaching chat.".into());
        }
        if let Some(grade) = grade {
            return finish(&teacher, &mut lesson, grade, left);
        }
        if let Some(words) = request {
            if !change(&mut lesson, words, left) {
                return Some("Choose a general engineering topic like Rust ownership or a duration like 10 minutes.".into());
            }
            lesson["opened"] = json!(careerbrew_teacher::stamp(&ctx.root));
            daily::save(&ctx.root, &lesson).ok()?;
        }
        return question(&teacher, &lesson);
    }
    if grade.is_some() || request.is_some() {
        return Some(ANSWER.into());
    }
    if let Some(id) = current {
        let id = id.parse::<Uuid>().ok()?;
        return Some(format!(
            "Lesson already open. Return with claude --resume {id}. If it never started, run {}",
            chat_command(id)
        ));
    }
    let id = Uuid::new_v4();
    lesson["session"] = json!(id.to_string());
    lesson["opened"] = json!(careerbrew_teacher::stamp(&ctx.root));
    lesson["minutes"] = json!(left.min(15));
    let prompt = question(&teacher, &lesson)?;
    daily::save(&ctx.root, &lesson).ok()?;
    drop(lock);
    Some(format!("{prompt}\n{}", launch(id)))
}

fn job_talk(words: &str) -> bool {
    !careerbrew_reports::plan_checks::work_words(words).is_empty()
}

fn topic(words: &str) -> Option<&'static str> {
    daily::TOPICS
        .iter()
        .chain(seams::AI_PATTERNS)
        .copied()
        .find(|name| name.eq_ignore_ascii_case(words))
}

fn change(lesson: &mut Value, words: &str, left: i64) -> bool {
    let lower = words.trim().trim_end_matches('.').to_ascii_lowercase();
    if let Some(duration) = lower.strip_suffix(" minutes") {
        let Some(minutes) = duration.parse::<i64>().ok().filter(|n| *n > 0) else {
            return false;
        };
        lesson["minutes"] = json!(minutes.min(left));
    } else if let Some(name) = lower.strip_prefix("teach me ").and_then(topic) {
        lesson["kind"] = json!("lesson");
        lesson["ref"] = json!(name);
        lesson["title"] = json!(format!("Lesson: {name}"));
        lesson["why"] = json!("You chose this topic.");
    } else {
        return false;
    }
    true
}

fn question(ctx: &Teacher, lesson: &Value) -> Option<String> {
    let minutes = lesson["minutes"].as_i64()?;
    let key = lesson["ref"].as_str()?;
    let work = lesson["work"] == true;
    let text = if lesson["kind"] == "card" {
        let question = lesson["title"].as_str()?;
        if work
            && !data::public::verified(&ctx.root, &ctx.public, &ctx.repo)
                .ok()?
                .iter()
                .any(|card| card["id"] == key && card["question"] == question)
        {
            return None;
        }
        format!("Review ({minutes} minutes)\n{question}")
    } else {
        let pattern = key.split('/').next()?;
        if work && topic(pattern).is_none() {
            return None;
        }
        let title = teacher::lesson_name(&ctx.repo, pattern).ok()?;
        let check = match pattern {
            "Rust ownership" => {
                "Why can a function borrow a String twice but only take ownership of it once?"
                    .into()
            }
            "Rust borrowing" => "Why does a mutable borrow exclude other live borrows?".into(),
            "Rust lifetimes" => "What keeps a returned reference from outliving its source?".into(),
            "SQL indexes" => "When can an index slow a write?".into(),
            "HTTP caching" => "How can a client check whether a cached response is stale?".into(),
            _ => teacher::lesson_check(&ctx.repo, pattern).ok()?,
        };
        format!("{title} ({minutes} minutes)\n{check}")
    };
    if work && job_talk(&text) {
        return None;
    }
    let terms = careerbrew_setup::redaction::terms_for_print(&ctx.root).ok()?;
    Some(
        careerbrew_policy::outputs::redact(&text, &terms)
            .chars()
            .take(1500)
            .collect(),
    )
}

// Only inspect this session's transcript on a grade request. A tool result is
// also a user row in Claude Code, but its content is an array, never typed text.
fn answer_seconds(lesson: &Value) -> Option<i64> {
    let id = lesson["session"]
        .as_str()?
        .parse::<Uuid>()
        .ok()?
        .to_string();
    let since = chrono::DateTime::parse_from_rfc3339(lesson["opened"].as_str()?).ok()?;
    let projects = rust31::host("CLAUDE_CONFIG_DIR", ".claude", "projects");
    for entry in fs::read_dir(projects).ok()? {
        let entry = entry.ok()?;
        if !entry.file_type().ok()?.is_dir() {
            continue;
        }
        let path = entry.path().join(format!("{id}.jsonl"));
        if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        let mut found = None;
        for line in BufReader::new(File::open(path).ok()?).lines() {
            let row: Value = serde_json::from_str(&line.ok()?).ok()?;
            if row["sessionId"] != id
                || row["type"] != "user"
                || row["message"]["role"] != "user"
                || row["isMeta"] == true
                || row["isSidechain"] == true
                || row["isCompactSummary"] == true
                || !row["toolUseResult"].is_null()
                || !row["sourceToolAssistantUUID"].is_null()
            {
                continue;
            }
            let Some(text) = row["message"]["content"].as_str() else {
                continue;
            };
            let at = chrono::DateTime::parse_from_rfc3339(row["timestamp"].as_str()?).ok()?;
            found = text
                .trim()
                .strip_prefix("Answer:")
                .filter(|answer| at >= since && !answer.trim().is_empty())
                .map(|answer| {
                    // The time between turns includes idle time. Only credit
                    // minutes reported by the learner, capped at the budget.
                    answer
                        .trim()
                        .strip_suffix(" minutes)")
                        .and_then(|s| s.rsplit_once('('))
                        .and_then(|(_, n)| n.parse::<u16>().ok())
                        .map_or(0, |minutes| i64::from(minutes) * 60)
                });
        }
        return found;
    }
    None
}

fn finish(ctx: &Teacher, lesson: &mut Value, grade: &str, left: i64) -> Option<String> {
    let Some(seconds) = answer_seconds(lesson).filter(|_| matches!(grade, "confirmed" | "not-yet"))
    else {
        return Some(ANSWER.into());
    };
    question(ctx, lesson)?;
    let minutes = lesson["minutes"].as_i64()?.min(left);
    let confirmed = grade == "confirmed";
    // The append is the source of truth even if saving the daily marker failed.
    if !teacher::today_rows(ctx)
        .ok()?
        .iter()
        .any(|r| r["daily_session"] == lesson["session"])
    {
        daily::complete(
            ctx,
            lesson,
            confirmed,
            seconds.min(minutes.saturating_mul(60)),
        )
        .ok()?;
    }
    lesson["done"] = json!(true);
    daily::save(&ctx.root, lesson).ok()?;
    Some(format!("Lesson done for today: {grade}."))
}

fn chat_command(id: Uuid) -> String {
    // Keep user data, lesson content and the working directory out of shell text.
    let prompt = format!("Run careerbrew work teacher --session {id}. Teach only the printed topic with a short general engineering example. Ask the printed question once. Ask me to type Answer: and my answer. I can append (5 minutes) with my actual time. Stop until I reply. Never read project files or use company examples. For a topic or time request use the same command with --change and the quoted sentence. Only after my Answer: message, explain my result and run the same command with --grade confirmed or --grade not-yet. Never answer for me. Never use teach complete.");
    format!("claude --session-id {id} '{prompt}'")
}

fn launch(id: Uuid) -> String {
    let command = chat_command(id);
    if std::env::var_os("ORCA_AGENT_SESSION_ID").is_none()
        && std::env::var_os("ORCA_TERMINAL_ID").is_none()
    {
        return format!("Open the teaching chat: {command}");
    }
    let available = std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join("claude").is_file()));
    if !available {
        return format!("Claude Code is unavailable. When installed, run {command}");
    }
    let child = Command::new("orca")
        .args([
            "terminal",
            "create",
            "--worktree",
            "current",
            "--title",
            "🟡 AI lessons",
            "--command",
            &command,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let status = match child {
        Ok(mut child) => match child.wait_timeout(Duration::from_secs(5)) {
            Ok(Some(status)) if status.success() => "Teaching terminal requested.",
            Ok(Some(_)) => "Orca could not open the teaching terminal.",
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                "Orca did not confirm the terminal in time."
            }
        },
        Err(_) => "Orca could not start.",
    };
    format!("{status} Chat command: {command}")
}
