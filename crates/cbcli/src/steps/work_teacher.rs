//! One terminal for the existing growth lane. No background reader or chat history copy.
use super::{rust21, rust31, work_measure_changes, work_study, Ctx};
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
    "Lesson still open. Type Answer: followed by your answer in today's terminal teaching chat.";
const DONE: &str = "Lesson done for today.";
const EXPIRED: &str = "Answer not saved. Use today's teaching chat. Run careerbrew work teacher.";
const DAILY: &str = "Check teach/daily.json for damage or permissions, then retry work teacher.";
const PICK: &str = "Check machine.yaml, teach/daily.json, goals.yaml, settings.yaml, the tutor records and your card decks in tutor/decks/, then retry work teacher.";
const PROJECTS: &str =
    "Answer not saved. Check access to the Claude Code projects folder, then retry the grade.";
const QUESTION: &str =
    "Check teach/daily.json and knowledge/cards for a permitted question, then retry.";
type Reply = Result<String, &'static str>;

pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name != "work.teacher" {
        return None;
    }
    let (stdout, stderr, code) = match session(ctx, args) {
        Ok(message) => (format!("{message}\n"), String::new(), 0),
        Err(reason) => (String::new(), format!("{reason}\n"), 1),
    };
    Some(Outcome {
        stdout,
        stderr,
        code,
        emit_event: true,
    })
}

