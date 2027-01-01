//! /work's update protocol. One instance lives under the update lock.
//! No worker signals, service restarts, host process inspection or task calls.
use super::{optional, repair_output, script_current, which, Outcome, RepairDetail, NOT_TOUCHED};
use careerbrew_tutor as data;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

pub(crate) const RECORD: &str = "work/update-chat.json";
const PROMPT: &str = "close this chat, open a new one, type /work";
const PARTS: [&str; 4] = ["commands", "skills", "hooks", "tool_servers"];

fn instructions(part: &str) -> bool {
    matches!(part, "commands" | "skills")
}

// Older /work commands already reread their files on updated=true.
fn reload(reply: &mut Value) {
    reply["updated"] = json!(true);
    reply["reload_instructions"] = json!(true);
}

pub(super) fn includes_tool(reasons: &[String]) -> bool {
    reasons
        .iter()
        .any(|s| matches!(s.as_str(), "agentbrew" | "dotfiles"))
}

pub(super) fn shared(reasons: &[String]) -> bool {
    !reasons.is_empty()
        && reasons
            .iter()
            .all(|s| matches!(s.as_str(), "agentbrew" | "dotfiles"))
}

pub(crate) fn unavailable(seconds: f64, reason: &str) -> Outcome {
    answer(json!({"ok":false,"start_tasks":false,"warning":reason,
        "next_step":"Check the reported configuration or permissions and retry /work.",
        "update_seconds":seconds}))
}

