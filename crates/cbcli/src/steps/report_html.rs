//! `__report-html`: the run page `scripts/report-html.sh` and
//! `scripts/checkup.sh` ask for (`report.html_page`, `runs.repo_checkup` and
//! `runs.from_log`), so the scripts need no Python.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::run_page::{self, Item};
use crate::registry::Json;
use careerbrew_vault::canon::Canon;

const MAX_NEXT: usize = 12;

#[derive(Default)]
struct Run {
    run: &'static str,
    title: String,
    personal: bool,
    failed: bool,
    verdict: String,
    done: Vec<Item>,
    blockers: Vec<Item>,
    next: Vec<Item>,
    counts: Vec<(&'static str, i64)>,
    commands: Vec<String>,
    logs: Vec<(String, String)>,
}

impl Run {
    fn status(&self) -> &'static str {
        if self.blockers.is_empty() && !self.failed {
            "ok"
        } else {
            "blocked"
        }
    }
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

macro_rules! pattern {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| re($text));
    };
}

pattern!(BACKTICKED, r"`([^`]+)`");
pattern!(FIX, r"fix:\s*(?:run\s+)?([^()]+)");
pattern!(
    SKILL_ITEM,
    r"^  (dirty|do-not-stage|worktree|stash|unpushed|branch|pr|unknown) +(\S.*)$"
);
pattern!(
    LANDED,
    r"^- branch (\S+): (likely landed \(\d+% of its added lines are on \S+\))"
);
pattern!(RETIRED, r"^\(retired: branch (\S+) matches tag archive/");
pattern!(
    RETIRE,
    r"^- branch (\S+): .*never pushed \(if its work landed elsewhere, retire it: (git tag archive/\S+ \S+)\)$"
);
pattern!(
    OPEN_PR,
    r"(?m)^OPEN\s+#(\d+) (.*?) \(branch [^\n]*\n\s+next: (.+)$"
);
pattern!(PR_NUMBER, r"^#(\d+)");
pattern!(WORKTREE, r" \[([^\]]+)\]");
pattern!(UNCOMMITTED, r"(\d+) uncommitted file");
pattern!(CACHED, r"(?m)^check\.sh: \S+ cached");
pattern!(STEP_FAILED, r"step '([^']+)' failed");
pattern!(
    HOSTED,
    r"(?m)^hosted-gate: (.*?)-> (?:read it|fix|wait): (.+)$"
);
pattern!(BROKEN, r#"(?m)^\s*(\d+)\s+"story":"([^"]+)""#);
pattern!(AUDIT, r"-> run it: (.+)");
pattern!(ANSI, r"\x1b\[[0-9;]*[A-Za-z]");
pattern!(SECTION, r"^(?:==|##) (.*)$");
pattern!(FAILED, r"FAIL|✗|not ok|[Ff]ailed");
pattern!(NEXT, r"^\s*(?:->|Next:)\s*");
pattern!(ISO_DAY, r"\b\d{4}-\d{2}-\d{2}\b");

fn item(label: impl Into<String>, id: impl Into<String>) -> Item {
    Item {
        label: label.into(),
        id: id.into(),
        ..Item::default()
    }
}

trait With {
    fn evidence(self, text: impl Into<String>) -> Item;
    fn why(self, text: impl Into<String>) -> Item;
    fn command(self, text: impl Into<String>) -> Item;
}

impl With for Item {
    fn evidence(mut self, text: impl Into<String>) -> Item {
        self.evidence = text.into();
        self
    }

    fn why(mut self, text: impl Into<String>) -> Item {
        self.why = text.into();
        self
    }

    fn command(mut self, text: impl Into<String>) -> Item {
        self.command = text.into();
        self
    }
}

/// The first backticked command in a sentence, or the text after "fix:".
fn command_in(text: &str) -> String {
    if let Some(found) = BACKTICKED.captures(text) {
        return found[1].trim().to_owned();
    }
    FIX.captures(text).map_or_else(String::new, |found| {
        found[1].trim().trim_end_matches('.').to_owned()
    })
}

fn after<'a>(text: &'a str, prefix: &'a str) -> impl Iterator<Item = &'a str> {
    text.lines()
        .filter_map(move |line| line.strip_prefix(prefix).map(str::trim))
}

fn last_line(text: &str) -> &str {
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
}

/// A file's text as Python reads it: bad bytes replaced, every line end `\n`.
fn text_of(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(super::rust28b2_collect::universal(
        &String::from_utf8_lossy(&bytes),
    ))
}

/// A section file that may be absent.
fn read(path: &Path) -> String {
    text_of(path).unwrap_or_default()
}

/// The branch a wrap-up skill item names, when `known` holds it.
fn branch_in<'a>(kind: &str, text: &'a str, known: &BTreeSet<String>) -> Option<&'a str> {
    let name = match kind {
        "branch" => text.split(':').next()?.trim(),
        "worktree" => {
            let dirty = UNCOMMITTED
                .captures(text)
                .is_some_and(|d| !d[1].trim_start_matches('0').is_empty());
            // Uncommitted files are work, whatever the branch.
            if dirty {
                return None;
            }
            WORKTREE.captures(text)?.get(1)?.as_str()
        }
        _ => return None,
    };
    known.contains(name).then_some(name)
}