fn session(ctx: &Ctx, args: &Parsed) -> Reply {
    let session_id = args.text("session");
    let grade = args.text("grade");
    let request = args.text("change");
    if grade.is_some() && request.is_some() {
        return Err("Change the lesson or grade an answer in separate calls.");
    }
    // An answer belongs to the saved question, even when the goal or today's
    // remaining budget has changed. Never pick a new lesson during grading.
    let left = if grade.is_none() {
        let now = careerbrew_teacher::now_local(&ctx.root);
        let Some(lane) = careerbrew_projects::growth::work_lane(&ctx.root, now).map_err(|_| {
            // Diagnose only on failure. Never relay parser errors containing saved text.
            if careerbrew_teacher::read_jsonl(&ctx.root, "teach/steps.jsonl").is_err() {
                "Check teach/steps.jsonl and retry work teacher."
            } else if data::read_yaml(&ctx.root, "machine.yaml", json!({})).is_err() {
                "Check machine.yaml and retry work teacher."
            } else {
                "Check goals.yaml and retry work teacher."
            }
        })?
        else {
            return Ok(SET_GOAL.into());
        };
        let lane = careerbrew_setup::value::from_canon(&lane);
        let Some(left) = lane["minutes_left"].as_i64() else {
            return Ok("No AI lesson for the current study goal.".into());
        };
        if left == 0 {
            return Ok(DONE.into());
        }
        left
    } else {
        0
    };
    if !daily::work_enabled(&ctx.root)
        .map_err(|_| "Check daily_lesson in settings.yaml, then retry.")?
    {
        let note = if grade.is_some() {
            " No answer saved."
        } else {
            ""
        };
        return Ok(format!(
            "Lessons are off.{note} To enable them run careerbrew config set daily_lesson true."
        ));
    }
    if session_id.is_none()
        && grade.is_none()
        && request.is_none()
        && work_study::graded_today(&ctx.root)
            .map_err(|_| "Check tutor/attempts.jsonl and retry work teacher.")?
    {
        return Ok(DONE.into());
    }
    let repo =
        rust21::repo().ok_or("Check CAREERBREW_NATIVE_REPO and retry with an absolute path.")?;
    let cards = rust21::public_cards(&repo)
        .ok_or("Set CAREERBREW_PUBLIC_CARDS to knowledge/cards and retry.")?;
    let vault =
        data::context().map_err(|_| "Check access to the data folder and retry work teacher.")?;
    let teacher = careerbrew_web::teach_view::daily_context(&vault, repo, cards);
    // Resolve a public change outside the daily lock, only on first launch.
    // A concurrent launcher still has to win the session claim below.
    let change_lesson = if grade.is_none() {
        let Some(pick) = daily::pick(&teacher, &job_talk).map_err(|_| PICK)? else {
            return Ok("No lesson due today.".into());
        };
        if pick["unsaved"] == true {
            return Ok(format!(
                "{}\n{}",
                pick["title"].as_str().unwrap_or_default(),
                pick["why"].as_str().unwrap_or_default()
            ));
        }
        if session_id.is_none()
            && request.is_none()
            && pick["session"].is_null()
            && pick["work"] == false
            && pick["kind"] != "mistake"
            && pick["reminded"] != true
        {
            work_measure_changes::lesson(&teacher.repo, &ctx.root, &pick)
        } else {
            None
        }
    } else {
        None
    };
    // Read the sentence as data before locking the daily record.
    let mut sentence = String::new();
    let request = if request == Some("-") {
        std::io::stdin()
            .read_line(&mut sentence)
            .map_err(|_| "Send one sentence on standard input and retry --change -.")?;
        Some(sentence.as_str())
    } else {
        request
    };
    // Serialize the claim and completion across concurrent /work calls.
    let lock =
        careerbrew_vault::lock::acquire_parent(&ctx.root.join(daily::STATE)).map_err(|_| DAILY)?;
    let mut lesson =
        careerbrew_teacher::read_json(&ctx.root, daily::STATE, Value::Null).map_err(|_| DAILY)?;
    let work = careerbrew_teacher::study::corporate(&teacher)
        .map_err(|_| "Check the role in machine.yaml and retry.")?;
    if lesson["date"] != careerbrew_teacher::today(&ctx.root).to_string() || lesson["work"] != work
    {
        return Ok(EXPIRED.into());
    }
    let current = lesson["session"].as_str();
    if session_id.is_some() && session_id != current {
        return Ok(EXPIRED.into());
    }
    if lesson["done"] == true {
        return Ok(DONE.into());
    }
    if let Some(grade) = grade {
        if session_id.is_none() {
            return Ok(ANSWER.into());
        }
        return finish(&teacher, &mut lesson, grade);
    }
    if session_id.is_some() {
        if let Some(words) = request {
            if !change(&mut lesson, words, left) {
                return Ok("Which engineering topic or how many minutes would you like?".into());
            }
            lesson["opened"] = json!(careerbrew_teacher::stamp(&ctx.root));
        }
        let prompt = question(&teacher, &lesson, true).ok_or(QUESTION)?;
        if request.is_some() || lesson["started"] != true {
            lesson["started"] = json!(true);
            daily::save(&ctx.root, &lesson).map_err(|_| DAILY)?;
        }
        return Ok(prompt);
    }
    if request.is_some() {
        return Ok(ANSWER.into());
    }
    if let Some(id) = current {
        let id = id.parse::<Uuid>().map_err(|_| DAILY)?;
        return Ok(if lesson["started"] == true {
            format!("Lesson already open. Return with claude --resume {id}.")
        } else {
            format!("The lesson chat has not asked its question yet. Look for the AI lessons tab. No tab there? Run {}", chat_command(id))
        });
    }
    let id = Uuid::new_v4();
    lesson["session"] = json!(id.to_string());
    lesson["opened"] = json!(careerbrew_teacher::stamp(&ctx.root));
    lesson["minutes"] = json!(left.min(15));
    if let Some((commit, name)) = change_lesson.filter(|_| !work && lesson["reminded"] != true) {
        lesson["kind"] = json!("lesson");
        lesson["ref"] = json!(name);
        lesson["title"] = json!(format!("Lesson: {name}"));
        lesson["why"] = json!("A recent public change used this idea.");
        lesson["from_change"] = json!(true);
        lesson["minutes"] = json!(left.min(5));
        if lesson["taught_changes"].is_null() {
            lesson["taught_changes"] = json!([]);
        }
        lesson["taught_changes"]
            .as_array_mut()
            .ok_or(DAILY)?
            .push(json!(commit));
    }
    let prompt = question(&teacher, &lesson, false).ok_or(QUESTION)?;
    daily::save(&ctx.root, &lesson).map_err(|_| DAILY)?;
    drop(lock);
    Ok(format!("{prompt}\n{}", launch(id)))
}

