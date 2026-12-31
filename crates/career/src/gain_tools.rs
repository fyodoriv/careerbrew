//! The tools a career gain can name (US-120), for the CLI and the web app: the
//! four built-ins and every `enabler` bet in `indie/bets.yaml`. The judges of any
//! other bet read its description from the project's own `VISION.md`.
use careerbrew_vault::canon::Canon;
use regex::{Captures, Regex};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The descriptions of the built-in tools, with or without a bet.
pub const BUILT_IN: [(&str, &str); 4] = [
    ("careerbrew", "a local career assistant: job-search plan and measure, interview drills, flashcards, work evidence and promotion docs"),
    ("agentbrew", "a manager for AI coding agents' skills, rules, commands and hooks across hosts"),
    ("dotfiles", "the owner's machine setup: shell, git and agent hooks, installed the same way on every machine"),
    ("tasks-md", "a plain-text task format with a linter, so agents and people share one task queue"),
];

pub const BAD_BETS: &str =
    "indie/bets.yaml cannot be read, so check it with `careerbrew data show indie/bets.yaml --keys` and fix it.";

/// The longest description a judge gets, in characters.
const MAX_ROLE: usize = 300;
/// The most of a `VISION.md` that is read.
const MAX_FILE: u64 = 64 * 1024;

/// One description for a judge.
#[derive(Debug, PartialEq, Eq)]
pub struct Role {
    pub text: String,
    /// It comes from the project's own file, so it is data, not our words.
    pub from_project: bool,
}

/// A bet id as `indie bet` makes them.
fn slug(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 60
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b))
}

fn field<'a>(value: &'a Canon, name: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
        .map(|(_, v)| v)
}

/// The enabler bets as (id, repo path), in file order.
fn enablers(root: &Path) -> Result<Vec<(String, String)>, &'static str> {
    let path = root.join("indie/bets.yaml");
    if matches!(path.try_exists(), Ok(false)) {
        return Ok(Vec::new());
    }
    let context = careerbrew_vault::transfer::Context::from_env().map_err(|_| BAD_BETS)?;
    let doc = context
        .store()
        .read_yaml(&path, Canon::Map(Vec::new()), false)
        .map_err(|_| BAD_BETS)?;
    let pairs = match field(&doc, "bets") {
        None | Some(Canon::Null) => return Ok(Vec::new()),
        Some(Canon::Map(pairs)) => pairs,
        Some(_) => return Err(BAD_BETS),
    };
    Ok(pairs
        .iter()
        .filter_map(|(id, bet)| {
            let Canon::Str(id) = id else { return None };
            let enabler = matches!(field(bet, "kind"), Some(Canon::Str(k)) if k == "enabler");
            let repo = match field(bet, "path") {
                Some(Canon::Str(repo)) => repo.clone(),
                _ => String::new(),
            };
            (enabler && slug(id)).then(|| (id.clone(), repo))
        })
        .collect())
}

/// Every name a gain can carry: the built-ins, then the other enabler bets.
pub fn names(root: &Path) -> Result<Vec<String>, &'static str> {
    let mut names: Vec<String> = BUILT_IN
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect();
    for (id, _) in enablers(root)? {
        if !names.contains(&id) {
            names.push(id);
        }
    }
    Ok(names)
}

/// The description of one tool: the built-in text, else the enabler bet's
/// `VISION.md`. The error is one sentence for the owner.
pub fn role(root: &Path, name: &str, terms: &[String]) -> Result<Role, String> {
    if let Some((_, text)) = BUILT_IN.iter().find(|(id, _)| *id == name) {
        return Ok(Role {
            text: (*text).to_owned(),
            from_project: false,
        });
    }
    let bets = enablers(root)?;
    let Some((_, repo)) = bets.iter().find(|(id, _)| id == name) else {
        return Err(format!(
            "{name} is not an enabler bet (careerbrew indie bet {name} --kind enabler)"
        ));
    };
    Ok(Role {
        text: describe(repo, name, terms)?,
        from_project: true,
    })
}