/// The exact command to pick up one open work item the wrap-up skill listed.
fn continue_command(kind: &str, text: &str, fallback: &str) -> String {
    let head = |mark: &str| text.split(mark).next().unwrap_or("").trim().to_owned();
    match kind {
        "pr" => PR_NUMBER.captures(text).map_or_else(
            || fallback.to_owned(),
            |found| format!("gh pr checkout {}", &found[1]),
        ),
        "branch" => format!("git switch {}", head(":")),
        "worktree" => format!("cd {}", head(" [")),
        "stash" => "git stash list".to_owned(),
        "dirty" | "do-not-stage" | "unpushed" => "git status".to_owned(),
        // The skill could not check: `gh` is missing or signed out, or a fetch failed.
        "unknown" if text.starts_with("gh") => "gh auth status".to_owned(),
        "unknown" => "git fetch".to_owned(),
        _ => fallback.to_owned(),
    }
}

/// One section log of `scripts/checkup.sh`.
struct Part {
    id: String,
    title: String,
    command: String,
    text: String,
    code: i64,
}

#[derive(Default)]
struct Checkup {
    run: Run,
    first: Vec<Item>,
    later: Vec<Item>,
    open_prs: usize,
    landed: BTreeMap<String, String>,
    retired: BTreeSet<String>,
}

impl Checkup {
    fn done(&mut self, label: impl Into<String>, part: &Part, evidence: impl Into<String>) {
        let done = item(label, part.id.clone())
            .evidence(evidence)
            .command(part.command.clone());
        self.run.done.push(done);
    }

    fn block(&mut self, label: impl Into<String>, id: &str, why: impl Into<String>, fix: &str) {
        let blocker = item(label, id).why(why).command(fix);
        self.run.blockers.push(blocker);
    }

    fn open_prs(&mut self, part: &Part) {
        let prs: Vec<_> = OPEN_PR.captures_iter(&part.text).collect();
        self.open_prs = prs.len();
        let last = last_line(&part.text);
        if part.code == 0 {
            self.done("No open pull requests", part, last);
        } else if let Some(first) = prs.first() {
            let numbers: Vec<String> = prs.iter().map(|pr| format!("#{}", &pr[1])).collect();
            let count = prs.len();
            self.done(
                format!("Listed {count} open pull request(s)"),
                part,
                numbers.join(", "),
            );
            self.block(
                format!("{count} open pull request(s) to finish first"),
                &part.id,
                "new work waits until open pull requests merge (open work first)",
                &format!("gh pr checkout {}", &first[1]),
            );
            for pr in &prs {
                let (n, title, step) = (&pr[1], &pr[2], &pr[3]);
                let todo = item(
                    format!("Finish PR #{n} ({title}): {step}"),
                    format!("pr-{n}"),
                );
                self.first.push(todo.command(format!("gh pr checkout {n}")));
            }
        } else {
            let line = part
                .text
                .lines()
                .find(|line| line.starts_with("FAIL"))
                .unwrap_or(last);
            let fix = Some(command_in(line)).filter(|fix| !fix.is_empty());
            self.block(
                "Open pull requests could not be listed",
                &part.id,
                line.strip_prefix("FAIL").unwrap_or(line).trim(),
                fix.as_deref().unwrap_or("gh auth status"),
            );
        }
    }

