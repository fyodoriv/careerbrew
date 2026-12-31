//! One prior install per checkout. The release directory lock serializes switches.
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
const BAD: &str = "Cannot verify the work version. Check the installation and retry.";
const NONE: &str =
    "No previous version is saved yet. The next update that brings something new saves one.";
const WARNING: &str =
    "No previous version saved. Check disk space and permissions of target/work-version.";
const DETACHED: &str = "The checkout is detached. Say take the next version to return to main.";
const BUSY: &str = "Git cannot check out main here. Another worktree may use it, or main is missing. Free it, then say take the next version.";
const DAMAGED_EDIT: &str =
    "Damaged target/work-version/state.json. Save local edits before retrying /work.";
const LOCAL: &str = "The held checkout has its own commit. Keep it on a branch of its own (git switch -c my-work), then say take the next version.";
const EDITS: &str = "Local edits or untracked files prevent switching versions. Save them outside the checkout and retry.";
const SWITCH: &str =
    "Version switch failed. Check agent sync and retry or say take the next version.";
const DAMAGED: &str =
    "Moved damaged target/work-version/state.json aside. Continuing without a hold.";
const MISMATCH: &str =
    "Held checkout differs. Save local changes, then say go back or take the next version.";
const PROGRAM: &str =
    "Held program differs. Check the saved copy, then say go back or take the next version.";
type Check<T> = Result<T, &'static str>;

// Separate data homes can share an installation. Lock its release directory
// before discovery, even for an unstamped update from a second chat.
pub(super) fn lock(repo: &Path) -> Check<Option<fs::File>> {
    let dir = repo.join("target/release");
    if !dir.try_exists().map_err(|_| BAD)? {
        return Ok(None);
    }
    if dir.is_symlink() {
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

fn detached(repo: &Path) -> bool {
    git(repo, &["symbolic-ref", "--quiet", "HEAD"], 10).0 == 1
        && current(repo).is_ok_and(|head| head.len() == 40)
}

fn safe_to_leave(repo: &Path) -> Check<()> {
    clean(repo)?;
    if command(
        repo,
        &[
            "for-each-ref",
            "--contains",
            "HEAD",
            "--count=1",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )?
    .is_empty()
    {
        return Err(LOCAL);
    }
    Ok(())
}

fn digest(file: &Path) -> Check<String> {
    let mut sha = Sha256::new();
    std::io::copy(&mut fs::File::open(file).map_err(|_| BAD)?, &mut sha).map_err(|_| BAD)?;
    Ok(format!("{:x}", sha.finalize()))
}

fn read(repo: &Path) -> Check<Value> {
    if repo.join(CACHE).is_symlink() {
        return Err(SAVE);
    }
    match fs::read(repo.join(CACHE).join("state.json")) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
            .ok()
            .filter(|s| {
                s["version"] == 1
                    && s["held"].is_boolean()
                    && (s["goal"].is_null() || s["goal"].is_boolean())
                    && (s["held"] != true || s["previous"]["commit"].is_string())
            })
            .ok_or(DAMAGED),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({"version":1,"held":false})),
        Err(_) => Err("Cannot read target/work-version/state.json. Check its permissions."),
    }
}

fn is_idle(state: &Value) -> bool {
    state["held"] != true && state["goal"].is_null()
}

pub(super) fn idle(repo: &Path) -> bool {
    read(repo).is_ok_and(|state| is_idle(&state))
}

pub(crate) fn tested(repo: &Path) -> bool {
    read(repo).is_ok_and(|s| s["tested"] == true)
}

fn save(repo: &Path, state: &Value) -> Check<()> {
    let dir = repo.join(CACHE);
    if dir.is_symlink() {
        return Err(SAVE);
    }
    fs::create_dir_all(&dir).map_err(|_| SAVE)?;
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
            return Err(
                "The older version cannot read your newer records. Stay on the current version.",
            );
        }
    }
    Ok(())
}

struct Capture {
    dir: TempDir,
    row: Value,
}