fn describe(repo: &str, name: &str, terms: &[String]) -> Result<String, String> {
    let repo = PathBuf::from(repo);
    let unreadable = || {
        format!("{name}'s VISION.md cannot be read, so make it a readable UTF-8 text file and judge the gain again")
    };
    // A relative path would read from wherever the command runs.
    if !repo.is_absolute() {
        return Err(format!(
            "{name}'s `path` in indie/bets.yaml is not a full folder path, so set it to the absolute path of its repo and judge the gain again"
        ));
    }
    let mut found = None;
    for file in ["VISION.md", "docs/VISION.md"] {
        let path = repo.join(file);
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_file() => {
                found = Some(path);
                break;
            }
            Ok(_) => return Err(unreadable()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(unreadable()),
        }
    }
    let Some(path) = found else {
        return Err(format!(
            "{name} has no VISION.md, so its judges have no description of the tool: add VISION.md (or docs/VISION.md) to its repo and judge the gain again"
        ));
    };
    let real = |path: &Path| std::fs::canonicalize(path).map_err(|_| unreadable());
    let path = real(&path)?;
    if !path.starts_with(real(&repo)?) {
        return Err(format!(
            "{name}'s VISION.md is a link that leads out of its repo, so put the file in the repo and judge the gain again"
        ));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_FILE).read_to_end(&mut bytes))
        .map_err(|_| unreadable())?;
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        // The read limit can cut the last character in two.
        Err(error) if error.error_len().is_none() && bytes.len() as u64 == MAX_FILE => {
            std::str::from_utf8(&bytes[..error.valid_up_to()]).map_err(|_| unreadable())?
        }
        Err(_) => return Err(unreadable()),
    };
    let paragraph = first_paragraph(text);
    if paragraph.is_empty() {
        return Err(format!(
            "{name}'s VISION.md has no line of text to describe the tool, so add one sentence that says what it does and judge the gain again"
        ));
    }
    let wrapper = |c: char| c.is_whitespace() || "_*`'\"“”‘’".contains(c);
    let marker = paragraph.trim_start_matches(wrapper);
    if marker
        .split_once(':')
        .is_some_and(|(word, _)| word.trim_end_matches(wrapper).eq_ignore_ascii_case("fill"))
    {
        return Err(format!(
            "{name}'s VISION.md still has its template text (FILL:), so write what the tool does and judge the gain again"
        ));
    }
    let redacted = careerbrew_policy::outputs::redact(&paragraph, terms);
    Ok(careerbrew_policy::outputs::cut(&redacted, MAX_ROLE, terms))
}

/// The first run of prose lines, on one line: no heading, table, comment,
/// code block, front matter or template paragraph. Tags and images leave
/// their line, and a line with no text left is skipped.
fn first_paragraph(text: &str) -> String {
    let Some(markup) = Markup::new() else {
        return String::new();
    };
    let lines = text.trim_start_matches('\u{feff}').lines().map(str::trim);
    let mut words: Vec<String> = Vec::new();
    let (mut fence, mut comment, mut front, mut tag) = (false, false, false, false);
    for (at, raw) in lines.enumerate() {
        if raw == "---" && (at == 0 || front) {
            front = !front;
            continue;
        }
        if raw.starts_with("```") {
            fence = !fence;
        } else if comment || raw.starts_with("<!--") {
            comment = !raw.contains("-->");
        } else if !(front || fence) {
            let line = markup.clean(raw, &mut tag, words.is_empty());
            if underline(&line) {
                // The lines above it were a title.
                words.clear();
                continue;
            }
            let emptied = line != raw && !line.chars().any(char::is_alphanumeric);
            if !(emptied
                || line.starts_with(['#', '|'])
                || line.chars().all(|c| "-*_= ".contains(c)))
            {
                words.extend(
                    line.trim_start_matches(['-', '*', '>', ' '])
                        .split(|c: char| c.is_whitespace() || c.is_control())
                        .filter(|w| !w.is_empty())
                        .map(str::to_owned),
                );
                continue;
            }
        }
        if template(&words) {
            words.clear();
        } else if !words.is_empty() {
            break;
        }
    }
    if template(&words) {
        words.clear();
    }
    words.join(" ")
}

