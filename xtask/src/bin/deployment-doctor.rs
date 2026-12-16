//! Read-only diagnostics for one command and the two primary agent runtimes.
use careerbrew_setup::value::yaml_read;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Seek},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

const SYNC: &str = "agentbrew sync";
#[derive(Default)]
struct Report {
    failed: bool,
}
impl Report {
    fn fail(&mut self, message: &str, fix: &str) {
        println!("FAIL  {message} -> fix: {fix}");
        self.failed = true;
    }
}

fn configured(state: &Value, home: &Path, name: &str, folder: &str) -> Option<PathBuf> {
    let agent = state["agents"]
        .as_array()
        .and_then(|rows| rows.iter().rev().find(|row| row["name"] == name))
        .unwrap_or(&Value::Null);
    if agent["detected"] == false {
        return None;
    }
    let root = ["skillsDir", "commandsDir"]
        .iter()
        .filter_map(|key| agent[key].as_str())
        .find(|s| !s.is_empty())
        .map(|s| {
            let dir = s
                .strip_prefix("~/")
                .map_or_else(|| PathBuf::from(s), |rel| home.join(rel));
            dir.parent().unwrap_or(Path::new(".")).to_owned()
        })
        .unwrap_or_else(|| home.join(folder));
    (root.is_dir() || agent["detected"] == true).then_some(root)
}

fn status(executable: &Path, claude: bool) -> io::Result<&'static str> {
    let args: &[&str] = if claude {
        &["auth", "status", "--json"]
    } else {
        &["login", "status"]
    };
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    let mut child = Command::new(executable)
        .args(args)
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .spawn()?;
    let Some(result) = child.wait_timeout(Duration::from_secs(2))? else {
        let _ = child.kill();
        child.wait()?;
        return Ok("unknown");
    };
    let read = |mut f: fs::File| -> io::Result<String> {
        f.rewind()?;
        let mut text = String::new();
        f.take(65537).read_to_string(&mut text)?;
        if text.len() > 65536 {
            return Err(io::Error::other("oversized response"));
        }
        Ok(text)
    };
    let out = read(stdout)?;
    if claude {
        let data: Value = serde_json::from_str(&out).unwrap_or_default();
        Ok(match (result.code(), data["loggedIn"].as_bool()) {
            (Some(0), Some(true)) => "signed in",
            (Some(1), Some(false)) => "needs login",
            _ => "unknown",
        })
    } else if result.success() {
        Ok("signed in")
    } else if result.code() == Some(1)
        && out
            .lines()
            .chain(read(stderr)?.lines())
            .any(|l| l.trim() == "Not logged in")
    {
        Ok("needs login")
    } else {
        Ok("unknown")
    }
}

fn runtime(report: &mut Report, binary: &str, required: bool) {
    let executable = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join(binary))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        });
    if !required {
        if executable.is_some() {
            println!("ok    {binary} CLI installed; auth not checked (agent not configured)")
        } else {
            println!("ok    {binary} CLI not installed (optional; agent not configured)")
        }
        return;
    }
    let Some(path) = executable else {
        report.fail(
            &format!("{binary} CLI missing for configured agent"),
            &format!("install {binary} and add it to PATH"),
        );
        return;
    };
    let claude = binary == "claude";
    let state = status(&path, claude).unwrap_or("unknown");
    let msg = format!("{binary} CLI installed; local auth: {state}");
    let retry = if claude {
        "claude auth status --json"
    } else {
        "codex login status"
    };
    match state {
        "signed in" => println!("ok    {msg}"),
        "needs login" => report.fail(
            &msg,
            if claude {
                "claude auth login"
            } else {
                "codex login"
            },
        ),
        _ => report.fail(
            &msg,
            &format!("retry `{retry}` locally and repair the CLI before claiming agent readiness"),
        ),
    }
}

fn split(text: &str) -> Option<(Value, &str)> {
    if let Some((head, body)) = text
        .strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---"))
    {
        let metadata = yaml_read(head).ok()?;
        return Some((
            if metadata.is_null() {
                json!({})
            } else {
                metadata
            },
            body.trim(),
        ));
    }
    Some((json!({}), text.trim()))
}
fn prompt_ok(path: &Path, source: &[u8]) -> bool {
    if path.is_symlink() || !path.is_file() {
        return false;
    }
    let original = String::from_utf8_lossy(source).replace("\r\n", "\n");
    let Ok(prompt) = fs::read_to_string(path) else {
        return false;
    };
    let prompt = prompt.replace("\r\n", "\n");
    let (Some((meta, body)), Some((fields, actual))) = (split(&original), split(&prompt)) else {
        return false;
    };
    let mut expected = json!({});
    for name in ["description", "argument-hint"] {
        if let Some(value) = meta.get(name) {
            expected[name] = value.clone()
        }
    }
    expected == fields && body == actual
}

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn bridge_ok(root: &Path, hashes: &Value, source: &[u8]) -> bool {
    if root.is_symlink() {
        return false;
    }
    let mut contents = vec![];
    for name in ["references/command.md", "SKILL.md", "agents/openai.yaml"] {
        let path = root.join(name);
        if !path.is_file() || path.is_symlink() || path.parent().unwrap().is_symlink() {
            return false;
        }
        let Ok(data) = fs::read(&path) else {
            return false;
        };
        if hashes[path.to_string_lossy().as_ref()] != digest(&data) {
            return false;
        }
        contents.push(data)
    }
    let text = String::from_utf8_lossy(&contents[1]);
    contents[0] == source
        && [
            "references/command.md",
            "Keep the current approval rules",
            "Do not use shell expansion",
        ]
        .iter()
        .all(|s| text.contains(s))
        && yaml_read(&String::from_utf8_lossy(&contents[2]))
            .is_ok_and(|settings| settings["policy"]["allow_implicit_invocation"] == false)
}

