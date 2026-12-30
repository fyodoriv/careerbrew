//! One prior install per checkout. All writes run under the day update lock.
//! Only the program, its build markers and content-free receipts live here.
//! No data migration, service control, plugin refresh or shared tool pull.
use super::{git, repair_output, Outcome};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::{NamedTempFile, TempDir};

const CACHE: &str = "target/work-version";
const BIN: &str = "target/release/careerbrew-native";
const FILES: [&str; 5] = ["release", "key", "commit", "scan", ""];
const SAVE: &str = "Cannot save the work version. Check disk space and permissions.";
const BAD: &str = "Cannot verify the saved version. Keep the current installation.";
const NONE: &str = "No previous version saved. Nothing changed.";
const EDITS: &str = "Local edits or untracked files prevent switching versions.";
const SWITCH: &str = "Version switch failed. The current version was restored.";
type Check<T> = Result<T, &'static str>;

// Separate data homes can share an installation. Lock its release directory
// before discovery, even for an unstamped update from a second chat.
pub(super) fn lock(repo: &Path) -> Check<Option<fs::File>> {
    let dir = repo.join("target/release");
    if !dir.try_exists().map_err(|_| BAD)? {
        return Ok(None);
    }
    if repo.join(CACHE).is_symlink() || dir.is_symlink() {
        return Err(BAD);
    }
    let file = fs::File::open(dir).map_err(|_| BAD)?;
    file.lock().map_err(|_| BAD)?;
    Ok(Some(file))
}

fn command(repo: &Path, args: &[&str]) -> Check<String> {
    let (code, text) = git(repo, args, 60);
    if code == 0 {
        Ok(text)
    } else {
        Err(BAD)
    }
}

fn clean(repo: &Path) -> Check<()> {
    if !command(repo, &["status", "--porcelain", "--untracked-files=normal"])?.is_empty() {
        return Err(EDITS);
    }
    Ok(())
}

fn current(repo: &Path) -> Check<String> {
    command(repo, &["rev-parse", "--verify", "HEAD"])
}

fn digest(file: &Path) -> Check<String> {
    let mut sha = Sha256::new();
    std::io::copy(&mut fs::File::open(file).map_err(|_| BAD)?, &mut sha).map_err(|_| BAD)?;
    Ok(format!("{:x}", sha.finalize()))
}

fn read(repo: &Path) -> Check<Value> {
    match fs::read(repo.join(CACHE).join("state.json")) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
            .ok()
            .filter(|s| s["version"] == 1 && s["held"].is_boolean())
            .ok_or(BAD),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({"version":1,"held":false})),
        Err(_) => Err(BAD),
    }
}

pub(crate) fn tested(repo: &Path) -> bool {
    read(repo).is_ok_and(|s| s["tested"] == true)
}

fn save(repo: &Path, state: &Value) -> Check<()> {
    let dir = repo.join(CACHE);
    let mut temp = NamedTempFile::new_in(&dir).map_err(|_| SAVE)?;
    serde_json::to_writer(&mut temp, state).map_err(|_| SAVE)?;
    temp.as_file().sync_all().map_err(|_| SAVE)?;
    temp.persist(dir.join("state.json")).map_err(|_| SAVE)?;
    Ok(())
}

fn copy_set(from: &Path, to: &Path) -> Check<()> {
    let dir = to.parent().ok_or(SAVE)?;
    for ext in FILES {
        let src = from.with_extension(ext);
        let dest = to.with_extension(ext);
        if !ext.is_empty() && !src.try_exists().map_err(|_| BAD)? {
            if dest.try_exists().map_err(|_| SAVE)? {
                fs::remove_file(dest).map_err(|_| SAVE)?;
            }
            continue;
        }
        let temp = NamedTempFile::new_in(dir)
            .map_err(|_| SAVE)?
            .into_temp_path();
        fs::copy(src, &temp).map_err(|_| SAVE)?;
        temp.persist(dest).map_err(|_| SAVE)?;
    }
    Ok(())
}

fn formats(repo: &Path, head: &str) -> Check<Value> {
    let text = command(repo, &["show", &format!("{head}:config/work-records.json")])?;
    serde_json::from_str::<Value>(&text)
        .ok()
        .filter(Value::is_object)
        .ok_or(BAD)
}

fn compatible(old: &Value, new: &Value) -> Check<()> {
    for (kind, level) in new.as_object().ok_or(BAD)? {
        if old[kind].as_u64() < Some(level.as_u64().ok_or(BAD)?) {
            return Err(match kind.as_str() {
                "work update" => "Cannot read the newer work update record.",
                "settings" => "Cannot read the newer settings file.",
                "day" => "Cannot read the newer day record.",
                _ => "Cannot read the newer private store format.",
            });
        }
    }
    Ok(())
}

pub(super) struct Capture {
    dir: TempDir,
    row: Value,
}

