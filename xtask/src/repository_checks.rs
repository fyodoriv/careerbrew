//! Native checks for the xtask source allowlist and pure policy crate.
use regex::Regex;
use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

fn suggestion(raw: &[u8]) -> String {
    if let Ok(path) = std::str::from_utf8(raw) {
        if path.chars().all(careerbrew_policy::text::is_printable) {
            let mut line = "!/".to_owned();
            for c in path.chars() {
                if "\\*?[]".contains(c) {
                    line.push('\\');
                }
                line.push(c);
            }
            return line;
        }
    }
    // Match ascii(os.fsdecode(path)), including surrogate-escaped bytes.
    let quote = if raw.contains(&b'\'') && !raw.contains(&b'"') {
        '"'
    } else {
        '\''
    };
    let mut result = format!("Rename the file with non-printable characters first: {quote}");
    for chunk in raw.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c {
                '\n' => result.push_str("\\n"),
                '\t' => result.push_str("\\t"),
                '\r' => result.push_str("\\r"),
                c if c == quote || c == '\\' => {
                    result.push('\\');
                    result.push(c);
                }
                ' '..='~' => result.push(c),
                c if c as u32 <= 255 => result.push_str(&format!("\\x{:02x}", c as u32)),
                c if c as u32 <= 65535 => result.push_str(&format!("\\u{:04x}", c as u32)),
                c => result.push_str(&format!("\\U{:08x}", c as u32)),
            }
        }
        for b in chunk.invalid() {
            result.push_str(&format!("\\udc{b:02x}"));
        }
    }
    result.push(quote);
    result
}

pub fn ignored() -> ExitCode {
    let listing = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--",
            "xtask/src",
            "xtask/tests",
        ])
        .output();
    let Ok(out) = listing else {
        eprintln!("cannot run git ls-files");
        return ExitCode::FAILURE;
    };
    if !out.status.success() {
        eprintln!("cannot list ignored xtask sources");
        return ExitCode::FAILURE;
    }
    let mut files = out
        .stdout
        .split(|b| *b == 0)
        .filter(|p| p.ends_with(b".rs"))
        .peekable();
    if files.peek().is_none() {
        return ExitCode::SUCCESS;
    }
    eprintln!("Ignored xtask Rust sources. For each intended source, add its rule to .gitignore and stage the file:");
    for path in files {
        eprintln!("{}", suggestion(path));
    }
    ExitCode::FAILURE
}

const RULES: &[(&str, &str)] = &[
    ("std::fs", r#"\bstd\s*::\s*fs\b"#),
    ("std::env", r#"\bstd\s*::\s*env\b"#),
    ("std::process", r#"\bstd\s*::\s*process\b"#),
    ("std::net", r#"\bstd\s*::\s*net\b"#),
    ("std::io", r#"\bstd\s*::\s*io\b"#),
    ("std::os", r#"\bstd\s*::\s*os\b"#),
    ("std::time", r#"\bstd\s*::\s*time\b"#),
    ("std::thread", r#"\bstd\s*::\s*thread\b"#),
    (
        "std::{...} import of fs, env, process, net, io, os, time or thread",
        r#"\bstd\s*::\s*\{[^}]*\b(?:fs|env|process|net|io|os|time|thread)\b"#,
    ),
    ("SystemTime", r#"\bSystemTime\b"#),
    ("Instant", r#"\bInstant\b"#),
    (
        "RNG",
        r#"\b(?:rand|getrandom|fastrand|RandomState|thread_rng|OsRng)\b"#,
    ),
    ("env! or option_env! macro", r#"\b(?:option_)?env!\s*\("#),
    ("include! macro", r#"\binclude(?:_str|_bytes)?!\s*\("#),
    ("extern block", r#"\bextern\s+\"C\""#),
    ("unsafe", r#"\bunsafe\b"#),
    ("print macro", r#"\b(?:e?print(?:ln)?|dbg)!\s*\("#),
];

fn sources(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            sources(&path, files)?;
        } else if path.extension().is_some_and(|e| e == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

fn check(root: &Path) -> io::Result<Vec<String>> {
    let mut files = vec![];
    let src = root.join("src");
    sources(&src, &mut files)?;
    files.sort();
    let name = root.file_name().unwrap_or_default().to_string_lossy();
    let rules: Vec<_> = RULES
        .iter()
        .map(|(name, re)| (name, Regex::new(re).unwrap()))
        .collect();
    let strings = Regex::new(r#""(?:\\.|[^"\\])*""#).unwrap();
    let code = |text: &str| {
        strings
            .replace_all(text, "\"\"")
            .split("//")
            .next()
            .unwrap()
            .to_owned()
    };
    let mut findings = vec![];
    for path in files {
        if path.starts_with(src.join("bin")) {
            continue;
        }
        let rel = path.strip_prefix(root).unwrap().display();
        let mut block = false;
        for (number, raw) in fs::read_to_string(&path)?.lines().enumerate() {
            let mut line = raw.to_owned();
            if block {
                let Some((_, rest)) = line.split_once("*/") else {
                    continue;
                };
                line = rest.to_owned();
                block = false;
            }
            while code(&line).contains("/*") {
                let (head, tail) = line.split_once("/*").unwrap();
                if let Some((_, rest)) = tail.split_once("*/") {
                    line = format!("{head} {rest}");
                } else {
                    line = head.into();
                    block = true;
                }
            }
            let line = code(&line);
            for (rule, re) in &rules {
                if re.is_match(&line) {
                    findings.push(format!("{name}/{rel}:{}: {rule}", number + 1));
                }
            }
        }
    }
    let manifest: toml::Table = toml::from_str(&fs::read_to_string(root.join("Cargo.toml"))?)
        .map_err(|_| io::Error::other("invalid manifest"))?;
    for section in ["dependencies", "build-dependencies"] {
        if let Some(table) = manifest.get(section) {
            let deps = table
                .as_table()
                .ok_or_else(|| io::Error::other("invalid dependencies"))?;
            let mut names: Vec<_> = deps.keys().collect();
            names.sort();
            for dep in names {
                if !matches!(
                    dep.as_str(),
                    "serde_json" | "sha2" | "unicode-normalization"
                ) {
                    findings.push(format!(
                        "{name}/Cargo.toml: {section} {dep} is not on the pure list"
                    ));
                }
            }
        }
    }
    if root.join("build.rs").exists() {
        findings.push(format!(
            "{name}/build.rs: a build script runs code at build time"
        ));
    }
    Ok(findings)
}

pub fn policy(args: &[OsString]) -> ExitCode {
    let root = match args {
        [] => Path::new("crates/policy"),
        [path] => Path::new(path),
        _ => {
            eprintln!("usage: cargo xtask policy-no-io [<crate-dir>]");
            return ExitCode::from(2);
        }
    };
    if !root.join("Cargo.toml").is_file() || !root.join("src").is_dir() {
        eprintln!("policy-no-io: the policy crate is missing");
        return ExitCode::from(2);
    }
    let Ok(findings) = check(root) else {
        eprintln!("policy-no-io: cannot read policy sources");
        return ExitCode::from(2);
    };
    for finding in &findings {
        println!("{finding}");
    }
    println!("policy-no-io: {} finding(s)", findings.len());
    ExitCode::from(u8::from(!findings.is_empty()))
}