type Repair = (String, bool, RepairDetail);
type Job = (&'static str, Vec<String>);

/// Only the deployment chain shares writes. An agent sync reads deployed
/// plugin commands. A uv-backed refresh also needs the environment first.
pub(super) fn run(
    jobs: Vec<Job>,
    repo: &Path,
    parallel: bool,
    python_fallback: bool,
) -> Vec<Repair> {
    let run_one = |(name, argv): Job| {
        if optional(name) && !script_current(&argv, repo) {
            eprintln!("{name}: building; this can take several minutes");
        }
        let program = repo.join("target/release/careerbrew-native");
        let previous = (parallel && name == "native program")
            .then(|| fs::metadata(&program).ok())
            .flatten();
        let (mut good, mut detail) = repair_output(&argv, repo);
        if let Some(before) = previous {
            // Older build scripts moved the binary aside before compiling.
            // Restore only that inode and never overwrite a concurrent install.
            use std::os::unix::fs::MetadataExt;
            let old = program.with_extension("old");
            if !good
                && !program.exists()
                && fs::metadata(&old)
                    .is_ok_and(|m| m.ino() == before.ino() && m.dev() == before.dev())
            {
                let _ = fs::hard_link(old, program);
            }
        }
        if good && name == "launcher" && !careerbrew_setup::preflight::launcher_ready() {
            (good, detail) = (false, "exit code 0\nlauncher not ready".into());
        }
        // Remove this uv fallback with #2869 and #3474.
        if !good
            && name == "plugins"
            && python_fallback
            && detail.status == "exit code 64"
            && which("uv").is_some()
        {
            (good, detail) = repair_output(
                &["uv", "run", "careerbrew", "plugin", "refresh"].map(String::from),
                repo,
            );
        }
        (name.to_owned(), good, detail)
    };
    if !parallel {
        let mut out = Vec::new();
        for job in jobs {
            let row = run_one(job);
            let stop = !row.1 && !optional(&row.0);
            out.push(row);
            if stop {
                break;
            }
        }
        return out;
    }
    std::thread::scope(|scope| {
        let needs_dependencies = python_fallback
            || jobs.iter().any(|(name, argv)| {
                *name == "plugins" && argv.first().is_some_and(|cmd| cmd == "uv")
            });
        let mut running = Vec::new();
        let mut chain = Vec::new();
        for (index, job) in jobs.into_iter().enumerate() {
            match job.0 {
                "plugins" | "agent commands" => chain.push((index, job)),
                name => running.push((index, name, scope.spawn(move || run_one(job)))),
            }
        }
        let mut results = Vec::new();
        let mut independent = Vec::new();
        let mut dependencies_ok = true;
        let failed = |name: &str| (name.to_owned(), false, "repair panicked".into());
        for (index, name, handle) in running {
            if matches!(name, "launcher" | "web pages")
                || (name == "dependencies" && !needs_dependencies)
            {
                independent.push((index, name, handle));
                continue;
            }
            let row = handle.join().unwrap_or_else(|_| failed(name));
            if name == "dependencies" {
                dependencies_ok = row.1;
            }
            results.push((index, row));
        }
        // Plugin refresh may execute the program that the build just replaced.
        for (index, job) in chain {
            let name = job.0;
            let row = if !dependencies_ok
                && name == "plugins"
                && job.1.first().is_some_and(|cmd| cmd == "uv")
            {
                (name.to_owned(), false, "dependencies unavailable".into())
            } else {
                std::panic::catch_unwind(|| run_one(job)).unwrap_or_else(|_| failed(name))
            };
            results.push((index, row));
        }
        for (index, name, handle) in independent {
            results.push((index, handle.join().unwrap_or_else(|_| failed(name))));
        }
        results.sort_by_key(|(index, _)| *index);
        results.into_iter().map(|(_, row)| row).collect()
    })
}

#[derive(Default)]
struct Part {
    files: BTreeMap<PathBuf, [u8; 32]>,
    newest: u64,
    bad: BTreeSet<PathBuf>,
    visited: std::collections::BTreeSet<(u64, u64)>,
}

impl Part {
    fn add(&mut self, path: &Path, depth: usize) {
        if let Err(error) = self.visit(path, depth) {
            if error.kind() != std::io::ErrorKind::NotFound || depth != 0 || path.is_symlink() {
                self.bad.insert(path.to_owned());
            }
        }
    }
    fn visit(&mut self, path: &Path, depth: usize) -> std::io::Result<()> {
        let meta = fs::metadata(path)?;
        if meta.is_dir() {
            // Follow installed skill links, but never loop through linked directories.
            use std::os::unix::fs::MetadataExt;
            if !self.visited.insert((meta.dev(), meta.ino())) {
                return Ok(());
            }
            if depth >= 32 {
                self.bad.insert(path.to_owned());
                return Ok(());
            }
            let mut entries = fs::read_dir(path)?
                .map(|e| e.map(|entry| entry.path()))
                .collect::<Result<Vec<_>, _>>()?;
            entries.sort();
            for child in entries {
                if child.file_name().is_some_and(|name| {
                    !matches!(
                        name.to_str(),
                        Some(".git" | "node_modules" | "target" | ".venv" | "__pycache__")
                    )
                }) {
                    self.add(&child, depth + 1);
                }
            }
        } else if meta.is_file() {
            let mut file = fs::File::open(path)?;
            let mut digest = Sha256::new();
            std::io::copy(&mut file, &mut digest)?;
            self.files.insert(path.to_owned(), digest.finalize().into());
            if let Ok(age) = meta.modified()?.duration_since(UNIX_EPOCH) {
                self.newest = self.newest.max(age.as_secs());
            }
        }
        Ok(())
    }
    // Shared client settings contain unrelated preferences. Compare only
    // the selected object. Its file time cannot date this object alone.
    fn settings(&mut self, path: &Path, key: &str) {
        let text = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !path.is_symlink() => return,
            Err(_) => {
                self.bad.insert(path.to_owned());
                return;
            }
        };
        let parsed: Option<Value> = if path.extension().is_some_and(|ext| ext == "toml") {
            toml::from_str::<toml::Value>(&text)
                .ok()
                .and_then(|value| serde_json::to_value(value).ok())
        } else {
            serde_json::from_str(&text).ok()
        };
        let Some(settings) = parsed.filter(Value::is_object) else {
            self.bad.insert(path.to_owned());
            return;
        };
        if let Some(value) = settings.get(key) {
            self.files
                .insert(path.to_owned(), Sha256::digest(value.to_string()).into());
        }
    }
    fn version(&self, bad: &BTreeSet<&PathBuf>) -> String {
        let mut digest = Sha256::new();
        for (path, hash) in &self.files {
            if !bad.iter().any(|p| path.starts_with(p)) {
                digest.update(Sha256::digest(path.as_os_str().as_encoded_bytes()));
                digest.update(hash);
            }
        }
        format!("{:x}", digest.finalize())
    }
}