    fn open_work_skill(&mut self, part: &Part) {
        let listed: Vec<(String, String)> = part
            .text
            .lines()
            .filter_map(|line| SKILL_ITEM.captures(line))
            .map(|found| (found[1].to_owned(), found[2].trim().to_owned()))
            .collect();
        let found: Vec<&(String, String)> = listed
            .iter()
            .filter(|(kind, text)| branch_in(kind, text, &self.retired).is_none())
            .collect();
        let last = last_line(&part.text);
        if !listed.is_empty() && found.is_empty() {
            let names: Vec<&str> = self.retired.iter().map(String::as_str).collect();
            let evidence = names.join(", ");
            let label = format!("No open work: {} item(s) on retired branches", listed.len());
            self.done(label, part, evidence);
        } else if !found.is_empty() {
            let mut kinds: Vec<(&str, usize)> = Vec::new();
            for (kind, _) in &found {
                match kinds.iter_mut().find(|(have, _)| have == kind) {
                    Some(row) => row.1 += 1,
                    None => kinds.push((kind, 1)),
                }
            }
            let kinds: Vec<String> = kinds.iter().map(|(k, n)| format!("{n} {k}")).collect();
            let label = format!("Listed {} open work item(s)", found.len());
            self.done(label, part, kinds.join(", "));
            let landed: BTreeSet<String> = self.landed.keys().cloned().collect();
            let mut steps = Vec::new();
            for (n, (kind, text)) in found.iter().enumerate() {
                let id = format!("{}-{}", part.id, n + 1);
                if let Some(branch) = branch_in(kind, text, &landed) {
                    let what = if kind == "branch" {
                        let name = text.split(':').next().unwrap_or("");
                        format!("{name}: {}", self.landed[branch])
                    } else {
                        format!("{}]: likely landed", text.split(']').next().unwrap_or(""))
                    };
                    let clean = item(format!("Clean up: {kind} {what}"), id);
                    self.later
                        .push(clean.command(format!("git log --oneline main..{branch}")));
                } else {
                    let step = item(format!("Continue: {kind} {text}"), id);
                    steps.push(step.command(continue_command(kind, text, &part.command)));
                }
            }
            if let Some(command) = steps.first().map(|step| step.command.clone()) {
                self.block(
                    format!("{} open work item(s) to finish first", steps.len()),
                    &part.id,
                    "continue open work before new work: finish, or wrap it up as a draft PR",
                    &command,
                );
            }
            self.first.extend(steps);
        } else if part.code != 0 {
            self.block(
                "Open work could not be checked",
                &part.id,
                last,
                &part.command,
            );
        } else if part.text.contains("wrap-up skill not installed") {
            let done = item(
                "Wrap-up skill not installed: showed git status only",
                &*part.id,
            )
            .evidence(last)
            .command("git status --short");
            self.run.done.push(done);
        } else {
            self.done("No open work (wrap-up skill)", part, last);
        }
    }

    fn open_work(&mut self, part: &Part) {
        let items: Vec<&str> = after(&part.text, "- ").collect();
        let last = last_line(&part.text);
        if items.is_empty() {
            self.done("No open work", part, last);
            return;
        }
        self.done(
            format!("Listed {} open work item(s)", items.len()),
            part,
            last,
        );
        let rows: Vec<(usize, &str, String)> = items
            .iter()
            .enumerate()
            .map(|(n, text)| (n + 1, *text, format!("- {text}")))
            .collect();
        let open: Vec<_> = rows
            .iter()
            .filter(|(_, _, line)| !LANDED.is_match(line))
            .collect();
        for (n, text, _) in &open {
            let step = item(format!("Continue: {text}"), format!("{}-{n}", part.id));
            self.first.push(step.command(part.command.clone()));
        }
        let shown: BTreeSet<String> = self.later.iter().map(|i| i.command.clone()).collect();
        for (n, _, line) in &rows {
            if let Some(found) = LANDED.captures(line) {
                let command = format!("git log --oneline main..{}", &found[1]);
                if !shown.contains(&command) {
                    let label = format!("Clean up: branch {}: {}", &found[1], &found[2]);
                    self.later
                        .push(item(label, format!("{}-{n}", part.id)).command(command));
                }
            }
            if let Some(found) = RETIRE.captures(line) {
                let label = format!(
                    "Retire: branch {} (only if its work landed elsewhere)",
                    &found[1]
                );
                let retire = item(label, format!("{}-retire-{n}", part.id));
                self.later.push(retire.command(&found[2]));
            }
        }
        if part.code != 0 && !open.is_empty() {
            self.block(
                format!("{} open work item(s) to finish first", open.len()),
                &part.id,
                "continue open work before new work: finish, or wrap it up as a draft PR",
                &part.command,
            );
        }
    }