fn job_talk(words: &str) -> bool {
    !careerbrew_reports::plan_checks::work_words(words).is_empty()
}

fn topic(words: &str) -> Option<&'static str> {
    if words == "rust's ownership" {
        return Some("Rust ownership");
    }
    daily::TOPICS
        .iter()
        .chain(seams::AI_PATTERNS)
        .copied()
        .find(|name| name.eq_ignore_ascii_case(words))
}

fn change(lesson: &mut Value, words: &str, left: i64) -> bool {
    let lower = words
        .trim()
        .trim_end_matches(['.', '?', '!'])
        .to_ascii_lowercase();
    let duration = lower
        .strip_prefix("i have ")
        .or_else(|| lower.strip_prefix("make it "))
        .unwrap_or(&lower);
    if let Some(duration) = duration
        .strip_suffix(" minutes")
        .or_else(|| duration.strip_suffix(" minute"))
    {
        let Some(minutes) = duration.parse::<i64>().ok().filter(|n| *n > 0) else {
            return false;
        };
        lesson["minutes"] = json!(minutes.min(left));
    } else if let Some(name) = ["teach me ", "can we study ", "let's study ", "switch to "]
        .iter()
        .find_map(|prefix| lower.strip_prefix(*prefix).and_then(topic))
    {
        lesson["kind"] = json!("lesson");
        lesson["ref"] = json!(name);
        lesson["title"] = json!(format!("Lesson: {name}"));
        lesson["why"] = json!("You chose this topic.");
        lesson["from_change"] = json!(false);
    } else {
        return false;
    }
    true
}

fn question(ctx: &Teacher, lesson: &Value, for_chat: bool) -> Option<String> {
    let minutes = lesson["minutes"].as_i64()?;
    let key = lesson["ref"].as_str()?;
    let work = lesson["work"] == true;
    let text = if lesson["kind"] == "card" {
        let question = lesson["title"].as_str()?;
        let card = if work {
            data::public::verified(&ctx.root, &ctx.public, &ctx.repo)
                .ok()?
                .into_iter()
                .find(|card| card["id"] == key)?
        } else {
            data::cards::all_cards(&ctx.root, &ctx.public)
                .ok()?
                .remove(key)?
        };
        if card["question"] != question {
            return None;
        }
        let mut review = format!("Review ({minutes} minutes)\n{question}");
        if let Some(answer) = card["answer"]
            .as_str()
            .filter(|answer| for_chat && (!work || !job_talk(answer)))
        {
            review.push_str(&format!(
                "\nReference for the check after the answer: {answer}"
            ));
        }
        review
    } else {
        let pattern = key.split('/').next()?;
        if work && topic(pattern).is_none() {
            return None;
        }
        let title = teacher::lesson_name(&ctx.repo, pattern).ok()?;
        let check = match pattern {
            _ if lesson["from_change"] == true && !work => {
                work_measure_changes::check(pattern)?.to_owned()
            }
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
    let safe = careerbrew_policy::outputs::redact(&text, &terms);
    Some(careerbrew_policy::outputs::cut(&safe, 1500, &terms))
}

// Read only this session, once, when the teaching chat requests a grade.
fn answer_seconds(lesson: &Value) -> Result<Option<i64>, &'static str> {
    let id = lesson["session"]
        .as_str()
        .ok_or(DAILY)?
        .parse::<Uuid>()
        .map_err(|_| DAILY)?
        .to_string();
    let since = lesson["opened"]
        .as_str()
        .and_then(careerbrew_vault::clock::aware_at)
        .ok_or(DAILY)?;
    let projects = rust31::host("CLAUDE_CONFIG_DIR", ".claude", "projects");
    let entries = match fs::read_dir(projects) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(PROJECTS),
    };
    for entry in entries {
        let entry = entry.map_err(|_| PROJECTS)?;
        if !entry.file_type().map_err(|_| PROJECTS)?.is_dir() {
            continue;
        }
        let path = entry.path().join(format!("{id}.jsonl"));
        match path.symlink_metadata() {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(meta) if meta.is_file() => (),
            _ => return Err(PROJECTS),
        }
        let mut found = None;
        let file = File::open(path).map_err(|_| PROJECTS)?;
        for line in BufReader::new(file).split(b'\n') {
            let Ok(row) = serde_json::from_slice::<Value>(&line.map_err(|_| PROJECTS)?) else {
                continue;
            };
            if row["sessionId"] != id || !human(&row) {
                continue;
            }
            let Some(text) = row["message"]["content"].as_str() else {
                continue;
            };
            let Some(at) = row["timestamp"]
                .as_str()
                .and_then(careerbrew_vault::clock::aware_at)
            else {
                continue;
            };
            found = text
                .trim()
                .strip_prefix("Answer:")
                .filter(|answer| at >= since && !answer.trim().is_empty())
                .map(|answer| {
                    // Never count time spent waiting between turns.
                    answer
                        .trim()
                        .strip_suffix(" minutes)")
                        .and_then(|s| s.rsplit_once('('))
                        .and_then(|(_, n)| n.parse::<u16>().ok())
                        .map_or(0, |minutes| i64::from(minutes) * 60)
                })
                .or(found);
        }
        return Ok(found);
    }
    Ok(None)
}