impl Capture {
    fn before(repo: &Path) -> Check<Self> {
        if !command(repo, &["status", "--porcelain", "--untracked-files=no"])?.is_empty() {
            return Err(EDITS);
        }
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
        probe(&program)?;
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

    fn publish(self, repo: &Path, state: &mut Value) -> Check<()> {
        state["candidate"] = self.row;
        save(repo, state)?;
        let _ = self.dir.keep();
        Ok(())
    }
}

// The candidate is durable before Git moves. Keep the previous slot on
// a no-op refresh, including a process exit before the first Git write.
fn settle(repo: &Path, state: &mut Value, built: bool) -> Check<()> {
    let mut stale = None;
    if !state["candidate"].is_null() {
        let row = state["candidate"].take();
        let changed = row["commit"] != current(repo)?
            || digest(&repo.join(BIN)).ok().as_deref() != row["digest"].as_str();
        stale = if changed {
            let old = slot(repo, &state["previous"]).ok();
            state["previous"] = row;
            state["unbuilt"] = json!(true);
            old
        } else {
            slot(repo, &row).ok()
        };
    } else if !built || state["unbuilt"] != true {
        return Ok(());
    }
    if built && probe(&repo.join(BIN)).is_ok() {
        state["unbuilt"] = json!(false);
    }
    save(repo, state)?;
    if let Some(dir) = stale {
        discard(&dir);
    }
    Ok(())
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
        return Err("The saved program cannot hold a work version. Update it first.");
    }
    Ok(())
}

fn rebuild(repo: &Path, head: &str, dest: &Path) -> Check<()> {
    const FAIL: &str =
        "Saved program missing and the exact commit could not be built. Check build tools and retry.";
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

fn checkout_main(repo: &Path) -> Check<()> {
    command(repo, &["rev-parse", "--verify", "refs/heads/main"])?;
    command(repo, &["checkout", "--no-overwrite-ignore", "main"])?;
    if command(repo, &["symbolic-ref", "--short", "HEAD"])? != "main" {
        return Err(BAD);
    }
    Ok(())
}

fn restore(repo: &Path, state: &mut Value, agents: bool) -> Check<()> {
    safe_to_leave(repo)?;
    let prev = &state["previous"];
    let old = slot(repo, prev)?.join("program");
    let head = prev["commit"].as_str().ok_or(BAD)?.to_owned();
    let build = prev["build"].as_str().ok_or(BAD)?;
    for oid in [head.as_str(), build] {
        if oid.len() != 40 || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(BAD);
        }
    }
    let main = command(repo, &["rev-parse", "refs/heads/main"])?;
    command(repo, &["merge-base", "--is-ancestor", &head, &main])?;
    compatible(&prev["formats"], &formats(repo, &main)?)?;
    if prev["formats"] != formats(repo, build)? {
        return Err(BAD);
    }
    if !old.try_exists().map_err(|_| BAD)? {
        command(repo, &["merge-base", "--is-ancestor", build, &head])?;
        fs::create_dir_all(old.parent().ok_or(SAVE)?).map_err(|_| SAVE)?;
        rebuild(repo, build, &old)?;
        state["previous"]["digest"] = json!(digest(&old)?);
        save(repo, state)?;
    }
    if digest(&old)? != state["previous"]["digest"] {
        return Err(BAD);
    }
    probe(&old)?;
    let undo = tempfile::tempdir_in(repo.join(CACHE)).map_err(|_| SAVE)?;
    let backup = undo.path().join("program");
    let fresh = state["goal"].is_null() && state["held"] != true;
    if fresh {
        if command(repo, &["symbolic-ref", "--short", "HEAD"])? != "main" {
            return Err(BAD);
        }
        if repo.join(BIN).exists() {
            copy_set(&repo.join(BIN), &backup)?;
        }
    }
    state["goal"] = json!(true);
    save(repo, state)?;
    let result = command(
        repo,
        &["checkout", "--no-overwrite-ignore", "--detach", &head],
    )
    .and_then(|_| deploy(repo, &old, &state["previous"], agents))
    .and_then(|()| {
        state["held"] = json!(true);
        state["goal"] = Value::Null;
        save(repo, state)
    });
    if result.is_err() && fresh {
        clean(repo)?;
        checkout_main(repo)?;
        if backup.exists() {
            copy_set(&backup, &repo.join(BIN))?;
        }
        state["held"] = json!(false);
        state["goal"] = Value::Null;
        save(repo, state)?;
        if agents && !repair_output(&["agentbrew".into(), "sync".into()], repo).0 {
            return Err("The agent sync failed. Run `agentbrew sync`, then say go back again.");
        }
        if result == Err(SWITCH) {
            return Err("The agent sync failed. Check agent sync, then say go back again.");
        }
    }
    result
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
    if matches!(message, DETACHED | LOCAL) {
        return output(json, false, message);
    }
    output(json, false, &format!("Version not switched. {message}"))
}