    fn health(&mut self, part: &Part) {
        let ok = after(&part.text, "ok ").count();
        let failed: Vec<&str> = after(&part.text, "FAIL").collect();
        self.done(
            format!("Health: {ok} check(s) ok"),
            part,
            format!("{ok} ok, {} failed", failed.len()),
        );
        for (n, line) in failed.iter().enumerate() {
            let (what, fix) = line.split_once("-> fix:").unwrap_or((line, ""));
            let fix = Some(fix.trim()).filter(|fix| !fix.is_empty());
            self.block(
                format!("Health: {}", what.trim()),
                &format!("health-{}", n + 1),
                "a health check failed",
                fix.unwrap_or(&part.command),
            );
        }
    }

    fn gate(&mut self, part: &Part) {
        let last = last_line(&part.text);
        if part.code == 0 {
            let evidence = if last.starts_with("hosted-gate:") {
                last.to_owned()
            } else {
                let cached = CACHED.find_iter(&part.text).count();
                format!("{last} ({cached} step(s) cached)")
            };
            self.done("Gate passed", part, evidence);
            return;
        }
        // A failed run comes first in hosted-gate.sh's output, so its log
        // command wins over a wait.
        let hosted = HOSTED.captures(&part.text);
        let fix = hosted.as_ref().map_or("scripts/check.sh", |found| {
            found.get(2).map_or("", |m| m.as_str().trim())
        });
        let pending = hosted
            .as_ref()
            .is_some_and(|found| found[1].contains(" pending: "));
        let label = if pending {
            "Gate pending on main's tip"
        } else {
            "Gate failed"
        };
        let why = STEP_FAILED.captures(&part.text).map_or_else(
            || last.to_owned(),
            |found| format!("step {} failed (its output is under Details)", &found[1]),
        );
        self.block(label, &part.id, why, fix);
    }

    fn other(&mut self, part: &Part) {
        let last = last_line(&part.text);
        match part.id.as_str() {
            "broken-stories" => {
                let broken: Vec<_> = BROKEN.captures_iter(&part.text).collect();
                if broken.is_empty() {
                    self.done("No broken stories", part, last);
                }
                for found in broken {
                    let (count, story) = (&found[1], &found[2]);
                    self.block(
                        format!("Story {story} is broken"),
                        &format!("story-{story}"),
                        format!("{count} failed event(s); a broken story is a P0 task"),
                        &format!("grep '\"story\":\"{story}\"' .metrics/events.jsonl"),
                    );
                }
            }
            "last-run" => {
                let mut lines = part.text.trim().lines();
                let mut head = lines.next().unwrap_or("").chars();
                let label = head.next().map_or_else(String::new, |first| {
                    first.to_uppercase().chain(head).collect()
                });
                let rest: Vec<&str> = lines.map(str::trim).collect();
                self.done(label, part, rest.join("; "));
            }
            "speed" => self.done("Speed report", part, last),
            "p0" => {
                let tasks: Vec<&str> = after(&part.text, "- ").collect();
                if part.code != 0 {
                    // A failed issue listing is never "no P0 tasks".
                    self.block(
                        "P0 tasks could not be listed",
                        &part.id,
                        last,
                        &part.command,
                    );
                } else if tasks.is_empty() {
                    self.done("No open P0 tasks", part, "");
                }
                for (n, task) in tasks.iter().enumerate() {
                    let todo = item(format!("P0 task: {task}"), format!("p0-{}", n + 1));
                    self.later.push(todo.command("/next-task"));
                }
            }
            "audit" => {
                if let Some(found) = AUDIT.captures(&part.text) {
                    let due = item("Monthly requirements audit is due", "audit");
                    self.later.push(due.command(found[1].trim()));
                } else {
                    let label = if part.text.contains("skipped") {
                        "Monthly audit skipped (new-project skill not installed)"
                    } else {
                        "Monthly requirements audit not due"
                    };
                    self.done(label, part, "");
                }
            }
            _ if part.code == 0 => self.done(part.title.clone(), part, last),
            _ => self.block(part.title.clone(), &part.id, last, &part.command),
        }
    }
}

// Scrub section inputs before deriving shareable labels, commands and Details from them.
// A standalone log is personal and does not take this path.
// Match quoted paths first so spaces cannot expose the rest of a filename.
pattern!(
    PRIVATE_PATH,
    concat!(
        r#"(?i)"(?:[^"\r\n]*[/\\])?private[/\\][^"\r\n]*""#,
        r"|'(?:[^'\r\n]*[/\\])?private[/\\][^'\r\n]*'",
        r"|`(?:[^`\r\n]*[/\\])?private[/\\][^`\r\n]*`",
        r#"|\bprivate[/\\][^\s<>"'`]*"#,
    )
);