impl Capture {
    pub(super) fn before(repo: &Path) -> Check<Self> {
        clean(repo)?;
        let head = current(repo)?;
        if command(repo, &["symbolic-ref", "--short", "HEAD"])? != "main" {
            return Err(BAD);
        }
        let cache = repo.join(CACHE);
        fs::create_dir_all(&cache).map_err(|_| SAVE)?;
        let dir = tempfile::Builder::new()
            .prefix("install-")
            .tempdir_in(cache)
            .map_err(|_| SAVE)?;
        let program = dir.path().join("program");
        copy_set(&repo.join(BIN), &program)?;
        let build = if program.with_extension("release").exists() {
            let tag = fs::read_to_string(program.with_extension("release")).map_err(|_| BAD)?;
            let tag = tag.trim();
            if !tag.starts_with('v')
                || !tag
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
            {
                return Err(BAD);
            }
            let oid = command(
                repo,
                &[
                    "rev-parse",
                    "--verify",
                    &format!("refs/tags/{tag}^{{commit}}"),
                ],
            )?;
            command(repo, &["merge-base", "--is-ancestor", &oid, &head])?;
            oid
        } else {
            let marker = program.with_extension("commit");
            if marker.try_exists().map_err(|_| BAD)? {
                let id = fs::read_to_string(marker).map_err(|_| BAD)?;
                let id = id.trim();
                if id.len() != 40 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(BAD);
                }
                command(repo, &["merge-base", "--is-ancestor", id, &head])?;
                id.to_owned()
            } else {
                head.clone()
            }
        };
        let row = json!({"commit":head,"build":build,"formats":formats(repo,&build)?,"digest":digest(&program)?,
            "slot":dir.path().file_name().and_then(|s|s.to_str()).ok_or(SAVE)?});
        Ok(Self { dir, row })
    }

    pub(super) fn publish(self, repo: &Path, mut state: Value) -> Check<()> {
        let head = current(repo)?;
        let hash = digest(&repo.join(BIN))?;
        if self.row["commit"] == head && self.row["digest"] == hash {
            return Ok(());
        }
        let stale = slot(repo, &state["previous"]).ok();
        state["previous"] = self.row;
        state["current"] = json!({"commit":head,"digest":hash});
        state["started"] = json!(false);
        save(repo, &state)?;
        let _ = self.dir.keep();
        if let Some(path) = stale {
            discard(&path);
        }
        Ok(())
    }
}

fn slot(repo: &Path, row: &Value) -> Check<PathBuf> {
    let name = row["slot"].as_str().ok_or(NONE)?;
    if !name
        .strip_prefix("install-")
        .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return Err(BAD);
    }
    let dir = repo.join(CACHE).join(name);
    if dir.is_symlink() {
        return Err(BAD);
    }
    Ok(dir)
}

fn discard(dir: &Path) {
    for ext in FILES {
        let _ = fs::remove_file(dir.join("program").with_extension(ext));
    }
    let _ = fs::remove_dir(dir);
}

fn verify(repo: &Path, row: &Value) -> Check<()> {
    if row["commit"] != current(repo)? || row["digest"] != digest(&repo.join(BIN))? {
        return Err(BAD);
    }
    Ok(())
}

fn probe(program: &Path) -> Check<()> {
    let run = |args: &[&str]| {
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .ok_or(BAD)
    };
    run(&["--version"])?;
    if !String::from_utf8_lossy(&run(&["day", "start", "--help"])?.stdout)
        .contains("--take-next-version")
    {
        return Err("The saved program cannot hold a work version.");
    }
    Ok(())
}

fn rebuild(repo: &Path, head: &str, dest: &Path) -> Check<()> {
    const FAIL: &str =
        "Saved program missing and the exact commit could not be built. Nothing changed.";
    let dir = tempfile::tempdir().map_err(|_| FAIL)?;
    let path = dir.path().to_str().ok_or(FAIL)?;
    command(
        repo,
        &["clone", "--quiet", "--no-local", "--no-checkout", ".", path],
    )
    .map_err(|_| FAIL)?;
    let root = dir.path();
    command(root, &["switch", "--detach", head]).map_err(|_| FAIL)?;
    if current(root)? != head
        || !repair_output(&["bash".into(), "scripts/build-native.sh".into()], root).0
    {
        return Err(FAIL);
    }
    probe(&root.join(BIN))?;
    copy_set(&root.join(BIN), dest)
}

fn deploy(repo: &Path, source: &Path, row: &Value, agents: bool) -> Check<()> {
    let head = row["commit"].as_str().ok_or(BAD)?;
    if current(repo)? != head {
        return Err(BAD);
    }
    copy_set(source, &repo.join(BIN))?;
    probe(&repo.join(BIN))?;
    if agents && !repair_output(&["agentbrew".into(), "sync".into()], repo).0 {
        return Err(SWITCH);
    }
    verify(repo, row)
}

