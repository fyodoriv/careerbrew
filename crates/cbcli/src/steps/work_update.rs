//! /work's update protocol. One instance lives under the update lock.
//! No worker signals, service restarts, host process inspection or task calls.
use super::{optional, repair_output, script_current, which, Outcome, RepairDetail, NOT_TOUCHED};
use careerbrew_tutor as data;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

pub(crate) const RECORD: &str = "work/update-chat.json";
const PROMPT: &str = "close this chat, open a new one, type /work";
const PARTS: [&str; 4] = ["commands", "skills", "hooks", "tool_servers"];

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
            // A source build can move the binary aside before it fails.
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
        let uses_uv = jobs
            .iter()
            .any(|(name, argv)| *name == "plugins" && argv.first().is_some_and(|cmd| cmd == "uv"));
        let mut independent = Vec::new();
        let mut chain = Vec::new();
        for (index, job) in jobs.into_iter().enumerate() {
            match job.0 {
                "dependencies" if !uses_uv && !python_fallback => {
                    independent.push((index, scope.spawn(move || run_one(job))))
                }
                "native program" | "web pages" | "launcher" => {
                    independent.push((index, scope.spawn(move || run_one(job))))
                }
                _ => chain.push((index, job)),
            }
        }
        let mut results = Vec::new();
        let mut dependencies_ok = true;
        for (index, job) in chain {
            let row = if !dependencies_ok && job.0 == "plugins" && job.1[0] == "uv" {
                (
                    "plugins".to_owned(),
                    false,
                    "dependencies unavailable".into(),
                )
            } else {
                run_one(job)
            };
            if row.0 == "dependencies" {
                dependencies_ok = row.1;
            }
            results.push((index, row));
        }
        for (index, handle) in independent {
            results.push((index, handle.join().expect("update repair")));
        }
        results.sort_by_key(|(index, _)| *index);
        results.into_iter().map(|(_, row)| row).collect()
    })
}

#[derive(Default)]
struct Part {
    digest: Sha256,
    newest: u64,
    incomplete: bool,
    visited: std::collections::BTreeSet<(u64, u64)>,
}

impl Part {
    fn add(&mut self, path: &Path, depth: usize) {
        if let Err(error) = self.visit(path, depth) {
            if error.kind() != std::io::ErrorKind::NotFound || depth != 0 {
                self.incomplete = true;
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
                self.incomplete = true;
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
            self.digest
                .update(Sha256::digest(path.as_os_str().as_encoded_bytes()));
            self.digest.update(digest.finalize());
            if let Ok(age) = meta.modified()?.duration_since(UNIX_EPOCH) {
                self.newest = self.newest.max(age.as_secs());
            }
        }
        Ok(())
    }
    // Shared client settings contain unrelated preferences. Compare only
    // the selected object. Its file time cannot date this object alone.
    fn settings(&mut self, path: &Path, key: &str) {
        let Ok(text) = fs::read_to_string(path) else {
            return;
        };
        let parsed: Option<Value> = if path.extension().is_some_and(|ext| ext == "toml") {
            toml::from_str::<toml::Value>(&text)
                .ok()
                .and_then(|value| serde_json::to_value(value).ok())
        } else {
            serde_json::from_str(&text).ok()
        };
        if let Some(value) = parsed.and_then(|v| v.get(key).cloned()) {
            self.digest.update(Sha256::digest(value.to_string()));
        }
    }

    fn version(&self) -> String {
        format!("{:x}", self.digest.clone().finalize())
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
    roots: Vec<PathBuf>,
    home: PathBuf,
    before: [Part; 4],
}

pub(crate) fn record(root: &Path) -> Option<Value> {
    data::read_json(root, RECORD, json!({})).ok().filter(|v| {
        v.is_object()
            && ["asked", "faults"]
                .iter()
                .all(|&k| v[k].is_null() || v[k].is_object())
    })
}

fn failure() -> Outcome {
    crate::steps::rust16::fail(
        "could not read or save the /work update decision. Start no task.",
        "US-124",
    )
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
        Self {
            start,
            loaded,
            roots,
            home: home.to_owned(),
            before,
        }
    }

    pub(super) fn accept(root: &Path) -> Outcome {
        let Some(mut saved) = record(root) else {
            return failure();
        };
        let day = careerbrew_teacher::now_local(root).date_naive().to_string();
        if saved["day"] != day || saved["pending"] != true {
            return failure();
        }
        saved["pending"] = json!(false);
        saved["old_day"] = json!(day);
        let answer = json!({"ok":true,"start_tasks":true,"old_parts":true,"update_seconds":saved["seconds"],"kept":saved["kept"]});
        save(root, &saved, &answer)
    }

    pub(super) fn finish(self, root: &Path, stdout: &str) -> Outcome {
        let Ok(reply) = serde_json::from_str::<Value>(stdout) else {
            return failure();
        };
        let Some(mut saved) = record(root) else {
            return failure();
        };
        let day = careerbrew_teacher::now_local(root).date_naive().to_string();
        let after = snapshot(&self.roots, &self.home);
        let stamp = fs::read_to_string(self.roots[0].join("commands/work.md"))
            .ok()
            .and_then(|text| {
                text.split_once("CAREERBREW_WORK_STAMP=")
                    .map(|(_, s)| s.split_whitespace().next().unwrap_or_default().to_owned())
            });
        let started = std::env::var("CAREERBREW_CHAT_STARTED")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| *n > 0);
        let mut ask = false;
        let mut stale = false;
        let mut fault = false;
        let mut chat = json!({});
        for ((part, before), now) in PARTS.into_iter().zip(self.before).zip(after) {
            let version = now.version();
            let old_stamp = part == "commands"
                && !self.loaded.is_empty()
                && stamp.as_ref().is_some_and(|s| s != &self.loaded);
            let changed = !before.incomplete && !now.incomplete && before.version() != version;
            let old = changed || old_stamp || started.is_some_and(|at| now.newest > at);
            chat[part] = if old {
                stale = true;
                if saved["asked"][part] == version {
                    fault = true;
                    saved["faults"][part] = json!(day);
                } else {
                    ask = true;
                    saved["asked"][part] = json!(version);
                }
                json!("old")
            } else {
                // A matching /work stamp says nothing about other commands.
                json!("not known")
            };
        }
        let mut kept = Vec::new();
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
                    kept.push(label.to_owned());
                }
            }
        }
        if let Some(rows) = reply["repairs"].as_array() {
            for row in rows {
                if row["ok"] == false {
                    kept.push(row["check"].as_str().unwrap_or("repair").to_owned());
                }
            }
        }
        // Show only status fields. External output, paths and source names
        // never enter a stamped chat response.
        let mut reply = json!({
            "ok":reply["ok"],
            "updated":reply["updated"],
            "skipped_minutes_ago":reply["skipped_minutes_ago"]
        });
        let seconds = self.start.elapsed().as_secs_f64();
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
        save(root, &saved, &reply)
    }
}

fn save(root: &Path, saved: &Value, reply: &Value) -> Outcome {
    if data::write_json(root, RECORD, saved).is_err() {
        return failure();
    }
    Outcome {
        stdout: format!("{reply}\n"),
        stderr: String::new(),
        code: 0,
        emit_event: true,
    }
}