/// The HTML and Markdown that is not text. `<https://…>` and a placeholder
/// such as `<name>` name no HTML element, so they stay.
struct Markup {
    code_or_heading: Regex,
    link: Regex,
    tag: Regex,
    image: Regex,
    empty_link: Regex,
}

impl Markup {
    fn new() -> Option<Self> {
        let new = |pattern| Regex::new(pattern).ok();
        // Quoted attributes can contain an angle bracket. A bare <source>
        // is a placeholder here; media sources have attributes.
        let attrs = r#"(?:[^<>"']|"[^"]*"|'[^']*')*"#;
        let destination = r"(?:\((?:[^()]|\([^()]*\))*\)|\[[^\]]*\])";
        Some(Self {
            code_or_heading: new(&format!(
                r"(?i)``[^`]*``|`[^`]*`|<h[1-6](?:\s{attrs})?>.*?</h[1-6]\s*>"
            ))?,
            link: new(&format!(
                r"(?i)<a\s{attrs}>.*?</a\s*>|\[[^\]]+\]{destination}"
            ))?,
            tag: new(&format!(
                r"(?i)</?(a|abbr|b|big|blockquote|br|center|code|del|details|div|em|figcaption|figure|font|footer|h[1-6]|header|hr|i|img|kbd|li|nav|ol|p|picture|pre|s|section|small|span|strong|sub|summary|sup|svg|table|tbody|td|th|thead|tr|u|ul|video)(?:[\s/]{attrs})?(?:>|$)|<source[\s/]{attrs}(?:>|$)"
            ))?,
            image: new(&format!(r"!\[[^\]]*\]{destination}"))?,
            // What is left of a badge.
            empty_link: new(&format!(r"\[\s*\]{destination}"))?,
        })
    }

    /// The text of one line. `open` says that a tag runs on to a later line.
    fn clean(&self, line: &str, open: &mut bool, leading: bool) -> String {
        // Navigation has no words outside its links and surrounding tags.
        if leading && self.link.find_iter(line).nth(1).is_some() {
            let outside = self.link.replace_all(line, "");
            if !self
                .tag
                .replace_all(&outside, "")
                .chars()
                .any(char::is_alphanumeric)
            {
                return String::new();
            }
        }
        let mut text = String::new();
        let mut at = 0;
        // The outer span wins: skip a heading containing code and keep
        // a literal heading inside code.
        for span in self.code_or_heading.find_iter(line) {
            text.push_str(&self.prose(&line[at..span.start()], open));
            if span.as_str().starts_with('`') {
                text.push_str(span.as_str());
            }
            at = span.end();
        }
        text.push_str(&self.prose(&line[at..], open));
        text.trim().to_owned()
    }

    fn prose(&self, line: &str, open: &mut bool) -> String {
        let mut rest = line;
        if *open {
            let Some((_, after)) = rest.split_once('>') else {
                return String::new();
            };
            *open = false;
            rest = after;
        }
        let text = self.tag.replace_all(rest, |found: &Captures| {
            *open |= !found[0].ends_with('>');
            if found
                .get(1)
                .is_some_and(|tag| tag.as_str().eq_ignore_ascii_case("br"))
            {
                " "
            } else {
                ""
            }
        });
        let text = self.image.replace_all(&text, "");
        self.empty_link.replace_all(&text, "").into_owned()
    }
}

/// The `===` or `---` under a title.
fn underline(line: &str) -> bool {
    !line.is_empty() && (line.chars().all(|c| c == '=') || line.chars().all(|c| c == '-'))
}

/// The opening paragraph of the `VISION.md` template, which describes no tool.
fn template(words: &[String]) -> bool {
    words
        .join(" ")
        .trim_start_matches(['_', '*'])
        .starts_with("Keep this to one screen")
}