fn switch(repo: &Path, row: &Value, back: bool) -> Check<()> {
    let head = row["commit"].as_str().ok_or(BAD)?;
    if back {
        command(
            repo,
            &["checkout", "--no-overwrite-ignore", "--detach", head],
        )?;
    } else {
        command(repo, &["checkout", "--no-overwrite-ignore", "main"])?;
    }
    if current(repo)? != head {
        return Err(BAD);
    }
    Ok(())
}

fn change(repo: &Path, state: &mut Value, back: bool, agents: bool) -> Check<()> {
    if state["held"] == back {
        return Err(if back {
            "Already held. Say take the next version to resume."
        } else {
            "No version is held."
        });
    }
    let prev = &state["previous"];
    let old = slot(repo, prev)?.join("program");
    clean(repo)?;
    let head = prev["commit"].as_str().ok_or(BAD)?;
    if head.len() != 40 || !head.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(BAD);
    }
    let main = command(repo, &["rev-parse", "refs/heads/main"])?;
    if state["current"]["commit"] != main {
        return Err(BAD);
    }
    command(repo, &["merge-base", "--is-ancestor", head, &main])?;
    let (from, to) = if back {
        ("current", "previous")
    } else {
        ("previous", "current")
    };
    verify(repo, &state[from])?;
    let mut backup = None;
    let (source, undo) = if back {
        compatible(&prev["formats"], &formats(repo, &main)?)?;
        let build = prev["build"].as_str().ok_or(BAD)?;
        if build.len() != 40 || !build.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(BAD);
        }
        if prev["formats"] != formats(repo, build)? {
            return Err(BAD);
        }
        if !old.try_exists().map_err(|_| BAD)? {
            command(repo, &["merge-base", "--is-ancestor", build, head])?;
            rebuild(repo, build, &old)?;
            state["previous"]["digest"] = json!(digest(&old)?);
        }
        let current = Capture::before(repo)?;
        let restore = current.dir.path().join("program");
        state["current"] = current.row;
        backup = Some(current.dir);
        (old, restore)
    } else {
        (slot(repo, &state["current"])?.join("program"), old)
    };
    if digest(&source)? != state[to]["digest"] || digest(&undo)? != state[from]["digest"] {
        return Err(BAD);
    }
    probe(&source)?;
    let result = switch(repo, &state[to], back)
        .and_then(|()| deploy(repo, &source, &state[to], agents))
        .and_then(|()| {
            state["held"] = json!(back);
            if !back && state["started"] == true {
                state["tested"] = json!(true);
            }
            state["started"] = json!(false);
            save(repo, state)
        });
    if result.is_err() {
        if switch(repo, &state[from], !back)
            .and_then(|()| deploy(repo, &undo, &state[from], agents))
            .is_err()
        {
            return Err(
                "Switch failed. Check the current checkout, program and agent sync before work.",
            );
        }
        return Err(SWITCH);
    }
    if let Some(dir) = backup {
        let _ = dir.keep();
    } else if let Some(dir) = source.parent() {
        discard(dir);
    }
    Ok(())
}

fn output(json: bool, ok: bool, message: &str) -> Outcome {
    Outcome {
        code: if ok { 0 } else { 1 },
        emit_event: true,
        stderr: String::new(),
        stdout: if json {
            format!(
                "{}\n",
                json!({"ok":ok,"start_tasks":false,"message":message,"warning":if ok{""}else{message}})
            )
        } else {
            format!("{message}\n")
        },
    }
}

pub(in super::super) fn failure(json: bool, message: &str) -> Outcome {
    output(json, false, message)
}

pub(super) struct Version {
    pub state: Value,
    pub notice: Option<String>,
}

impl Version {
    pub(super) fn open(repo: &Path, back: bool, next: bool, agents: bool) -> Check<Self> {
        let mut state = read(repo)?;
        if back || next {
            change(repo, &mut state, back, agents)?;
        }
        let notice = if state["held"] == true {
            verify(repo, &state["previous"])?;
            Some(format!("Holding careerbrew {}. Say “take the next version” to resume. Company plugin and shared tools unchanged.",state["previous"]["commit"].as_str().ok_or(BAD)?.get(..12).ok_or(BAD)?))
        } else {
            None
        };
        Ok(Self { state, notice })
    }

    pub(super) fn held(&mut self, repo: &Path, json: bool, chat: Option<Outcome>) -> Outcome {
        let message = self.notice.as_deref().unwrap_or_default();
        let Some(mut reply) = chat else {
            return output(json, true, message);
        };
        let Ok(mut row) = serde_json::from_str::<Value>(&reply.stdout) else {
            return failure(json, BAD);
        };
        row["hold"] = json!(message);
        if row["start_tasks"] == true && self.state["started"] != true {
            self.state["started"] = json!(true);
            if save(repo, &self.state).is_err() {
                return failure(json, SAVE);
            }
        }
        reply.stdout = format!("{row}\n");
        reply
    }
}