fn human(row: &Value) -> bool {
    row["type"] == "user"
        && row["message"]["role"] == "user"
        && row["entrypoint"] == "cli"
        && row["origin"]["kind"] == "human"
        && matches!(row["promptSource"].as_str(), Some("typed" | "queued"))
        && row["isMeta"] != true
        && row["isSidechain"] != true
        && row["isCompactSummary"] != true
        && row["toolUseResult"].is_null()
        && row["sourceToolAssistantUUID"].is_null()
}

fn finish(ctx: &Teacher, lesson: &mut Value, grade: &str) -> Reply {
    let Some(seconds) = answer_seconds(lesson)? else {
        return Ok(ANSWER.into());
    };
    question(ctx, lesson, false).ok_or(QUESTION)?;
    let minutes = lesson["minutes"].as_i64().ok_or(DAILY)?;
    let confirmed = grade == "confirmed";
    // The append is the source of truth even if saving the daily marker failed.
    if !teacher::today_rows(ctx)
        .map_err(|_| "Check teach/steps.jsonl and retry the grade.")?
        .iter()
        .any(|r| r["daily_session"] == lesson["session"])
    {
        daily::complete(ctx, lesson, confirmed, seconds.min(minutes.saturating_mul(60)))
            .map_err(|_| "Check teach/steps.jsonl, teach/state.json and the tutor records before retrying the grade.")?;
    }
    lesson["done"] = json!(true);
    daily::save(&ctx.root, lesson).map_err(|_| DAILY)?;
    Ok(format!("Lesson done for today: {grade}."))
}

fn chat_command(id: Uuid) -> String {
    // Keep user data, lesson content and the working directory out of shell text.
    let prompt = format!("Run careerbrew work teacher --session {id}. For Review: Ask the card first without hints. Keep the reference hidden until I answer, then check and teach. Teach new topics first with a short general engineering example, then ask the printed question. Ask once. Ask me to type Answer: and my answer. I can append (5 minutes) with my actual time. Stop until I reply. Never read project files or use company examples. For a topic or time request use the same command with --change - and send the sentence on standard input. Never put the sentence in shell code. Only after my Answer: message, explain my result and run the same command with --grade confirmed or --grade not-yet. Never answer for me. Never use teach complete.");
    format!("claude --session-id {id} '{prompt}'")
}

fn launch(id: Uuid) -> String {
    let command = chat_command(id);
    if std::env::var_os("ORCA_AGENT_SESSION_ID").is_none()
        && std::env::var_os("ORCA_TERMINAL_HANDLE").is_none()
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
