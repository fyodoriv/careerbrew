//! `privacy scan`, shared by `careerbrew-native` and the small `careerbrew-scan`
//! program of the leak check (#3179). `scripts/build-native.sh --scan-key`
//! hashes this crate and the crates below it, not the command crate.
use careerbrew_policy::canary::{leak_spans, Span};
use std::path::{Path, PathBuf};

/// The files whose presence means that there can be terms.
const REDACT_INPUTS: &[&str] = &["sensitive-terms.txt", "profile.yaml", "plugins.lock.json"];

/// The words of one `privacy scan`.
pub struct Request<'a> {
    pub files: &'a [String],
    pub repo: Option<&'a str>,
    pub staged: bool,
    pub show: bool,
}

/// The report text that the caller still has to print, and the exit code.
pub struct Answer {
    pub stdout: String,
    pub code: i32,
}

/// Why the scan did not finish. `careerbrew-native` answers each one;
/// `careerbrew-scan` passes all of them to it.
pub enum Stop {
    /// An `error:` line that `cli.main` prints, after `printed`.
    Error {
        class: &'static str,
        message: String,
        printed: String,
    },
    /// A named draft exists and cannot be opened.
    Unopened,
    /// An input cannot be read.
    Unread,
}

fn error(class: &'static str, message: impl Into<String>) -> Stop {
    Stop::Error {
        class,
        message: message.into(),
        printed: String::new(),
    }
}

/// Every redaction term, longest first, and true when a plugin makes two
/// terms of one length overlap. None when a source of terms cannot be read,
/// or `CAREERBREW_HOME` names another folder than `root`.
pub fn all_terms(root: &Path) -> Option<(Vec<String>, bool)> {
    if REDACT_INPUTS
        .iter()
        .all(|file| matches!(root.join(file).try_exists(), Ok(false)))
    {
        return Some((Vec::new(), false));
    }
    if std::env::var_os("CAREERBREW_HOME")
        .map(PathBuf::from)
        .as_deref()
        != Some(root)
    {
        return None;
    }
    let plugins = crate::redaction::installed()?;
    let terms = crate::redaction::sensitive_terms(root, &plugins)?;
    let ties = !plugins.is_empty() && careerbrew_policy::canary::overlapping_ties(&terms);
    Some((terms, ties))
}

/// One `say` line: the text with every term redacted.
pub fn say_text(text: &str, terms: &[String]) -> String {
    if terms.is_empty() {
        return format!("{text}\n");
    }
    format!("{}\n", careerbrew_policy::outputs::redact(text, terms))
}

/// The text `str(Path(name))` prints: no empty or `.` parts.
pub fn pathlib_str(name: &str) -> String {
    let lead = if name.starts_with("//") && !name.starts_with("///") {
        "//"
    } else if name.starts_with('/') {
        "/"
    } else {
        ""
    };
    let parts: Vec<&str> = name
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if lead.is_empty() && parts.is_empty() {
        ".".to_owned()
    } else {
        format!("{lead}{}", parts.join("/"))
    }
}

/// The checkout a repo scan reads when `--repo` names none.
pub fn checkout_root() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_NATIVE_REPO") {
        Ok(repo) if repo.starts_with('/') => Some(PathBuf::from(repo)),
        Ok(_) => None,
        Err(_) => Some(careerbrew_vault::checkout::program()),
    }
}

/// What one draft holds, as `privacy.scan_files` reads it.
enum Draft {
    UnderRoot,
    NotText,
    /// The text after Python's universal newlines.
    Text(String),
}

/// The draft as Python's `read_text` gives it (universal newlines).
fn draft_of(bytes: Vec<u8>) -> Draft {
    match String::from_utf8(bytes) {
        Ok(text) => Draft::Text(text.replace("\r\n", "\n").replace('\r', "\n")),
        Err(_) => Draft::NotText,
    }
}

/// `Path(name).expanduser()` for `~` and `~/`; None for another user's home.
fn draft_name(name: &str, home: &str) -> Option<String> {
    let plain = pathlib_str(name);
    if !plain.starts_with('~') {
        return Some(plain);
    }
    let rest = plain.strip_prefix('~')?;
    (rest.is_empty() || rest.starts_with('/')).then(|| pathlib_str(&format!("{home}{rest}")))
}

/// Redacts the report's lines as `cmd_privacy_scan` does. With `--show` each
/// matched text goes to `/dev/tty` only, after its line.
fn answer(
    rows: Vec<(String, Option<String>)>,
    hint: bool,
    code: i32,
    terms: &[String],
    ties: bool,
) -> Result<Answer, Stop> {
    use std::io::{IsTerminal as _, Write as _};
    let mut out = String::new();
    // On a terminal the two streams share the screen, so print in order.
    let live = std::io::stdout().is_terminal();
    for (line, secret) in rows {
        let line = if ties {
            careerbrew_policy::outputs::redact_union(&line, terms)
        } else {
            line
        };
        out.push_str(&say_text(&line, terms));
        let Some(secret) = secret else {
            continue;
        };
        if live {
            print!("{out}");
            std::io::stdout().flush().map_err(|_| Stop::Unread)?;
            out.clear();
        }
        let sent = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/tty")
            .and_then(|mut tty| tty.write_all(format!("{secret}\n").as_bytes()));
        if sent.is_err() {
            return Err(Stop::Error {
                class: "valueerror",
                message:
                    "--show prints to your own terminal only; run it there, not through an agent"
                        .into(),
                printed: out,
            });
        }
    }
    if hint {
        out.push_str(&say_text(
            "see each matched text yourself: add --show (prints the term; never paste it into chat or an issue)",
            terms,
        ));
    }
    Ok(Answer { stdout: out, code })
}