fn audit(
    source: &Path,
    manifest: &Path,
    state: &Value,
    home: &Path,
) -> Result<Report, &'static str> {
    let claude = configured(state, home, "claude-code", ".claude");
    let codex = configured(state, home, "codex", ".codex");
    let required = claude.is_some() || codex.is_some();
    let mut report = Report::default();
    let doc: Value = fs::read(manifest)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let hashes = &doc["hashes"];
    let mut paths = vec![];
    if let Some(map) = hashes.as_object() {
        paths.extend(map.keys().map(PathBuf::from));
    } else if required {
        report.fail(
            "required agent command manifest missing or unreadable; agent workflows are not ready",
            SYNC,
        );
    } else {
        println!("ok    deployed commands not checked: no agentbrew manifest (agentbrew sync deploys them)");
        return Ok(report);
    }
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("invalid command")?;
    let name = source.file_name().unwrap();
    let want = fs::read(source).map_err(|_| "unreadable command")?;
    let short = |p: &Path| {
        p.strip_prefix(home).map_or_else(
            |_| p.display().to_string(),
            |s| format!("~/{}", s.display()),
        )
    };
    if let Some(client) = claude {
        let path = client.join("commands").join(name);
        if !paths.contains(&path) && fs::read(path).ok().as_ref() != Some(&want) {
            report.fail(&format!("required Claude command /{stem} missing or stale; inspect agentbrew prerequisites and preserve owner edits"),SYNC)
        }
    }
    if let Some(client) = codex {
        let suffix = Path::new("prompts").join(name);
        let bridge = format!("agentbrew-command-{stem}");
        let mut roots = std::collections::BTreeSet::from([client.join("skills").join(&bridge)]);
        for path in paths.iter().filter(|p| p.starts_with(&client)) {
            if path.ends_with(&suffix) && !prompt_ok(path, &want) {
                report.fail(&format!("/{stem} native prompt missing, edited or stale: {} (preserve owner edits before source sync)",short(path)),SYNC);
            }
            if path.ends_with(Path::new(&bridge).join("references/command.md")) {
                roots.insert(path.ancestors().nth(2).unwrap().to_owned());
            }
        }
        for root in roots {
            if !bridge_ok(&root, hashes, &want) {
                report.fail(&format!("/{stem} native command bridge missing, edited or unsafe: {} (preserve owner edits before source sync)",short(&root)),SYNC);
            }
        }
    }
    let suffix = Path::new("commands").join(name);
    let (mut edited, mut stale, mut missing) = (vec![], vec![], vec![]);
    let mut count = 0;
    for path in paths
        .iter()
        .filter(|p| p.ends_with(&suffix) && p.ancestors().nth(2).is_some_and(Path::is_dir))
    {
        count += 1;
        if !path.is_file() {
            missing.push(format!("{} (missing)", short(path)));
            continue;
        }
        let data = fs::read(path).map_err(|_| "unreadable copy")?;
        if data != want {
            if hashes[path.to_string_lossy().as_ref()] != digest(&data) {
                edited.push(short(path))
            }
            stale.push(format!("{} (older than its source)", short(path)));
        }
    }
    if count == 0 {
        if !required {
            println!("ok    /{stem} not deployed yet (optional: {SYNC})")
        }
    } else if !edited.is_empty() {
        report.fail(
            &format!(
                "/{stem} deployed copy was edited by hand, so agentbrew sync skips it: {}",
                edited.join(", ")
            ),
            "agentbrew status --verbose",
        )
    } else if !missing.is_empty() || !stale.is_empty() {
        stale.extend(missing);
        report.fail(
            &format!("/{stem} deployed copy is out of date: {}", stale.join(", ")),
            SYNC,
        )
    } else {
        println!("ok    /{stem} deployed and current ({count} copies)")
    }
    Ok(report)
}

fn run() -> Result<Report, &'static str> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [mode, state, rest @ ..] = args.as_slice() else {
        return Err("expected runtime STATE or command STATE MANIFEST SOURCE");
    };
    let home = PathBuf::from(env::var_os("HOME").ok_or("missing HOME")?);
    let saved = fs::read_to_string(state)
        .ok()
        .and_then(|text| yaml_read(&text).ok())
        .unwrap_or_default();
    if mode == "runtime" && rest.is_empty() {
        let mut report = Report::default();
        for (name, folder, bin) in [
            ("claude-code", ".claude", "claude"),
            ("codex", ".codex", "codex"),
        ] {
            runtime(
                &mut report,
                bin,
                configured(&saved, &home, name, folder).is_some(),
            )
        }
        Ok(report)
    } else if mode == "command" && rest.len() == 2 {
        audit(Path::new(&rest[1]), Path::new(&rest[0]), &saved, &home)
    } else {
        Err("expected runtime STATE or command STATE MANIFEST SOURCE")
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(r) if r.failed => ExitCode::FAILURE,
        Ok(_) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("deployment-doctor: {msg}");
            ExitCode::from(2)
        }
    }
}