pub(super) struct Version {
    state: Value,
    pub notice: Option<String>,
    pub releasing: bool,
    pub warning: Option<&'static str>,
}

impl Version {
    fn unavailable(message: &'static str) -> Self {
        Self {
            state: Value::Null,
            notice: None,
            releasing: false,
            warning: Some(message),
        }
    }

    pub(super) fn open(
        repo: &Path,
        back: bool,
        next: bool,
        agents: bool,
        locked: bool,
    ) -> Check<Self> {
        let mut warning = None;
        let detached = detached(repo);
        let ordinary = !back && !next;
        let mut state = match read(repo) {
            Err(DAMAGED) if locked => {
                let quarantine = || -> Check<()> {
                    safe_to_leave(repo)?;
                    let dir = repo.join(CACHE);
                    let temp = tempfile::Builder::new()
                        .prefix("state.json.bad-")
                        .tempfile_in(&dir)
                        .map_err(|_| SAVE)?;
                    fs::rename(dir.join("state.json"), temp.path()).map_err(|_| SAVE)?;
                    temp.keep().map_err(|_| SAVE)?;
                    Ok(())
                };
                if let Err(reason) = quarantine() {
                    if reason == EDITS {
                        return if ordinary && !detached {
                            Ok(Self::unavailable(DAMAGED_EDIT))
                        } else {
                            Err(DAMAGED_EDIT)
                        };
                    }
                    if ordinary && !detached {
                        return Ok(Self::unavailable(WARNING));
                    }
                    return Err(reason);
                }
                warning = Some(DAMAGED);
                json!({"version":1,"held":false})
            }
            Err(_) if ordinary => {
                return Ok(Self::unavailable(if detached { DETACHED } else { WARNING }))
            }
            other => other?,
        };
        let idle = is_idle(&state);
        if ordinary && detached && idle && warning.is_none() {
            return Ok(Self::unavailable(DETACHED));
        }
        if !locked {
            return if ordinary && idle {
                Ok(Self::unavailable(WARNING))
            } else {
                Err(SAVE)
            };
        }
        let releasing = next || state["goal"] == false || (warning.is_some() && detached);
        if releasing {
            if idle && !detached {
                return Err("No version is held. Run /work to update.");
            }
            safe_to_leave(repo)?;
            let before = current(repo)?;
            let mut prior = state.clone();
            // A replay may itself hit a busy main. Do not queue it forever.
            if prior["goal"] == false {
                prior["goal"] = Value::Null;
            }
            let path = repo.join(CACHE).join("state.json");
            let existed = path.try_exists().map_err(|_| SAVE)?;
            state["goal"] = json!(false);
            save(repo, &state)?;
            if checkout_main(repo).is_err() {
                if current(repo)? == before {
                    if existed {
                        save(repo, &prior)?;
                    } else {
                        fs::remove_file(path).map_err(|_| SAVE)?;
                    }
                }
                return Err(BUSY);
            }
            state["held"] = json!(false);
        } else {
            if detached && idle {
                safe_to_leave(repo)?;
                return Err(DETACHED);
            }
            if let Err(reason) = settle(repo, &mut state, false) {
                if ordinary && idle {
                    return Ok(Self::unavailable(WARNING));
                }
                return Err(reason);
            }
            if state["goal"] == true || state["held"] == true {
                let checkout = state["previous"]["commit"] != current(repo)?
                    || git(repo, &["symbolic-ref", "--quiet", "HEAD"], 10).0 == 0;
                if state["goal"] == true || checkout || verify(repo, &state["previous"]).is_err() {
                    restore(repo, &mut state, agents).map_err(|reason| {
                        if reason != BAD {
                            reason
                        } else if checkout {
                            MISMATCH
                        } else {
                            PROGRAM
                        }
                    })?;
                } else if back {
                    return Err("Already held. Say take the next version to resume.");
                }
            } else if back {
                restore(repo, &mut state, agents)?;
            }
        }
        let notice = if state["held"] == true {
            Some(format!("Holding careerbrew {}. Say “take the next version” to resume. Company plugin and shared tools unchanged.",state["previous"]["commit"].as_str().ok_or(BAD)?.get(..12).ok_or(BAD)?))
        } else {
            None
        };
        Ok(Self {
            state,
            notice,
            releasing,
            warning,
        })
    }