fn snapshot(roots: &[PathBuf], home: &Path) -> [Part; 4] {
    let mut parts = [
        Part::default(),
        Part::default(),
        Part::default(),
        Part::default(),
    ];
    for root in roots {
        for (part, paths) in parts.iter_mut().zip([
            &["commands", "prompts"][..],
            &["skills"],
            &["hooks", "hooks.json"],
            &[".mcp.json"],
        ]) {
            for path in paths {
                part.add(&root.join(path), 0);
            }
        }
        parts[2].settings(&root.join("settings.json"), "hooks");
        parts[3].settings(&root.join("config.toml"), "mcp_servers");
        parts[3].settings(&root.join(".claude.json"), "mcpServers");
    }
    parts[3].settings(&home.join(".claude.json"), "mcpServers");
    parts
}

pub(super) struct Chat {
    start: Instant,
    loaded: String,
    key: String,
    started: Option<u64>,
    roots: Vec<PathBuf>,
    home: PathBuf,
    before: [Part; 4],
}

// Only a successful read can establish that a record needs a backup.
fn read_record(root: &Path) -> Result<Option<Value>, ()> {
    let path = root.join(RECORD);
    if !path.try_exists().map_err(|_| ())? && !path.is_symlink() {
        return Ok(Some(json!({})));
    }
    let text = data::context()
        .map_err(|_| ())?
        .store()
        .read_text_nofollow(&path, false)
        .map_err(|_| ())?;
    Ok(serde_json::from_str::<Value>(&text).ok().filter(|v| {
        v.is_object()
            && v["day"].is_string()
            && v["seconds"].is_number()
            && v["pending"].is_boolean()
            && ["faults", "versions", "since", "chats"]
                .iter()
                .all(|&k| v[k].is_null() || v[k].is_object())
            && v["chats"].as_object().is_none_or(|rows| {
                rows.values().all(|row| {
                    row["created"].is_i64()
                        && [
                            "initial", "asked", "accepted", "faults", "coverage", "prompt",
                        ]
                        .iter()
                        .all(|&k| row[k].is_null() || row[k].is_object())
                })
            })
    }))
}

pub(crate) fn record(root: &Path) -> Option<Value> {
    read_record(root).ok().flatten()
}

fn prune(saved: &mut Value, now: i64) {
    if let Some(rows) = saved["chats"].as_object_mut() {
        rows.retain(|_, row| {
            row["created"]
                .as_i64()
                .is_some_and(|t| t > now - 14 * 86400)
        });
    }
}

fn warn(reply: &mut Value, warning: &str, step: &str) {
    let previous = reply["warning"].as_str().unwrap_or_default();
    reply["warning"] = json!(format!("{previous} {warning}").trim());
    reply["next_step"] = json!(step);
}

fn storage_warning(reply: &mut Value) {
    warn(
        reply,
        "Cannot save work/update-chat.json.",
        "Make work/ writable and run /work again.",
    );
}

