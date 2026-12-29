//! Newest-thread reply decisions and clear-save-read-back draft transactions.

use crate::{digest, error, field, read_text, sessions, text, write_text, Result};
use careerbrew_vault::store::Store;
use chrono::{DateTime, FixedOffset};
use regex::Regex;
use serde_json::{json, Value};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const DEFAULT_ACK: &str = "Looks good, approved. Thanks for shipping this.";
pub const LOCK_WAIT: Duration = Duration::from_secs(10);

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("draft regex")
}

pub fn check_target(target: &str) -> Result<String> {
    let target = target.trim();
    if target.len() > 128
        || target.contains("..")
        || (!regex(r"^[A-Za-z0-9][A-Za-z0-9._:/#@-]*$").is_match(target)
            && slack_thread(target).is_none())
    {
        return Err(error("DraftError", format!("draft target {:?}: use a short id such as C123/1700000000.000100 (letters, digits, . _ : / # @ -)", careerbrew_projects::chars(target, 40))));
    }
    Ok(target.to_owned())
}

/// Slack removes the decimal point from the timestamp in a permalink.
/// A reply's thread_ts names its parent. Direct messages share a channel key.
fn slack_thread(target: &str) -> Option<String> {
    static LINK: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        regex(
            r"^https://(?:[a-zA-Z0-9-]+\.)*slack\.com/archives/([A-Z0-9]+)/p([0-9]{10})([0-9]{6})(?:\?thread_ts=([0-9]{10}\.[0-9]{6})(?:&cid=([A-Z0-9]+))?)?$",
        )
    });
    let parts = LINK.captures(target)?;
    let channel = &parts[1];
    if parts.get(5).is_some_and(|cid| cid.as_str() != channel) {
        return None;
    }
    if channel.starts_with('D') {
        return Some(format!("slack:{channel}"));
    }
    let root = parts.get(4).map_or_else(
        || format!("{}.{}", &parts[2], &parts[3]),
        |ts| ts.as_str().to_owned(),
    );
    Some(format!("slack:{channel}:{root}"))
}

pub fn uses_entry(target: &str) -> Result<String> {
    Ok(format!("slack-draft:{}", check_target(target)?))
}

fn target_digest(target: &str) -> String {
    digest(target)[..24].to_owned()
}

pub trait Backend {
    fn root(&self) -> &Path;
    fn clear(&self, target: &str) -> Result<()>;
    fn save(&self, target: &str, text: &str) -> Result<()>;
    fn read(&self, target: &str) -> Result<Option<String>>;
}

pub struct LocalBackend {
    root: PathBuf,
}

impl LocalBackend {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.join("drafts"),
        }
    }

    pub fn path(&self, target: &str) -> PathBuf {
        self.root.join(format!("{}.txt", target_digest(target)))
    }
}

impl Backend for LocalBackend {
    fn root(&self) -> &Path {
        &self.root
    }