    pub(super) fn capture(&mut self, repo: &Path) {
        if self.releasing
            || self.state.is_null()
            || self.state["unbuilt"] == true
            || !repo.join(BIN).is_file()
        {
            return;
        }
        match Capture::before(repo) {
            Ok(candidate) => {
                if candidate.publish(repo, &mut self.state).is_err() {
                    *self = Self::unavailable(WARNING);
                }
            }
            Err(SAVE) => *self = Self::unavailable(WARNING),
            Err(_) => {}
        }
    }

    pub(super) fn finish(&mut self, repo: &Path, built: bool) -> Check<()> {
        if self.releasing {
            let ready = built && probe(&repo.join(BIN)).is_ok();
            if ready && self.state["started"] == true {
                self.state["tested"] = json!(true);
            }
            self.state["started"] = json!(false);
            self.state["goal"] = Value::Null;
            self.state["unbuilt"] = json!(!ready);
            return save(repo, &self.state);
        }
        if !self.state.is_null() && settle(repo, &mut self.state, built).is_err() {
            *self = Self::unavailable(WARNING);
        }
        Ok(())
    }

    pub(super) fn report(&self, json: bool, mut result: Outcome) -> Outcome {
        if let Some(message) = self.warning {
            if json {
                if let Ok(mut row) = serde_json::from_str::<Value>(&result.stdout) {
                    let prior = row["warning"].as_str().unwrap_or_default();
                    row["warning"] = json!(format!("{message} {prior}").trim());
                    result.stdout = format!("{row}\n");
                }
            } else {
                result.stdout.insert_str(0, &format!("{message}\n"));
            }
        }
        result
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

// Plain day start also fast-forwards the source but runs no build.
pub(in super::super) fn refresh_installation(top: &str) -> Check<super::Refresh> {
    let repo = Path::new(top);
    let lock = lock(repo);
    let state = read(repo);
    if let Ok(state) = &state {
        if !state["goal"].is_null() || state["held"] == true {
            let head = super::commit(repo);
            let detached = detached(repo);
            if !state["goal"].is_null() || !detached || verify(repo, &state["previous"]).is_err() {
                eprintln!("Run /work to check the held version or finish the switch.");
            } else {
                eprintln!("Holding careerbrew {head}. Say take the next version to resume.");
            }
            return Ok(super::Refresh {
                path: super::shown(top),
                status: if detached { "detached" } else { "held" },
                before: head.clone(),
                after: head,
                behind: 0,
            });
        }
    }
    if detached(repo) {
        eprintln!("{DETACHED}");
        return Ok(super::refresh_one(top));
    }
    let mut version = match state {
        Ok(state) if lock.is_ok() => Version {
            state,
            notice: None,
            releasing: false,
            warning: None,
        },
        Err(DAMAGED) => Version::unavailable(DAMAGED_EDIT),
        _ => Version::unavailable(WARNING),
    };
    version.finish(repo, false)?;
    version.capture(repo);
    let row = super::refresh_one(top);
    version.finish(repo, false)?;
    if let Some(warning) = version.warning {
        eprintln!("{warning}");
    }
    Ok(row)
}