/// The section logs `scripts/checkup.sh` keeps: `NN-<id>.title, .cmd, .log, .rc`.
fn parts(logs: &Path, shareable: &impl Fn(&str) -> String) -> std::io::Result<Vec<Part>> {
    let mut titles: Vec<PathBuf> = std::fs::read_dir(logs)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "title"))
        .collect();
    titles.sort();
    Ok(titles
        .iter()
        .map(|path| {
            let base = path.with_extension("");
            let name = base.file_name().unwrap_or_default().to_string_lossy();
            let id = name
                .split_once('-')
                .map_or(name.as_ref(), |(_, id)| id)
                .to_owned();
            let code = read(&base.with_extension("rc"));
            Part {
                id,
                title: shareable(read(path).trim()),
                command: shareable(read(&base.with_extension("cmd")).trim()),
                text: shareable(&read(&base.with_extension("log"))),
                code: code.trim().parse().unwrap_or(1),
            }
        })
        .collect())
}

fn repo_checkup(logs: &Path, code: i64, title: &str, terms: &[String]) -> std::io::Result<Run> {
    let home = std::env::var("HOME").unwrap_or_default();
    let home = home.trim_end_matches('/');
    let shareable = |text: &str| {
        let text = if home.is_empty() {
            text.to_owned()
        } else {
            text.replace(home, "~")
        };
        let text = PRIVATE_PATH.replace_all(&text, careerbrew_policy::outputs::REDACTED);
        careerbrew_policy::outputs::redact(&text, terms)
    };
    let parts = parts(logs, &shareable)?;
    let mut checkup = Checkup::default();
    for part in parts.iter().filter(|part| part.id == "open-work") {
        for line in part.text.lines() {
            if let Some(found) = LANDED.captures(line) {
                checkup
                    .landed
                    .insert(found[1].to_owned(), found[2].to_owned());
            }
            if let Some(found) = RETIRED.captures(line) {
                checkup.retired.insert(found[1].to_owned());
            }
        }
    }
    checkup.run = Run {
        run: "repo-checkup",
        title: shareable(title),
        failed: code != 0,
        verdict: if code == 0 {
            "healthy".to_owned()
        } else {
            "needs work: fix the blockers first".to_owned()
        },
        ..Run::default()
    };
    for part in &parts {
        checkup.run.logs.push((
            format!("{} (exit {})", part.title, part.code),
            part.text.clone(),
        ));
        if !part.command.is_empty() {
            checkup.run.commands.push(part.command.clone());
        }
        match part.id.as_str() {
            "open-prs" => checkup.open_prs(part),
            "open-work-skill" => checkup.open_work_skill(part),
            "open-work" => checkup.open_work(part),
            "health" => checkup.health(part),
            "gate" => checkup.gate(part),
            _ => checkup.other(part),
        }
    }
    let Checkup {
        mut run,
        first,
        later,
        open_prs,
        ..
    } = checkup;
    let fixes: Vec<Item> = run
        .blockers
        .iter()
        .filter(|b| !["open-prs", "open-work-skill", "open-work"].contains(&b.id.as_str()))
        .map(|b| {
            item(format!("Fix: {}", b.label), format!("fix-{}", b.id)).command(b.command.clone())
        })
        .collect();
    let mut seen = BTreeSet::new();
    run.next = first
        .into_iter()
        .chain(fixes)
        .chain(later)
        .filter(|i| seen.insert(i.label.clone()))
        .collect();
    if run.next.len() > MAX_NEXT {
        let extra = run.next.len() - MAX_NEXT + 1;
        run.next.truncate(MAX_NEXT - 1);
        let more = item(format!("{extra} more: see the page"), "more");
        run.next
            .push(more.command("careerbrew open --report latest"));
    }
    let count = |n: usize| i64::try_from(n).unwrap_or(0);
    let passed = parts.iter().filter(|part| part.code == 0).count();
    run.counts = vec![
        ("sections", count(run.logs.len())),
        ("passed", count(passed)),
        ("open_prs", count(open_prs)),
        ("blockers", count(run.blockers.len())),
        ("exit_code", code),
    ];
    Ok(run)
}