fn recover(root: &Path, reply: &mut Value) -> Option<Value> {
    match read_record(root) {
        Ok(Some(saved)) => return Some(saved),
        Err(()) => {
            warn(
                reply,
                "Cannot read work/update-chat.json. Left it in place.",
                "Check access to work/ and the store key, then retry /work.",
            );
            return None;
        }
        Ok(None) => {}
    }
    let file = root.join(RECORD);
    let backup = format!(
        "{RECORD}.bad-{}",
        std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos()
    );
    // Keep the original bytes. Never overwrite a previous backup.
    if !file.is_dir()
        && fs::hard_link(&file, root.join(&backup)).is_ok()
        && fs::remove_file(file).is_ok()
    {
        warn(
            reply,
            "Set aside damaged work/update-chat.json.",
            "Check the backup before deleting it.",
        );
        reply["backup"] = json!(backup);
        Some(json!({}))
    } else {
        storage_warning(reply);
        None
    }
}

impl Chat {
    pub(super) fn begin(
        start: Instant,
        loaded: String,
        repo: &Path,
        clients: &[(&str, PathBuf)],
        home: &Path,
    ) -> Self {
        let mut roots = vec![repo.to_owned(), home.join(".agents")];
        roots.extend(clients.iter().map(|(_, path)| path.clone()));
        let before = snapshot(&roots, home);
        let mut fields = loaded.split(':');
        let stamp = fields.next().unwrap_or_default();
        let key = format!("{:x}", Sha256::digest(fields.next().unwrap_or(stamp)));
        let started = fields
            .next()
            .and_then(|v| v.parse().ok())
            .or_else(|| std::env::var("CAREERBREW_CHAT_STARTED").ok()?.parse().ok())
            .filter(|n| *n > 0);
        Self {
            start,
            loaded: stamp.to_owned(),
            key,
            started,
            roots,
            home: home.to_owned(),
            before,
        }
    }

    pub(super) fn accept(&self, root: &Path) -> Outcome {
        let mut reply = json!({"ok":false,"start_tasks":false,"warning":"","update_seconds":0});
        let Some(mut saved) = recover(root, &mut reply) else {
            return answer(reply);
        };
        let now = careerbrew_teacher::now_local(root);
        let day = now.date_naive().to_string();
        prune(&mut saved, now.timestamp());
        let row = &mut saved["chats"][&self.key];
        if row["pending"] != true {
            reply["next_step"] = json!("Run /work again to check this chat.");
            return answer(reply);
        }
        // Only host runtime changes invalidate consent. Always reread
        // instructions after a prompt, even if the update happened earlier.
        if PARTS.iter().zip(&self.before).any(|(part, now)| {
            !instructions(part) && row["prompt"][part] != now.version(&BTreeSet::new())
        }) {
            warn(
                &mut reply,
                "Installed parts changed after the prompt.",
                "Run /work again before accepting.",
            );
            return answer(reply);
        }
        reload(&mut reply);
        row["accepted"] = row["asked"].clone();
        row["prompt"] = Value::Null;
        row["pending"] = json!(false);
        saved["pending"] = json!(false);
        saved["old_day"] = json!(day);
        reply["ok"] = json!(true);
        reply["start_tasks"] = json!(true);
        reply["old_parts"] = json!(true);
        reply["update_seconds"] = saved["seconds"].clone();
        save(root, &saved, reply)
    }