    fn clear(&self, target: &str) -> Result<()> {
        match std::fs::remove_file(self.path(target)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn save(&self, target: &str, text: &str) -> Result<()> {
        let relative = self.path(target);
        let relative = relative
            .strip_prefix(self.root.parent().expect("data root"))
            .expect("draft path");
        write_text(
            self.root.parent().expect("data root"),
            &relative.to_string_lossy(),
            text,
        )
    }

    fn read(&self, target: &str) -> Result<Option<String>> {
        let relative = self.path(target);
        let relative = relative
            .strip_prefix(self.root.parent().expect("data root"))
            .expect("draft path");
        read_text(
            self.root.parent().expect("data root"),
            &relative.to_string_lossy(),
        )
    }
}

pub fn normalize(text: Option<&str>) -> String {
    let text = text.unwrap_or("").replace("\r\n", "\n").replace('\r', "\n");
    text.split('\n')
        .map(|line| line.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
        .trim_matches('\n')
        .to_owned()
}

pub fn compare(sent: &str, read_back: Option<&str>) -> Value {
    let left = normalize(Some(sent));
    let right = normalize(read_back);
    if left == right {
        return json!({"same": true, "line": 0, "sent_chars": left.chars().count(), "read_chars": right.chars().count()});
    }
    let a = left.split('\n').collect::<Vec<_>>();
    let b = right.split('\n').collect::<Vec<_>>();
    let mut line = a.len().min(b.len()) + 1;
    for (index, (x, y)) in a.iter().zip(&b).enumerate() {
        if x != y {
            line = index + 1;
            break;
        }
    }
    json!({"same": false, "line": line, "sent_chars": left.chars().count(), "read_chars": right.chars().count()})
}

pub struct TargetLock {
    _file: File,
}

pub fn locked(target: &str, wait: Duration, root: &Path) -> Result<TargetLock> {
    let lock = root.join(format!(".{}.lock", target_digest(target)));
    if let Some(parent) = lock.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new().append(true).create(true).open(lock)?;
    let deadline = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(TargetLock { _file: file }),
            Err(_) if Instant::now() >= deadline => {
                return Err(error("DraftBusy", format!("another step is writing this draft; declare `uses: {}` on both steps so they run in different stages", uses_entry(target)?)));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn claim(target: &str, session: &str) -> Result<()> {
    let resource = uses_entry(target)?;
    if !session.is_empty() {
        return sessions::take(&sessions::root()?, &resource, session, None).map(|_| ());
    }
    if let Some(held) = sessions::holder(&sessions::root()?, &resource)? {
        return Err(error(
            "DraftClaimed",
            format!(
                "{} is claimed by session {} until {}: skip it, or pass that session's --session",
                sessions::shown(&resource),
                text(field(&held, "session")),
                sessions::clock_of(&text(field(&held, "until")))
            ),
        ));
    }
    Ok(())
}

pub fn replace_at(
    root: &Path,
    target: &str,
    text: &str,
    backend: &dyn Backend,
    wait: Duration,
    if_empty: bool,
    session: &str,
) -> Result<Value> {
    let target = check_target(target)?;
    if normalize(Some(text)).is_empty() {
        return Err(error("DraftError", "the draft is empty: write the reply first (an emoji suggestion is not saved as a draft)"));
    }
    claim(&target, session).map_err(|failure| {
        if failure.class == "ClaimHeld" {
            crate::error("DraftClaimed", failure.message)
        } else {
            failure
        }
    })?;
    let location = if backend.root() == root.join("drafts") {
        "local draft store"
    } else {
        "draft target"
    };
    let result = {
        let _lock = locked(&target, wait, backend.root())?;
        if if_empty && !normalize(backend.read(&target)?.as_deref()).is_empty() {
            return Ok(json!({"target": target, "kept": true}));
        }
        backend.clear(&target)?;
        if !normalize(backend.read(&target)?.as_deref()).is_empty() {
            return Err(error("DraftMismatch", format!("the old draft is still there after clearing it; nothing was saved (fix: check the {location} before retrying)")));
        }
        backend.save(&target, text)?;
        let checked = compare(text, backend.read(&target)?.as_deref());
        if checked["same"] == true && backend.root() == root.join("drafts") {
            remember(&crate::context()?.store(), root, &target, crate::now())?;
        }
        checked
    };
    if result["same"] != true {
        return Err(error("DraftMismatch", format!("the saved draft differs from the text you wrote at line {} ({} vs {} characters); check the {location} before anyone sends it", result["line"], result["read_chars"], result["sent_chars"])));
    }
    Ok(
        json!({"target": target, "kept": false, "same": true, "line": result["line"], "sent_chars": result["sent_chars"], "read_chars": result["read_chars"]}),
    )
}

/// Called under the target lock only after read-back. No copy of the reply.
pub fn remember(
    store: &Store<'_>,
    root: &Path,
    target: &str,
    at: DateTime<FixedOffset>,
) -> Result<()> {
    let path = root
        .join("drafts/waiting")
        .join(format!("{}.json", target_digest(target)));
    store.write_text(
        &path,
        &json!({"target":target,"saved":at.to_rfc3339()}).to_string(),
    )?;
    Ok(())
}

pub fn send_only(question: &str) -> bool {
    regex(r"(?ix)^\s*(?:please\s+|(?:should|can|could|may|shall|would)\s+(?:i|we|you)\s+|(?:do\s+you\s+)?want\s+me\s+to\s+)?send\s+(?:(?:this|that|the|my|your)\s+)?(?:saved\s+)?draft(?:\s+now)?[?!.]*\s*$").is_match(question)
}

fn receipt_at(store: &Store<'_>, path: &Path) -> Option<(String, DateTime<FixedOffset>, String)> {
    let raw = store.read_text(path, None, false).ok()??;
    let receipt: Value = serde_json::from_str(&raw).ok()?;
    let target = check_target(receipt["target"].as_str()?).ok()?;
    if path.file_stem()?.to_str()? != target_digest(&target) {
        return None;
    }
    let saved = careerbrew_vault::clock::aware_at(receipt["saved"].as_str()?)?;
    Some((target, saved, raw))
}

/// Both owner surfaces use this projection. A positive match retires only
/// the receipt. The saved text remains under the owner's control.
pub fn waiting(
    store: &Store<'_>,
    root: &Path,
    now: DateTime<FixedOffset>,
    redact: impl Fn(&str) -> String,
) -> Result<Vec<Value>> {
    listed(store, root, now, redact, true)
}

/// `waiting` for a reader: a sent or deleted draft is left out, and its
/// receipt stays for the next writer to retire.
pub fn peek_waiting(
    store: &Store<'_>,
    root: &Path,
    now: DateTime<FixedOffset>,
    redact: impl Fn(&str) -> String,
) -> Result<Vec<Value>> {
    listed(store, root, now, redact, false)
}

fn listed(
    store: &Store<'_>,
    root: &Path,
    now: DateTime<FixedOffset>,
    redact: impl Fn(&str) -> String,
    retire: bool,
) -> Result<Vec<Value>> {
    let backend = LocalBackend::new(root);
    let files = match std::fs::read_dir(backend.root().join("waiting")) {
        Ok(files) => files,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let events = store.read_jsonl(&root.join("work/feed/events.jsonl"), false);
    let feed_read = events.is_ok();
    let events = events.unwrap_or_default();
    let feed: Vec<_> = events
        .iter()
        .map(careerbrew_setup::value::from_canon)
        .collect();
    let mut rows = Vec::new();
    let mut unreadable = 0usize;
    for file in files.flatten() {
        let path = file.path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        match file.file_type() {
            Ok(kind) if !kind.is_file() => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                unreadable += 1;
                continue;
            }
            Ok(_) => {}
        }
        // A concurrent recheck may already have retired this receipt.
        let Some((target, saved, raw)) = receipt_at(store, &path) else {
            if path.try_exists().unwrap_or(true) {
                unreadable += 1;
            }
            continue;
        };
        let lock = locked(&target, Duration::ZERO, backend.root());
        let mut topic = String::from("Saved reply");
        let mut link = target.clone();
        let mut recipient = redact(&target);
        let mut checked = false;
        if lock.is_ok() {
            // A new save may have replaced this receipt before we got the lock.
            match store.read_text(&path, None, false) {
                Ok(Some(current)) if current == raw => {}
                Ok(_) => continue,
                Err(_) => {
                    unreadable += 1;
                    continue;
                }
            }
            let draft = store.read_text(&backend.path(&target), None, false);
            checked = feed_read && draft.is_ok();
            let deleted = matches!(&draft,Ok(body) if normalize(body.as_deref()).is_empty());
            let mut sent = false;
            let slack = slack_thread(&target);
            let mut exact = false;
            for event in &feed {
                let direct = event["url"] == target || event["id"] == target;
                let related = event["source"] == "slack"
                    && slack.as_ref().is_some_and(|key| event["thread"] == *key);
                if !direct && !related && event["thread"] != target {
                    continue;
                }
                if event["actor"] != "me" && (direct || !exact) {
                    exact = direct;
                    if let Some(name) = event["from"].as_str().filter(|s| !s.trim().is_empty()) {
                        recipient = careerbrew_projects::chars(&crate::one_line(&redact(name)), 60);
                    }
                    if let Some(title) = event["title"].as_str().filter(|s| !s.trim().is_empty()) {
                        topic = careerbrew_projects::chars(&crate::one_line(&redact(title)), 80);
                    }
                    if !target.starts_with("https://") {
                        if let Some(url) =
                            event["url"].as_str().filter(|s| s.starts_with("https://"))
                        {
                            link = url.to_owned();
                        }
                    }
                }
                if event["actor"] == "me"
                    && event["at"]
                        .as_str()
                        .and_then(careerbrew_vault::clock::aware_at)
                        .is_some_and(|at| at > saved && at <= now)
                {
                    sent = true;
                }
            }
            if deleted || sent {
                if retire {
                    let _ = std::fs::remove_file(path);
                }
                continue;
            }
        }
        let minutes = (now - saved).num_minutes().max(0);
        let age = match minutes {
            0..=59 => format!("{minutes}m"),
            60..=1439 => format!("{}h", minutes / 60),
            _ => format!("{}d", minutes / 1440),
        };
        let url = if link.starts_with("https://") && redact(&link) == link {
            link
        } else {
            String::new()
        };
        rows.push((
            saved,
            json!({
                "target":redact(&target),
                "recipient":recipient,
                "topic":topic,
                "age":age,
                "url":url,
                "status": if !retire && checked { "waiting" } else { "not checked" }
            }),
        ));
    }
    rows.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1["target"].as_str().cmp(&b.1["target"].as_str()))
    });
    let mut waiting: Vec<_> = rows.into_iter().map(|(_, row)| row).collect();
    if unreadable > 0 {
        let noun = if unreadable == 1 {
            "receipt"
        } else {
            "receipts"
        };
        waiting.push(json!({
            "unreadable_receipts": unreadable,
            "warning": format!("{unreadable} {noun} could not be read in drafts/waiting. Save each affected draft again with careerbrew draft replace, then delete only the damaged file if it still exists.")
        }));
    }
    Ok(waiting)
}

pub fn replace(
    root: &Path,
    target: &str,
    text: &str,
    if_empty: bool,
    session: &str,
) -> Result<Value> {
    replace_at(
        root,
        target,
        text,
        &LocalBackend::new(root),
        LOCK_WAIT,
        if_empty,
        session,
    )
}

fn words(text: &str) -> String {
    let lowercase = text.to_lowercase();
    // A mention ends where Python's `\w` ends: before a combining mark.
    let text = regex(r"<[^>]*>|:[a-z0-9_+-]+:|@[\p{L}\p{N}_]+").replace_all(&lowercase, " ");
    regex(r"[^a-z0-9+' ]+")
        .replace_all(&text, " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn small_ack(text: &str) -> Option<&'static str> {
    let mut words = words(text);
    if words.is_empty() {
        return if text.trim().is_empty() {
            None
        } else {
            Some("+1")
        };
    }
    if words.split_whitespace().count() > 4 {
        return None;
    }
    words = regex(r"^(ok|okay|great|cool|perfect|awesome) (thanks|thank you|thx|ty)$")
        .replace(&words, "$2")
        .into_owned();
    words = regex(r" (all|team|everyone|guys|folks|so much|again|man|mate)$")
        .replace(&words, "")
        .into_owned();
    const SMALL: &[(&str, &[&str])] = &[
        (
            "pray",
            &[
                "thanks",
                "thank you",
                "thx",
                "ty",
                "tysm",
                "thanks a lot",
                "thank you so much",
                "much appreciated",
                "cheers",
            ],
        ),
        (
            "+1",
            &[
                "+1",
                "ok",
                "okay",
                "k",
                "kk",
                "got it",
                "will do",
                "sounds good",
                "sg",
                "sure",
                "noted",
                "ack",
                "roger",
                "yes",
                "yep",
            ],
        ),
        (
            "white_check_mark",
            &[
                "done", "fixed", "merged", "lgtm", "approved", "shipped", "resolved",
            ],
        ),
        (
            "raised_hands",
            &[
                "great",
                "nice",
                "cool",
                "perfect",
                "awesome",
                "amazing",
                "great work",
                "nice work",
                "well done",
            ],
        ),
    ];
    SMALL
        .iter()
        .find(|(_, phrases)| phrases.contains(&words.as_str()))
        .map(|(emoji, _)| *emoji)
}

fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let chars = text.chars().collect::<Vec<_>>();
    for (index, ch) in chars.iter().enumerate() {
        current.push(*ch);
        let boundary = *ch == '\n'
            || (matches!(ch, '.' | '!' | '?')
                && chars
                    .get(index + 1)
                    .is_some_and(|next| next.is_whitespace()));
        if boundary {
            if !current.trim().is_empty() {
                out.push(current.trim().to_owned());
            }
            current.clear();
        }
    }
    if !current.trim().is_empty() {
        out.push(current.trim().to_owned());
    }
    out
}

fn asks(sentence: &str) -> bool {
    sentence.trim_end().ends_with('?')
        && regex(r"(?i)^(did|has|have|is|are|was|were|can|could|should|when|will|shall|do|does|any|anyone)\b")
            .is_match(sentence.trim())
}

pub fn deploy_started(text: &str) -> bool {
    let future = regex(
        r"(?i)\b(will|tomorrow|later|tonight|planning|plan to|scheduled?|going to|before|once|when|should|shall|can we|could we|ready to|about to|not|never|yet to|isn't|hasn't|haven't|didn't|wasn't|won't)\b",
    );
    let started = [
        regex(
            r"(?i)\b(deploying|releasing|rolling out|rolling it out|pushing to prod(uction)?|shipping it)\b",
        ),
        regex(
            r"(?i)\b(deploy|deployment|release|rollout|roll-out)\b[^\n]{0,40}?\b(start(ed|ing)?|began|begun|kicked off|in progress|underway|running|is out|went out|live|done|finished|completed?)\b",
        ),
        regex(
            r"(?i)\b(start(ed|ing)?|began|kicked off|triggered)\b[^\n]{0,30}?\b(deploy|deployment|release|rollout)",
        ),
        regex(r"(?i)\b(deployed|released|shipped)\b"),
    ];
    for sentence in sentences(text) {
        if asks(&sentence) {
            continue;
        }
        for pattern in &started {
            if let Some(found) = pattern.find(&sentence) {
                if !future.is_match(&sentence[..found.end()]) {
                    return true;
                }
            }
        }
    }
    false
}

pub fn deploy_stopped(text: &str) -> bool {
    let stopped = regex(
        r"(?i)\b(rolled back|rolling back|rollback|reverted|reverting|aborted|halted|cancell?ed|paused|stopped|(deploy(ment)?|release|rollout) failed)\b",
    );
    sentences(text)
        .into_iter()
        .any(|sentence| !asks(&sentence) && stopped.is_match(&sentence))
}

fn ts_key(value: &Value) -> (u8, f64, String) {
    match value {
        Value::Number(number) => (0, number.as_f64().unwrap_or(0.0), String::new()),
        Value::String(text) => match text.parse::<f64>() {
            Ok(number) => (0, number, String::new()),
            Err(_) => (1, 0.0, text.clone()),
        },
        _ => (1, 0.0, value.to_string()),
    }
}

pub fn messages(thread: &Value) -> Result<Vec<Value>> {
    let raw = if thread.is_object() {
        thread.get("messages")
    } else {
        Some(thread)
    };
    let Some(raw) = raw
        .and_then(Value::as_array)
        .filter(|rows| !rows.is_empty())
    else {
        return Err(error("DraftError", "the thread has no messages: pass {\"messages\": [{\"ts\": ..., \"text\": ..., \"mine\": false}, ...]}"));
    };
    let mut out = Vec::new();
    for (index, row) in raw.iter().enumerate() {
        if !row.is_object() || !row.get("text").is_none_or(Value::is_string) {
            return Err(error(
                "DraftError",
                format!(
                    "message {}: use an object with text, ts, and mine",
                    index + 1
                ),
            ));
        }
        out.push(json!({
            "ts": row.get("ts").cloned().unwrap_or_else(|| json!(index)),
            "text": text(row.get("text")),
            "mine": row.get("mine").and_then(Value::as_bool).unwrap_or(false) || row.get("author") == Some(&json!("me")),
            "n": index,
        }));
    }
    if raw.iter().all(|row| row.get("ts").is_some()) {
        out.sort_by(|left, right| {
            ts_key(field(left, "ts").expect("ts"))
                .partial_cmp(&ts_key(field(right, "ts").expect("ts")))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    field(left, "n")
                        .and_then(Value::as_u64)
                        .cmp(&field(right, "n").and_then(Value::as_u64))
                })
        });
    }
    Ok(out)
}