/// A page from a plain log. The text may hold anything, so it is personal.
fn from_log(title: &str, text: &str) -> Run {
    let text = ANSI.replace_all(text, "");
    let mut run = Run {
        run: "log",
        title: title.to_owned(),
        personal: true,
        ..Run::default()
    };
    let mut sections: Vec<(String, Vec<&str>)> = Vec::new();
    for line in text.lines() {
        if let Some(found) = SECTION.captures(line) {
            sections.push((found[1].trim().to_owned(), Vec::new()));
            continue;
        }
        if let Some((_, lines)) = sections.last_mut() {
            lines.push(line);
        }
        if let Some(mark) = NEXT.find(line) {
            let step = line[mark.end()..].trim();
            if !step.is_empty() && run.next.iter().all(|i| i.label != step) {
                let id = format!("next-{}", run.next.len() + 1);
                run.next.push(item(step, id).command(command_in(step)));
            }
        }
    }
    run.verdict = after(&text, "checkup: ")
        .last()
        .unwrap_or("no verdict line")
        .to_owned();
    run.failed = !run.verdict.starts_with("healthy");
    let mut seen = BTreeSet::new();
    for (n, (name, lines)) in sections.iter().enumerate() {
        run.logs
            .push((name.clone(), lines.join("\n").trim().to_owned()));
        if !seen.insert(name) {
            continue;
        }
        let id = format!("section-{}", n + 1);
        if lines.iter().any(|line| FAILED.is_match(line)) {
            run.blockers.push(item(name.clone(), id));
        } else {
            let last = lines
                .iter()
                .rev()
                .find(|line| !line.trim().is_empty() && !line.starts_with("checkup: "))
                .map_or("", |line| line.trim());
            run.done.push(item(name.clone(), id).evidence(last));
        }
    }
    let count = |n: usize| i64::try_from(n).unwrap_or(0);
    run.counts = vec![
        ("sections", count(sections.len())),
        ("blockers", count(run.blockers.len())),
        ("next_steps", count(run.next.len())),
    ];
    run
}

/// Days in a heading read as words, "Mon Oct 19".
fn words(text: &str) -> String {
    ISO_DAY
        .replace_all(text, |found: &regex::Captures| {
            let all = found.get(0).expect("the whole match");
            let time = text[all.end()..].starts_with('T');
            match chrono::NaiveDate::parse_from_str(all.as_str(), "%Y-%m-%d") {
                Ok(day) if !time => day.format("%a %b %-d").to_string(),
                _ => all.as_str().to_owned(),
            }
        })
        .into_owned()
}

/// The page: no script, no external file, no network.
fn render(run: &Run, id: &str, when: &str) -> String {
    let esc = run_page::esc;
    let sections = [
        ("Blockers", "blockers", &run.blockers, "No blockers."),
        ("Next", "next", &run.next, "Nothing to do next."),
        ("Done", "done", &run.done, "Nothing finished in this run."),
    ];
    let jump: Vec<String> = sections
        .iter()
        .map(|(title, kind, items, _)| {
            format!("<a href=\"#h-{kind}\">{title} ({})</a>", items.len())
        })
        .collect();
    let who = if !run.personal {
        "Holds no personal data (repo facts only), so it may be shared."
    } else if id.is_empty() {
        "Holds the run's own output. Keep it on this machine; do not publish it."
    } else {
        "Holds your own data. It stays on this machine: open it with <code>careerbrew open --report latest</code>; do not publish it."
    };
    let title = esc(&words(&run.title));
    let mut html = String::from("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    html.push_str(&format!(
        "<title>{title}</title><style>{}</style></head><body><main>",
        super::rust28e2::CSS
    ));
    html.push_str(&format!(
        "<h1>{title}</h1><p class=\"muted small\">{}",
        esc(when)
    ));
    if !id.is_empty() {
        html.push_str(&format!(" · run <code>{}</code>", esc(id)));
    }
    html.push_str(&format!(
        "</p><p class=\"status status-{}\" role=\"status\"><strong>Verdict:</strong> {}</p>",
        run.status(),
        esc(match run.verdict.as_str() {
            "" if run.status() == "blocked" => "Blocked: fix the blockers first",
            "" => "OK: nothing blocks",
            said => said,
        })
    ));
    html.push_str(&format!("<p class=\"small jump\">{}</p>", jump.join(" · ")));
    let kpis: String = run
        .counts
        .iter()
        .map(|(name, n)| format!("<li><b>{n}</b>{}</li>", esc(&name.replace('_', " "))))
        .collect();
    html.push_str(&format!("<ul class=\"kpis\">{kpis}</ul>"));
    for (title, kind, items, empty) in sections {
        html.push_str(&run_page::section(title, kind, items, empty));
    }
    if !run.commands.is_empty() {
        let commands: String = run
            .commands
            .iter()
            .map(|c| format!("<li><code>{}</code></li>", esc(c)))
            .collect();
        html.push_str(&format!(
            "<section class=\"commands\" aria-labelledby=\"h-commands\"><h2 id=\"h-commands\">Commands run</h2><ul class=\"items\">{commands}</ul></section>"
        ));
    }
    if !run.logs.is_empty() {
        let logs: String = run
            .logs
            .iter()
            .map(|(title, text)| {
                let text = esc(text.trim_end());
                let text = if text.is_empty() {
                    "(no output)".to_owned()
                } else {
                    text
                };
                format!(
                    "<details><summary>{}</summary><pre>{text}</pre></details>",
                    esc(title)
                )
            })
            .collect();
        html.push_str(&format!(
            "<section aria-labelledby=\"h-details\"><h2 id=\"h-details\">Details</h2>{logs}</section>"
        ));
    }
    html.push_str(&format!(
        "<footer><p>{who}</p><p>Agents: <code>careerbrew report latest --json</code> gives the counts, ids, statuses, and commands, with no page text. careerbrew {}.</p></footer></main></body></html>",
        esc(crate::events::version())
    ));
    html
}