    pub(super) fn finish(
        self,
        root: &Path,
        stdout: &str,
        terms: &[String],
        missing_digest: bool,
        stamp_failed: bool,
    ) -> Outcome {
        let mut reply = match serde_json::from_str::<Value>(stdout) {
            Ok(v) if v.is_object() => v,
            _ => {
                return answer(
                    json!({"ok":false,"start_tasks":false,"warning":"Missing update result","next_step":"Retry /work.","update_seconds":self.start.elapsed().as_secs_f64()}),
                )
            }
        };
        reply["warning"] = json!(if missing_digest {
            "Plugin has no saved tree digest."
        } else {
            ""
        });
        if stamp_failed {
            warn(
                &mut reply,
                "could not record the source update in work/update-success.json",
                "Check write access to work/update-success.json and retry /work.",
            );
        }
        let recovered = recover(root, &mut reply);
        let writable = recovered.is_some();
        let mut saved = recovered.unwrap_or_else(|| json!({}));
        let now = careerbrew_teacher::now_local(root);
        let day = now.date_naive().to_string();
        prune(&mut saved, now.timestamp());
        let mut row = saved["chats"][&self.key].take();
        if row.is_null() {
            row = json!({"created":now.timestamp()});
        }
        let after = snapshot(&self.roots, &self.home);
        let stamp = fs::read_to_string(self.roots[0].join("commands/work.md"))
            .ok()
            .and_then(|text| {
                text.split_once("--loaded-stamp ")
                    .map(|(_, s)| s.split(':').next().unwrap_or_default().to_owned())
            });
        // Older programs also left instruction-only prompts pending.
        // Never carry those stops forward or clear a runtime prompt.
        let mut ask = row["pending"] == true;
        if ask
            && row["asked"].as_object().is_some_and(|parts| {
                parts.keys().any(|part| instructions(part))
                    && parts.iter().all(|(part, version)| {
                        instructions(part)
                            || (version.is_string() && row["accepted"][part] == *version)
                    })
            })
        {
            ask = false;
            row["prompt"] = Value::Null;
            reload(&mut reply);
        }
        let mut stale = false;
        let mut fault = false;
        let mut chat = json!({});
        let mut unreadable = BTreeSet::new();
        let mut prompt = json!({});
        for ((part, before), now) in PARTS.into_iter().zip(self.before).zip(after) {
            let bad = BTreeSet::from_iter(before.bad.iter().chain(&now.bad));
            for path in &bad {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                unreadable.insert(careerbrew_policy::outputs::redact_union(&name, terms));
            }
            let version = now.version(&bad);
            let prior = before.version(&bad);
            // The first snapshot belongs to this chat. A different chat may
            // have installed new parts since then, even on a cache hit.
            prompt[part] = if bad.is_empty() {
                json!(version)
            } else {
                json!(now.version(&BTreeSet::new()))
            };
            let mut excluded = Sha256::new();
            for path in &bad {
                excluded.update(Sha256::digest(path.as_os_str().as_encoded_bytes()));
            }
            let coverage = format!("{:x}", excluded.finalize());
            if row["initial"][part].is_null() {
                row["initial"][part] = json!(prior);
                row["coverage"][part] = json!(coverage);
            }
            let changed = prior != version
                || (row["coverage"][part] == coverage
                    && row["initial"][part]
                        .as_str()
                        .is_some_and(|initial| initial != version));
            // A sync may rewrite identical bytes. Keep the first observed
            // timestamp for the same content across repeated starts.
            let since = if saved["versions"][part] == prior {
                saved["since"][part].as_u64().unwrap_or(before.newest)
            } else {
                before.newest
            };
            if bad.is_empty() {
                saved["versions"][part] = json!(version);
                saved["since"][part] = json!(if prior != version { now.newest } else { since });
            }
            let old_stamp = part == "commands" && stamp.as_ref().is_some_and(|s| s != &self.loaded);
            let old = changed || old_stamp || self.started.is_some_and(|at| since > at);
            if old && instructions(part) {
                chat[part] = json!("old");
                reload(&mut reply);
                continue;
            }
            chat[part] = if old {
                stale = true;
                let prompted_elsewhere = saved["chats"]
                    .as_object()
                    .is_some_and(|rows| rows.values().any(|other| other["asked"][part] == version));
                if row["accepted"][part] != version {
                    // A changed baseline is direct evidence for this chat.
                    // Only a stale stamp or time on a fresh start can repeat a fault.
                    if !changed
                        && row["asked"][part] != version
                        && (prompted_elsewhere || row["faults"][part] == version)
                    {
                        fault = true;
                        row["faults"][part] = json!(version);
                        saved["faults"][part] = json!(day);
                    } else {
                        ask = true;
                        row["asked"][part] = json!(version);
                    }
                }
                json!("old")
            } else {
                json!("not known")
            };
        }
        reply["unreadable"] = json!(unreadable);
        let mut skipped = Vec::new();
        let mut kept = Vec::new();
        let mut kept_details = Vec::new();
        if let Some(rows) = reply["refresh"].as_array() {
            for row in rows {
                if row["status"]
                    .as_str()
                    .is_some_and(|s| NOT_TOUCHED.contains(&s))
                {
                    let label = match row["for"][0].as_str() {
                        Some("careerbrew") => "careerbrew",
                        Some("agentbrew") => "agentbrew",
                        Some("dotfiles") => "dotfiles",
                        Some(s) if s.starts_with("plugin:") => "plugin",
                        _ => "configured checkout",
                    };
                    let mut detail = json!({"source":label,"reason":row["status"],"next_step":"Resolve the checkout status and retry /work --force."});
                    if !row["for"].as_array().is_some_and(|items| {
                        !items.is_empty()
                            && items
                                .iter()
                                .all(|v| matches!(v.as_str(), Some("agentbrew" | "dotfiles")))
                    }) {
                        detail["repairs"] = json!("all");
                        skipped.push(detail.clone());
                    }
                    kept_details.push(detail);
                    kept.push(label.to_owned());
                }
            }
        }
        if let Some(rows) = reply["repairs"].as_array_mut() {
            for row in rows {
                if row["ok"] == false {
                    row["next_step"] = json!("Resolve the repair error and retry /work --force.");
                    if row.get("detail").is_none() {
                        row["detail"] = row["check"].clone();
                    }
                    kept.push(row["check"].as_str().unwrap_or("repair").to_owned());
                }
            }
        }
        reply["kept_details"] = json!(kept_details);
        reply["skipped_repairs"] = json!(skipped);
        if reply.get("next_step").is_none() {
            if fault {
                reply["next_step"] =
                    json!("Check the installed hooks and tool settings before the next start.");
            } else if !kept.is_empty() {
                reply["next_step"] = json!("Resolve the listed errors and run /work --force.");
            }
        }
        let seconds = self.start.elapsed().as_secs_f64();
        row["pending"] = json!(ask);
        if ask {
            row["prompt"] = prompt;
        }
        saved["chats"][&self.key] = row;
        saved["day"] = json!(day);
        saved["seconds"] = json!(seconds);
        saved["pending"] = json!(ask);
        saved["kept"] = json!(kept);
        if stale && !ask {
            saved["old_day"] = json!(day);
        }
        reply["chat"] = chat;
        reply["start_tasks"] = json!(!ask);
        reply["old_parts"] = json!(saved["old_day"] == day);
        reply["fault"] = json!(fault);
        reply["kept"] = json!(kept);
        reply["update_seconds"] = json!(seconds);
        if ask {
            reply["message"] = json!(PROMPT);
        }
        if writable {
            save(root, &saved, reply)
        } else {
            answer(reply)
        }
    }
}

fn save(root: &Path, saved: &Value, mut reply: Value) -> Outcome {
    if data::write_json(root, RECORD, saved).is_err() {
        storage_warning(&mut reply);
    }
    answer(reply)
}

fn answer(reply: Value) -> Outcome {
    Outcome {
        stdout: format!("{reply}\n"),
        stderr: String::new(),
        code: i32::from(reply["ok"] == false),
        emit_event: true,
    }
}

#[cfg(test)]
#[test]
fn a_panicking_repair_returns_its_own_failure() {
    let repo = tempfile::tempdir().unwrap();
    // Missing executable in the job trips script_current before it can spawn.
    let rows = run(vec![("web pages", Vec::new())], repo.path(), true, false);
    assert_eq!(rows[0].0, "web pages");
    assert!(!rows[0].1);
    assert_eq!(rows[0].2.status, "repair panicked");
}

#[cfg(test)]
#[test]
fn mixed_checkout_is_guarded_but_its_refusal_blocks_source_repairs() {
    let reasons = ["agentbrew".into(), "setting".into()];
    assert!(includes_tool(&reasons));
    assert!(!shared(&reasons));
}