/// Scans the named drafts, or else the repo. `terms` and `ties` are those of
/// `all_terms(root)`.
pub fn run(request: &Request, root: &Path, terms: &[String], ties: bool) -> Result<Answer, Stop> {
    let Request {
        files,
        repo,
        staged,
        show,
    } = *request;
    let repo = repo.filter(|name| !name.is_empty());
    if files.is_empty() {
        let repo = match repo {
            Some(name) => PathBuf::from(name),
            None => checkout_root().ok_or(Stop::Unread)?,
        };
        let report = crate::leak_check::scan_repo(&repo, staged, terms);
        let code = i32::from(!report.findings.is_empty());
        let hint = !show && !report.spans.is_empty();
        return answer(report.shown(show), hint, code, terms, ties);
    }
    if staged || repo.is_some() {
        return Err(error(
            "valueerror",
            "--file scans the files you name only; drop --staged and --repo",
        ));
    }
    // `Path.home()` and `paths.data_root()` as Python prints them.
    let home = std::env::var("HOME")
        .ok()
        .filter(|home| !home.is_empty())
        .ok_or(Stop::Unread)?;
    let home = pathlib_str(&home);
    let plain_root = pathlib_str(root.to_str().ok_or(Stop::Unread)?);
    let real_root = std::fs::canonicalize(root).map_err(|_| Stop::Unread)?;
    let real_name = real_root.to_str().ok_or(Stop::Unread)?;
    let mut names = vec![real_name.to_owned(), plain_root];
    let prefix = format!("{home}/");
    let tilde: Vec<String> = names
        .iter()
        .filter(|name| name.starts_with(&prefix))
        .map(|name| format!("~{}", &name[home.len()..]))
        .collect();
    names.extend(tilde);
    // Every draft is read before anything prints, and the first missing one
    // ends the run with no report.
    let mut drafts = Vec::new();
    for name in files {
        let name = draft_name(name, &home).ok_or(Stop::Unread)?;
        match std::fs::metadata(&name) {
            Ok(meta) if meta.is_file() => {}
            Err(failed)
                if !matches!(
                    failed.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                return Err(Stop::Unopened)
            }
            _ => {
                let message = format!("privacy scan: no such draft file: {name}");
                return Err(error("filenotfounderror", message));
            }
        }
        let real = std::fs::canonicalize(&name).map_err(|_| Stop::Unread)?;
        let draft = if real.starts_with(&real_root) {
            Draft::UnderRoot
        } else {
            draft_of(std::fs::read(&name).map_err(|_| Stop::Unread)?)
        };
        drafts.push((name, draft));
    }
    // `ScanReport`: the findings in order, and the term matches by
    // (path, term id), each (line, how, match) once.
    let mut findings: Vec<(&str, String)> = Vec::new();
    let mut spans: Vec<(&str, Span)> = Vec::new();
    let mut scanned = 0usize;
    for (name, draft) in &drafts {
        let name = name.as_str();
        match draft {
            Draft::UnderRoot => findings.push((name, "path-under-private".to_owned())),
            Draft::NotText => findings.push((name, "not-text".to_owned())),
            Draft::Text(text) => {
                scanned += 1;
                let text = careerbrew_policy::text::normalize(text);
                for span in leak_spans(&text, terms) {
                    let same = |row: &(&str, Span)| row.0 == name && row.1.term_id == span.term_id;
                    if !spans.iter().any(same) {
                        findings.push((name, span.term_id.clone()));
                    }
                    if !spans.iter().any(|row| same(row) && row.1 == span) {
                        spans.push((name, span));
                    }
                }
                if careerbrew_policy::names_private_path(&text) {
                    findings.push((name, "mentions-private-path".to_owned()));
                }
                if names.iter().any(|n| text.contains(n.as_str())) {
                    findings.push((name, "mentions-data-root".to_owned()));
                }
            }
        }
    }
    let mut rows = Vec::new();
    for (path, why) in &findings {
        let mut matched = spans
            .iter()
            .filter(|(at, span)| at == path && span.term_id == *why)
            .peekable();
        if matched.peek().is_none() {
            rows.push((format!("LEAK  {path}: {why}"), None));
        }
        for (_, span) in matched {
            let secret = show.then(|| format!("      line {}: {}", span.line, span.matched));
            let line = format!("LEAK  {path}:{}: {why} ({})", span.line, span.how);
            rows.push((line, secret));
        }
    }
    let total = format!(
        "privacy scan: {scanned} file(s), {} finding(s)",
        findings.len()
    );
    rows.push((total, None));
    let code = i32::from(!findings.is_empty());
    answer(rows, !show && !spans.is_empty(), code, terms, ties)
}