struct NowClock;

impl careerbrew_vault::events::Clock for NowClock {
    fn stamp(&self) -> String {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        crate::events::stamp(since.map_or(0, |d| d.as_secs()))
    }

    fn version(&self) -> String {
        crate::events::version().to_owned()
    }
}

fn emit(root: &Path, run: &Run) {
    let count = |n: usize| Canon::Int(n.into());
    let fields = [
        ("command", Canon::Str(run.run.into())),
        ("status", Canon::Str(run.status().into())),
        ("done", count(run.done.len())),
        ("blockers", count(run.blockers.len())),
        ("next", count(run.next.len())),
    ];
    let fields = Canon::Map(
        fields
            .into_iter()
            .map(|(key, value)| (Canon::Str(key.into()), value))
            .collect(),
    );
    let _ = careerbrew_vault::events::emit(
        root,
        std::env::var("CAREERBREW_EVENTS").ok().as_deref(),
        "report.write",
        &fields,
        &NowClock,
    );
}

/// The `run_pages` setting; an unreadable settings file leaves pages on.
fn enabled(root: &Path) -> bool {
    super::rust18::read_map_yaml(&root.join("settings.yaml"))
        .and_then(|settings| super::rust28c_ready::pages_on(&serde_json::Value::Object(settings)))
        .unwrap_or(true)
}

/// `report.write`: the page, its content-free summary, and pruning.
fn write(root: &Path, run: &Run, terms: &[String]) -> Option<PathBuf> {
    // The first page can make the data folder: for the owner only, as Python does.
    careerbrew_career::root().ok()?;
    let folder = root.join("out").join("reports");
    std::fs::create_dir_all(&folder).ok()?;
    let kept = super::unowned::summaries(&folder).unwrap_or_default();
    let now = careerbrew_feed::now();
    let at = now.to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let when = now.format("%a %b %-d, %H:%M").to_string();
    let seq = 1 + kept.iter().map(|s| s.seq).max().unwrap_or(0).max(0);
    let id = run_page::new_id(&kept, &folder, run.run, &at, seq)?;
    let path = folder.join(format!("{id}.html"));
    let html = render(run, &id, &when);
    let clean = |text: &str| run_page::clean(text, terms);
    let counts = run
        .counts
        .iter()
        .map(|(name, n)| ((*name).to_owned(), Json::Number(n.to_string())))
        .collect::<BTreeMap<_, _>>();
    let fields = [
        ("at", Json::Str(at.clone())),
        (
            "blockers",
            run_page::items(&run.blockers, &["command", "id", "label", "why"], terms),
        ),
        (
            "commands",
            Json::Array(run.commands.iter().map(|c| clean(c)).collect()),
        ),
        ("counts", Json::Object(counts.into_iter().collect())),
        (
            "done",
            run_page::items(&run.done, &["command", "evidence", "id", "label"], terms),
        ),
        ("headline", clean("")),
        ("id", Json::Str(id.clone())),
        (
            "next",
            run_page::items(&run.next, &["command", "id", "label"], terms),
        ),
        ("page", Json::Str(path.display().to_string())),
        ("personal", Json::Bool(run.personal)),
        ("run", Json::Str(run.run.to_owned())),
        ("seq", Json::Number(seq.to_string())),
        ("status", Json::Str(run.status().to_owned())),
        ("title", clean(&run.title)),
    ];
    let data = crate::render::py_dumps(&Json::Object(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    ));
    std::fs::write(&path, &html).ok()?;
    std::fs::write(folder.join(format!("{id}.json")), &data).ok()?;
    std::fs::write(folder.join("latest.html"), &html).ok()?;
    std::fs::write(folder.join("latest.json"), &data).ok()?;
    run_page::prune(&folder, &kept, run.run);
    emit(root, run);
    Some(path)
}