pub fn fit(
    thread: &[Value],
    draft: Option<&str>,
    seen: Option<&Value>,
    major: Option<&str>,
) -> Result<Value> {
    let major = major.map(one_line_major).transpose()?;
    let newest = thread
        .last()
        .ok_or_else(|| error("DraftError", "the thread has no messages"))?;
    let newer = seen.map_or(0, |seen| {
        let key = ts_key(seen);
        thread
            .iter()
            .filter(|row| ts_key(field(row, "ts").expect("ts")) > key)
            .count()
    });
    let mut out = json!({
        "kind": "reply", "emoji": Value::Null, "text": Value::Null,
        "keep_draft": draft.is_some(), "newest_ts": field(newest, "ts").cloned().unwrap_or(Value::Null),
        "newer": newer, "stale": newer > 0,
    });
    let mut started = false;
    for row in thread {
        let row_text = text(field(row, "text"));
        if deploy_stopped(&row_text) {
            started = false;
        } else if deploy_started(&row_text) {
            started = true;
        }
    }
    out["deploy_started"] = json!(started);
    let change = draft.is_some_and(|draft| {
        regex(r"(?i)\b(could you|can you|would you|please (change|update|fix|rename|add|remove|move|revert)|should (we|be|use|have)|instead of|nit|before (we|you|this|it) (merge|ship|deploy|release)|let'?s (change|hold|wait)|request(ing)? changes|needs? (a |to )?(change|fix))\b").is_match(draft)
            || draft.trim().ends_with('?')
    });
    if field(newest, "mine")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        out["kind"] = json!("none");
        out["keep_draft"] = json!(false);
        out["reason"] = json!("your message is the newest; wait for a reply");
    } else if let Some(emoji) =
        small_ack(&text(field(newest, "text"))).filter(|_| !(started && major.is_some()))
    {
        out["kind"] = json!("emoji");
        out["emoji"] = json!(emoji);
        out["keep_draft"] = json!(false);
        out["reason"] = json!("the newest message is a small acknowledgement: react, do not reply");
    } else if let Some(major) = major.as_deref().filter(|_| started) {
        out["kind"] = json!("stop");
        out["text"] = json!(format!("Please hold the release: {major}"));
        out["keep_draft"] = json!(false);
        out["reason"] = json!("a release has started and you named a major issue");
    } else if started {
        let keep = draft.is_some_and(|draft| {
            regex(r"(?i)\b(lgtm|approved?|ship it|looks good|go ahead|nice work|thanks|thank you|great work)\b|:shipit:").is_match(draft) && !change
        });
        out["kind"] = json!("ack");
        out["text"] = if keep {
            Value::Null
        } else {
            json!(DEFAULT_ACK)
        };
        out["keep_draft"] = json!(keep);
        out["reason"] = json!(format!(
            "a release has started: approve or acknowledge{}",
            if change {
                "; your draft asked for changes, so it was replaced"
            } else {
                ""
            }
        ));
    } else if let Some(emoji) = draft.and_then(small_ack) {
        out["kind"] = json!("emoji");
        out["emoji"] = json!(emoji);
        out["keep_draft"] = json!(false);
        out["reason"] = json!("your draft is a small acknowledgement: react instead");
    } else {
        out["reason"] = json!(if draft.is_none() {
            "write the reply to the newest message"
        } else {
            "your draft fits; keep it"
        });
    }
    if newer > 0 && out["kind"] == "reply" && draft.is_some() {
        out["keep_draft"] = json!(false);
        out["reason"] = json!(format!(
            "{newer} newer message(s) since your draft: re-read them and redraft"
        ));
    }
    Ok(out)
}

fn one_line_major(value: &str) -> Result<String> {
    let value = crate::one_line(value);
    if value.is_empty() || value.chars().count() > 200 {
        return Err(error(
            "DraftError",
            "--major: say why in one line (1 to 200 characters)",
        ));
    }
    Ok(value)
}
