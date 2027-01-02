//! Preview the manual release files on stdout. Never modify the checkout or publish a tag.
use serde_json::{json, Value};
use std::{
    env, fs,
    process::{Command, ExitCode},
};

fn plain(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.');
    let mut result = [0; 3];
    for part in &mut result {
        let text = parts.next()?;
        if text.is_empty() || !text.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *part = text.parse().ok()?;
    }
    parts.next().is_none().then_some(result)
}

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status.success().then(|| {
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_owned()
    })
}

/// The file that names the version, its lock file, and the names inside them.
struct Home {
    manifest: &'static str,
    lock: &'static str,
    table: &'static str,
    package: &'static str,
}

fn home() -> Home {
    Home {
        manifest: careerbrew_xtask::project::VERSION,
        lock: "Cargo.lock",
        table: "package",
        package: "careerbrew-vault",
    }
}

fn current(home: &Home, project: &str, lock: &str) -> Option<String> {
    let project = toml::from_str::<toml::Value>(project).ok()?;
    let lock = toml::from_str::<toml::Value>(lock).ok()?;
    let version = project.get(home.table)?.get("version")?.as_str()?;
    let mut packages = lock
        .get("package")?
        .as_array()?
        .iter()
        .filter(|p| p.get("name").and_then(|v| v.as_str()) == Some(home.package));
    if packages.next()?.get("version")?.as_str()? != version || packages.next().is_some() {
        return None;
    }
    plain(version)?;
    Some(version.to_owned())
}

fn subject(line: &str) -> bool {
    line.rsplit_once("(#")
        .and_then(|(_, tail)| tail.strip_suffix(')'))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}

fn preview(arg: &str, next: [u64; 3]) -> Result<Value, (u8, String)> {
    let invalid = || {
        (
            1,
            "release: inconsistent project and lock versions".to_owned(),
        )
    };
    let home = home();
    let project = fs::read_to_string(home.manifest).map_err(|_| invalid())?;
    let lock = fs::read_to_string(home.lock).map_err(|_| invalid())?;
    let now = current(&home, &project, &lock).ok_or_else(invalid)?;
    if next <= plain(&now).unwrap() {
        return Err((
            2,
            format!("release: {arg} must be higher than the current version {now}"),
        ));
    }
    let unavailable = || (1, "release: could not read Git history".to_owned());
    let branch = git(&["rev-parse", "--abbrev-ref", "HEAD"]).ok_or_else(unavailable)?;
    if branch == "main" {
        return Err((
            1,
            "release: run it on a branch, then merge it through a pull request".into(),
        ));
    }
    if !git(&["status", "--porcelain"])
        .ok_or_else(unavailable)?
        .is_empty()
    {
        return Err((
            1,
            "release: the working tree has changes; commit them first".into(),
        ));
    }
    let last = git(&["describe", "--tags", "--abbrev=0", "--match", "v[0-9]*"]);
    let range = last
        .as_ref()
        .map_or("HEAD".into(), |tag| format!("{tag}..HEAD"));
    let log = git(&["log", "--no-merges", "--format=- %s", &range]).ok_or_else(unavailable)?;
    let mut entries = log
        .lines()
        .filter(|line| subject(line))
        .collect::<Vec<_>>()
        .join("\n");
    if entries.is_empty() {
        entries = format!(
            "- No merged pull requests since {}.",
            last.as_deref().unwrap_or("the first commit")
        );
    }
    if careerbrew_policy::names_private_path(&entries) {
        return Err((1, "release: private path in a changelog entry".into()));
    }
    let previous = match fs::read_to_string("CHANGELOG.md") {
        Ok(text) => text
            .split_once('\n')
            .map_or(String::new(), |(_, tail)| tail.to_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return Err((1, "release: cannot read CHANGELOG.md".into())),
    };
    let today = chrono::Utc::now().date_naive();
    let changelog = format!("# Changelog\n\n## {arg} ({today})\n\n{entries}\n{previous}");
    let old = format!("\nversion = \"{now}\"\n");
    let new = format!("\nversion = \"{arg}\"\n");
    let project = project.replacen(&old, &new, 1);
    let prefix = format!("\nname = \"{}\"", home.package);
    let lock = lock.replacen(&format!("{prefix}{old}"), &format!("{prefix}{new}"), 1);
    if current(&home, &project, &lock).as_deref() != Some(arg) {
        return Err(invalid());
    }
    let mut files = json!({(home.manifest):project,(home.lock):lock,"CHANGELOG.md":changelog});
    let manifest = careerbrew_xtask::project::PYTHON;
    if std::path::Path::new(manifest).is_file() {
        let python = Home {
            manifest,
            lock: "uv.lock",
            table: "project",
            package: "careerbrew",
        };
        let text = fs::read_to_string(manifest).map_err(|_| invalid())?;
        let updated = text.replacen(&old, &new, 1);
        let parsed = toml::from_str::<toml::Value>(&updated).map_err(|_| invalid())?;
        if updated == text
            || parsed
                .get("project")
                .and_then(|p| p.get("version"))
                .and_then(toml::Value::as_str)
                != Some(arg)
        {
            return Err(invalid());
        }
        if std::path::Path::new(python.lock).is_file()
            && git(&["ls-files", "--error-unmatch", "--", python.lock]).is_some()
        {
            let lock = fs::read_to_string(python.lock).map_err(|_| invalid())?;
            if current(&python, &text, &lock).as_deref() != Some(&now) {
                return Err(invalid());
            }
            let prefix = format!("\nname = \"{}\"", python.package);
            let lock = lock.replacen(&format!("{prefix}{old}"), &format!("{prefix}{new}"), 1);
            if current(&python, &updated, &lock).as_deref() != Some(arg) {
                return Err(invalid());
            }
            files[python.lock] = json!(lock);
        }
        files[manifest] = json!(updated);
    }
    Ok(files)
}

fn main() -> ExitCode {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let Some(version) = args
        .first()
        .filter(|_| args.len() == 1)
        .and_then(|s| plain(s))
    else {
        eprintln!("usage: scripts/release.sh <x.y.z> | tag");
        return ExitCode::from(2);
    };
    match preview(&args[0], version) {
        Ok(files) => {
            println!("{files}");
            ExitCode::SUCCESS
        }
        Err((code, why)) => {
            eprintln!("{why}");
            ExitCode::from(code)
        }
    }
}