fn summary_line(run: &Run) -> String {
    let first = run
        .next
        .first()
        .filter(|n| !n.command.is_empty())
        .map(|n| format!("; next: {}", n.command))
        .unwrap_or_default();
    format!(
        "{}: {}: {} done, {} blocker(s), {} next action(s){first}",
        run.run,
        run.status(),
        run.done.len(),
        run.blockers.len(),
        run.next.len()
    )
}

/// `report.html_page`: a log renders to `out` only; a section folder is also
/// kept as a run page when `run_pages` is on.
fn page(title: &str, source: &Path, out: &Path, code: i64) -> Result<(), String> {
    let root = careerbrew_live::root().map_err(|_| "no data folder")?;
    let fail = |e: std::io::Error| e.to_string();
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    let sections = source.is_dir();
    // Only a section folder is printed or kept, so only it needs the terms.
    let terms = if sections {
        crate::say_terms(&root).ok_or("the redaction terms cannot be read")?
    } else {
        Vec::new()
    };
    let say = |text: &str| print!("{}", super::say_text(text, &terms));
    let run = if sections {
        let run = repo_checkup(source, code, title, &terms).map_err(fail)?;
        if enabled(&root) {
            let page = write(&root, &run, &terms).ok_or("the run page could not be written")?;
            say(&format!("page: {}", page.display()));
            say(&format!(
                "{} (agents: careerbrew report latest --json)",
                summary_line(&run)
            ));
            // Not `copy`: Python's `copyfile` keeps the target's mode.
            let bytes = std::fs::read(&page).map_err(fail)?;
            std::fs::write(out, bytes).map_err(fail)?;
            return Ok(());
        }
        run
    } else {
        let text = text_of(source)
            .map_err(|error| format!("cannot read {}: {error}", source.display()))?;
        from_log(title, &text)
    };
    let when = careerbrew_feed::now()
        .format("%a %b %-d, %H:%M")
        .to_string();
    std::fs::write(out, render(&run, "", &when)).map_err(fail)?;
    // Pages are off, yet the script asked for this page: say where it is.
    if sections {
        say(&format!("page: {}", out.display()));
        say(&summary_line(&run));
    }
    Ok(())
}

/// `enabled`, or `html <title> <log file|section dir> <out.html> [<exit code>]`.
/// `home`: `main` set the data root. Without it, or without `HOME` (the page
/// then could not shorten home paths), return 64 before writing anything.
pub fn main(args: &[String], home: bool) -> i32 {
    let known = home && std::env::var_os("HOME").is_some_and(|dir| !dir.is_empty());
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (title, source, out, code) = match words[..] {
        ["enabled"] => {
            if !known {
                return 64;
            }
            let on = careerbrew_live::root().map_or(true, |root| enabled(&root));
            return i32::from(!on);
        }
        ["html", title, source, out] => (title, source, out, "0"),
        ["html", title, source, out, code] => (title, source, out, code),
        _ => {
            eprintln!("usage: careerbrew-native __report-html enabled | html <title> <log file|section dir> <out.html> [<exit code>]");
            return 2;
        }
    };
    let Ok(code) = code.parse() else {
        eprintln!("report-html: the exit code must be a number");
        return 1;
    };
    if !known {
        // The caller may retry with a known home or another native build.
        return 64;
    }
    match page(title, Path::new(source), Path::new(out), code) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("report-html: {why}");
            1
        }
    }
}

#[cfg(test)]
mod fix_tests {
    use super::command_in;

    #[test]
    fn the_fix_is_the_command_of_a_sentence() {
        let quoted = "Run `careerbrew work collect` and add notes";
        assert_eq!(command_in(quoted), "careerbrew work collect");
        let fix = "could not list open PRs: tls -> fix: gh auth status (outside the agent sandbox)";
        assert_eq!(command_in(fix), "gh auth status");
        assert_eq!(command_in("Split tasks over 4 hours"), "");
    }
}
