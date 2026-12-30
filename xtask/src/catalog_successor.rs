//! `cargo xtask catalog-successor`: freeze the action catalog, or rebuild a
//! branch's frozen pair during a merge from main. It replaces the retired
//! `scripts/catalog-successor.py` and starts no Python process.
//!
//! The catalog is the `rows` list of the generated action registry, written
//! the way `careerbrew actions --json` prints it (`json.dumps(rows,
//! indent=1)` and a newline). The capture tests still compare the frozen
//! file with the Python output, so a difference between the two fails there.
//!
//! JSON values keep their key order and their number text. A number in a
//! form Python would print differently is refused, so each written file is
//! byte-equal to the Python one.
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    os::fd::AsRawFd,
    path::Path,
    process::{Command, Stdio},
};

const FIXTURES: &str = "xtask/tests/fixtures/capture";
const CHAIN: &str = "xtask/tests/fixtures/capture/catalog-chain.in";
const REGISTRY: &str = "crates/cbcli/registry/registry.json";
const NAME: &str = "[a-z0-9]+(?:-[a-z0-9]+)*";

#[derive(Clone, Debug)]
enum Json {
    Null,
    Bool(bool),
    /// The number as written.
    Number(String),
    Str(String),
    Array(Vec<Json>),
    /// Pairs in file order. A repeated key keeps its first place and its
    /// last value, as a Python dict does.
    Object(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(pairs) => pairs.iter().find(|(name, _)| name == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn get_mut(&mut self, key: &str) -> Option<&mut Json> {
        match self {
            Json::Object(pairs) => pairs
                .iter_mut()
                .find(|(name, _)| name == key)
                .map(|(_, v)| v),
            _ => None,
        }
    }

    fn set(&mut self, key: &str, value: Json) {
        if let Some(slot) = self.get_mut(key) {
            *slot = value;
        } else if let Json::Object(pairs) = self {
            pairs.push((key.to_owned(), value));
        }
    }

    fn items(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }
}

/// Python's `==` on two parsed values: key order does not count, and two
/// numbers are equal when their values are.
fn same(left: &Json, right: &Json) -> bool {
    match (left, right) {
        (Json::Null, Json::Null) => true,
        (Json::Bool(a), Json::Bool(b)) => a == b,
        (Json::Str(a), Json::Str(b)) => a == b,
        (Json::Number(a), Json::Number(b)) => {
            a == b || matches!((a.parse::<f64>(), b.parse::<f64>()), (Ok(x), Ok(y)) if x == y)
        }
        (Json::Array(a), Json::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y))
        }
        (Json::Object(a), Json::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, x)| right.get(key).is_some_and(|y| same(x, y)))
        }
        _ => false,
    }
}

fn same_option(left: Option<&Json>, right: Option<&Json>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(a), Some(b)) => same(a, b),
        _ => false,
    }
}

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while matches!(self.text.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn word(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.text[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err("invalid JSON".into())
        }
    }

    fn hex(&mut self) -> Result<u32, String> {
        let digits = self
            .text
            .get(self.at..self.at + 4)
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .ok_or("invalid JSON")?;
        self.at += 4;
        u32::from_str_radix(digits, 16).map_err(|_| "invalid JSON".into())
    }

    fn string(&mut self) -> Result<String, String> {
        self.at += 1;
        let mut out = Vec::new();
        loop {
            let byte = *self.text.get(self.at).ok_or("invalid JSON")?;
            self.at += 1;
            match byte {
                b'"' => break,
                b'\\' => {
                    let escape = *self.text.get(self.at).ok_or("invalid JSON")?;
                    self.at += 1;
                    let ch = match escape {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let mut unit = self.hex()?;
                            if (0xd800..0xdc00).contains(&unit)
                                && self.text[self.at..].starts_with(b"\\u")
                            {
                                self.at += 2;
                                let low = self.hex()?;
                                if !(0xdc00..0xe000).contains(&low) {
                                    return Err("a lone surrogate is not supported".into());
                                }
                                unit = 0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00);
                            }
                            char::from_u32(unit).ok_or("a lone surrogate is not supported")?
                        }
                        _ => return Err("invalid JSON".into()),
                    };
                    out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                }
                0..=0x1f => return Err("invalid JSON".into()),
                _ => out.push(byte),
            }
        }
        String::from_utf8(out).map_err(|_| "invalid JSON".into())
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.at;
        while matches!(
            self.text.get(self.at),
            Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        ) {
            self.at += 1;
        }
        let token = std::str::from_utf8(&self.text[start..self.at]).map_err(|_| "invalid JSON")?;
        let digits = token.strip_prefix('-').unwrap_or(token);
        let whole = !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && !digits.starts_with('0');
        // A float must already be in the form Python prints. In the range
        // where Python prints no exponent, Rust prints the same shortest
        // digits.
        let plain_float = !token.contains(['e', 'E', '+'])
            && token.parse::<f64>().is_ok_and(|value| {
                (value == 0.0 || (1e-4..1e16).contains(&value.abs()))
                    && format!("{value:?}") == token
            });
        let whole = whole || token == "0";
        if whole || plain_float {
            Ok(Json::Number(token.to_owned()))
        } else {
            Err(format!(
                "the number {token} is not in the form Python prints"
            ))
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.space();
        let value = match self.text.get(self.at) {
            Some(b'n') => self.word("null", Json::Null)?,
            Some(b't') => self.word("true", Json::Bool(true))?,
            Some(b'f') => self.word("false", Json::Bool(false))?,
            Some(b'"') => Json::Str(self.string()?),
            Some(b'[') => {
                self.at += 1;
                let mut items = Vec::new();
                self.space();
                if self.text.get(self.at) == Some(&b']') {
                    self.at += 1;
                    return Ok(Json::Array(items));
                }
                loop {
                    items.push(self.value()?);
                    self.space();
                    match self.text.get(self.at) {
                        Some(b',') => self.at += 1,
                        Some(b']') => break,
                        _ => return Err("invalid JSON".into()),
                    }
                }
                self.at += 1;
                Json::Array(items)
            }
            Some(b'{') => {
                self.at += 1;
                let mut object = Json::Object(Vec::new());
                self.space();
                if self.text.get(self.at) == Some(&b'}') {
                    self.at += 1;
                    return Ok(object);
                }
                loop {
                    self.space();
                    if self.text.get(self.at) != Some(&b'"') {
                        return Err("invalid JSON".into());
                    }
                    let key = self.string()?;
                    self.space();
                    if self.text.get(self.at) != Some(&b':') {
                        return Err("invalid JSON".into());
                    }
                    self.at += 1;
                    let value = self.value()?;
                    object.set(&key, value);
                    self.space();
                    match self.text.get(self.at) {
                        Some(b',') => self.at += 1,
                        Some(b'}') => break,
                        _ => return Err("invalid JSON".into()),
                    }
                }
                self.at += 1;
                object
            }
            Some(b'-' | b'0'..=b'9') => self.number()?,
            _ => return Err("invalid JSON".into()),
        };
        Ok(value)
    }
}

fn parse(text: &[u8]) -> Result<Json, String> {
    let mut reader = Reader { text, at: 0 };
    let value = reader.value()?;
    reader.space();
    if reader.at == text.len() {
        Ok(value)
    } else {
        Err("invalid JSON".into())
    }
}

/// Python's `json.dumps` string form with `ensure_ascii`.
fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(ch),
            _ => {
                for unit in ch.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
}

fn write(value: &Json, indent: Option<usize>, level: usize, out: &mut String) {
    let line = |level: usize, out: &mut String| {
        if let Some(width) = indent {
            out.push('\n');
            out.push_str(&" ".repeat(width * level));
        }
    };
    let comma = if indent.is_some() { "," } else { ", " };
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Number(text) => out.push_str(text),
        Json::Str(text) => write_string(text, out),
        Json::Array(items) if items.is_empty() => out.push_str("[]"),
        Json::Object(pairs) if pairs.is_empty() => out.push_str("{}"),
        Json::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(comma);
                }
                line(level + 1, out);
                write(item, indent, level + 1, out);
            }
            line(level, out);
            out.push(']');
        }
        Json::Object(pairs) => {
            out.push('{');
            for (index, (key, item)) in pairs.iter().enumerate() {
                if index > 0 {
                    out.push_str(comma);
                }
                line(level + 1, out);
                write_string(key, out);
                out.push_str(": ");
                write(item, indent, level + 1, out);
            }
            line(level, out);
            out.push('}');
        }
    }
}

/// Python's `json.dumps(value)` or `json.dumps(value, indent=n)`.
fn dumps(value: &Json, indent: Option<usize>) -> String {
    let mut out = String::new();
    write(value, indent, 0, &mut out);
    out
}

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

#[derive(Clone, Debug, PartialEq)]
struct Reference {
    name: String,
    actions_hash: String,
    http_hash: String,
    count: usize,
    python_sources: usize,
}

impl Reference {
    fn row(&self) -> String {
        format!(
            "    (\"{}\", \"{}\", \"{}\", {}, {}),",
            self.name, self.actions_hash, self.http_hash, self.count, self.python_sources
        )
    }

    fn paths(&self) -> [String; 2] {
        ["actions", "http"].map(|kind| format!("{FIXTURES}/{kind}-reference-{}.json", self.name))
    }

    /// The frozen action and HTTP files, from the folder or from a commit.
    fn read_pair(&self, repo: &Path, commit: Option<&str>) -> Result<[Json; 2], String> {
        let mut data = Vec::new();
        for path in self.paths() {
            data.push(match commit {
                Some(commit) => git_bytes(repo, &["show", &format!("{commit}:{path}")])?,
                None => fs::read(repo.join(&path)).map_err(|error| format!("{path}: {error}"))?,
            });
        }
        if digest(&data[0]) != self.actions_hash || digest(&data[1]) != self.http_hash {
            return Err(format!("frozen bytes differ for {}", self.name));
        }
        Ok([parse(&data[0])?, parse(&data[1])?])
    }
}

fn read_chain(text: &str) -> Result<Vec<Reference>, String> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.first() != Some(&"catalog!(") || lines.last() != Some(&");") || lines.len() < 3 {
        return Err("invalid catalog chain".into());
    }
    let row = Regex::new(&format!(
        r#"^    \("({NAME})", "([0-9a-f]{{64}})", "([0-9a-f]{{64}})", ([0-9]+), ([0-9]+)\),$"#
    ))
    .unwrap();
    let mut refs = Vec::new();
    for line in &lines[1..lines.len() - 1] {
        let found = row.captures(line).ok_or("invalid catalog chain entry")?;
        let number = |index: usize| {
            found[index]
                .parse::<usize>()
                .map_err(|_| "invalid catalog chain entry")
        };
        refs.push(Reference {
            name: found[1].to_owned(),
            actions_hash: found[2].to_owned(),
            http_hash: found[3].to_owned(),
            count: number(4)?,
            python_sources: number(5)?,
        });
    }
    let names: BTreeSet<&str> = refs
        .iter()
        .map(|reference| reference.name.as_str())
        .collect();
    if names.len() != refs.len() {
        return Err("duplicate catalog name".into());
    }
    Ok(refs)
}

fn git_bytes(repo: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let done = Command::new("git")
        .args(args)
        .current_dir(repo)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("git: {error}"))?;
    if done.status.success() {
        Ok(done.stdout)
    } else {
        Err(format!("git {} failed", args.join(" ")))
    }
}

fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let text = String::from_utf8(git_bytes(repo, args)?).map_err(|_| "git output is not text")?;
    Ok(text.trim().to_owned())
}

fn revision(repo: &Path, reference: &str) -> Option<String> {
    let done = Command::new("git")
        .args(["rev-parse", "--verify", "--quiet", reference])
        .current_dir(repo)
        .output()
        .ok()?;
    done.status
        .success()
        .then(|| String::from_utf8_lossy(&done.stdout).trim().to_owned())
}

/// The chain on the target (`onto`, else main), the branch's own successor and
/// the shared base, with a merge from the target open and only the chain file in conflict.
fn branch_inputs(
    repo: &Path,
    onto: Option<&str>,
) -> Result<(Vec<Reference>, Reference, Reference), String> {
    let upstream = match onto {
        Some(onto) => revision(repo, &format!("{onto}^{{commit}}"))
            .ok_or_else(|| format!("no commit at the base ref {onto}"))?,
        None => revision(repo, "refs/remotes/origin/main")
            .or_else(|| revision(repo, "refs/heads/main"))
            .ok_or("fetch main before rebuilding")?,
    };
    let merge = revision(repo, "MERGE_HEAD");
    if merge.as_ref().is_some_and(|merge| *merge != upstream) {
        return Err(
            "the in-progress merge must come from main, or from the ref that --base names".into(),
        );
    }
    let ancestor = git(repo, &["merge-base", "HEAD", &upstream])?;
    let chain_at = |commit: &str| read_chain(&git(repo, &["show", &format!("{commit}:{CHAIN}")])?);
    let base = chain_at(&ancestor)?;
    let branch = chain_at("HEAD")?;
    let main = chain_at(&upstream)?;
    if branch[1..] != base[..]
        || main.len() <= base.len()
        || main[main.len() - base.len()..] != base[..]
    {
        return Err(
            "expected one committed branch successor and newer successors on the base".into(),
        );
    }
    if main
        .iter()
        .any(|reference| reference.name == branch[0].name)
    {
        return Err("the base already uses this successor name".into());
    }
    if merge.is_none() {
        if !git(repo, &["status", "--porcelain"])?.is_empty() {
            return Err("commit the branch changes before rebuilding".into());
        }
        let status = Command::new("git")
            .args(["merge", "--no-ff", "--no-commit", upstream.as_str()])
            .current_dir(repo)
            .stdout(Stdio::inherit())
            .status()
            .map_err(|error| format!("git: {error}"))?;
        if !matches!(status.code(), Some(0 | 1)) || revision(repo, "MERGE_HEAD") != Some(upstream) {
            return Err("could not start the merge from the base".into());
        }
    }
    let unresolved = git(repo, &["diff", "--name-only", "--diff-filter=U"])?;
    if unresolved.lines().collect::<BTreeSet<_>>() != BTreeSet::from([CHAIN]) {
        return Err("resolve and stage feature conflicts, regenerate the registry, and leave catalog-chain.in conflicted before retrying".into());
    }
    if !git(repo, &["diff", "--name-only", "--", REGISTRY])?.is_empty() {
        return Err("stage the merged registry before rebuilding".into());
    }
    Ok((main, branch[0].clone(), base[0].clone()))
}

/// What `careerbrew actions --json` prints for this checkout's registry.
fn live_catalog(repo: &Path) -> Result<String, String> {
    let text = fs::read(repo.join(REGISTRY))
        .map_err(|_| "the action registry is missing; regenerate it first")?;
    let registry = parse(&text)?;
    let rows = registry
        .get("rows")
        .ok_or("the action registry has no rows")?;
    Ok(dumps(rows, Some(1)) + "\n")
}

/// Rows by action name; a repeated name is an error.
fn by_name(rows: &Json) -> Result<Vec<(&str, &Json)>, String> {
    let mut items = Vec::new();
    for row in rows.items().ok_or("the catalog is not a list")? {
        let Some(Json::Str(name)) = row.get("name") else {
            return Err("an action has no name".into());
        };
        if items.iter().any(|(seen, _)| *seen == name.as_str()) {
            return Err("duplicate action name".into());
        }
        items.push((name.as_str(), row));
    }
    Ok(items)
}

/// Fails when the merged registry dropped an action change that only one
/// side made. The feature merge owns an edit made on both sides.
fn check_merged_rows(base: &Json, branch: &Json, main: &Json, live: &Json) -> Result<(), String> {
    fn find<'a>(rows: &[(&str, &'a Json)], key: &str) -> Option<&'a Json> {
        rows.iter()
            .find(|(name, _)| *name == key)
            .map(|(_, row)| *row)
    }
    let (base, branch, main, live) = (
        by_name(base)?,
        by_name(branch)?,
        by_name(main)?,
        by_name(live)?,
    );
    let keys: BTreeSet<&str> = [&base, &branch, &main]
        .iter()
        .flat_map(|rows| rows.iter().map(|(name, _)| *name))
        .collect();
    for key in keys {
        let (before, ours, theirs) = (find(&base, key), find(&branch, key), find(&main, key));
        let expected = if same_option(ours, before) {
            theirs
        } else if same_option(theirs, before) || same_option(theirs, ours) {
            ours
        } else {
            continue;
        };
        if !same_option(find(&live, key), expected) {
            return Err(
                "merged registry lost an action change; rebuild the registry and retry".into(),
            );
        }
    }
    Ok(())
}

/// The count of Python files under `folder`. A linked folder is not
/// followed.
fn python_sources(folder: &Path) -> usize {
    let Ok(entries) = fs::read_dir(folder) else {
        return 0;
    };
    let mut count = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let is_dir = fs::symlink_metadata(&path).is_ok_and(|data| data.is_dir());
        if is_dir {
            count += python_sources(&path);
        } else if path.is_file() && path.extension().is_some_and(|extension| extension == "py") {
            count += 1;
        }
    }
    count
}

fn generate(
    repo: &Path,
    name: Option<&str>,
    rebase: bool,
    onto: Option<&str>,
) -> Result<String, String> {
    let (chain, branch) = if rebase {
        let (main, feature, base) = branch_inputs(repo, onto)?;
        (main, Some((feature, base)))
    } else {
        let text =
            fs::read_to_string(repo.join(CHAIN)).map_err(|error| format!("{CHAIN}: {error}"))?;
        (read_chain(&text)?, None)
    };
    let name = match &branch {
        Some((feature, _)) => feature.name.clone(),
        None => name.unwrap_or_default().to_owned(),
    };
    let valid = Regex::new(&format!("^{NAME}$")).unwrap();
    if !valid.is_match(&name) || chain.iter().any(|reference| reference.name == name) {
        return Err("use a new lowercase catalog name, with words separated by hyphens".into());
    }
    let [old, mut http] = chain[0].read_pair(repo, None)?;
    let raw = live_catalog(repo)?;
    let rows = parse(raw.as_bytes())?;
    let count = rows.items().map_or(0, <[Json]>::len);
    if count == 0 || same(&rows, &old) {
        return Err(
            "expected a changed, nonempty catalog; regenerate the action registry first".into(),
        );
    }
    by_name(&rows)?;
    if let Some((feature, base)) = &branch {
        let before = base.read_pair(repo, None)?;
        let ours = feature.read_pair(repo, Some("HEAD"))?;
        check_merged_rows(&before[0], &ours[0], &old, &rows)?;
    }
    for index in [0, 4] {
        let Json::Array(cases) = &mut http else {
            return Err("the HTTP reference is not a list".into());
        };
        let case = cases
            .get_mut(index)
            .ok_or_else(|| format!("the HTTP reference has no case {index}"))?;
        let body = case
            .get_mut("body")
            .ok_or_else(|| format!("HTTP case {index} has no body"))?;
        if !body
            .get("actions")
            .is_some_and(|actions| same(actions, &old))
        {
            return Err(format!(
                "HTTP case {index} differs from the predecessor catalog"
            ));
        }
        body.set("actions", rows.clone());
        let length = dumps(body, None).len().to_string();
        case.get_mut("headers")
            .ok_or_else(|| format!("HTTP case {index} has no headers"))?
            .set("content-length", Json::Str(length));
    }
    let http_text = dumps(&http, Some(2)) + "\n";
    let reference = Reference {
        name: name.clone(),
        actions_hash: digest(raw.as_bytes()),
        http_hash: digest(http_text.as_bytes()),
        count,
        python_sources: python_sources(&repo.join("src/careerbrew")),
    };
    let paths = reference.paths();
    let mut manifest = vec!["catalog!(".to_owned(), reference.row()];
    manifest.extend(chain.iter().map(Reference::row));
    manifest.extend([");".to_owned(), String::new()]);
    let outputs = [
        (paths[0].as_str(), raw.as_bytes()),
        (paths[1].as_str(), http_text.as_bytes()),
        (CHAIN, manifest.join("\n").as_bytes()),
    ]
    .map(|(path, data)| (path.to_owned(), data.to_vec()));
    for (path, data) in &outputs[..2] {
        let file = repo.join(path);
        let on_disk = fs::read(&file).ok().filter(|_| file.is_file());
        let available = if rebase {
            let original = git_bytes(repo, &["show", &format!("HEAD:{path}")])?;
            let indexed = git_bytes(repo, &["show", &format!(":{path}")])?;
            on_disk.is_some_and(|bytes| bytes == original || bytes == *data) && indexed == original
        } else {
            git(repo, &["ls-files", "--", path])?.is_empty()
                && (!file.exists() || on_disk.is_some_and(|bytes| bytes == *data))
        };
        if file.is_symlink() || !available {
            let name = file.file_name().unwrap().to_string_lossy();
            return Err(format!("refusing to overwrite {name}"));
        }
    }
    // Publish the pointer last. Identical files from an interrupted first
    // run can be reused.
    let scratch = tempfile::tempdir_in(repo.join(FIXTURES)).map_err(|error| error.to_string())?;
    let staged = |path: &str| scratch.path().join(Path::new(path).file_name().unwrap());
    for (path, data) in &outputs {
        fs::write(staged(path), data).map_err(|error| error.to_string())?;
    }
    for (path, _) in &outputs {
        fs::rename(staged(path), repo.join(path)).map_err(|error| error.to_string())?;
    }
    if rebase {
        let mut add = vec!["add", "--"];
        add.extend(outputs.iter().map(|(path, _)| path.as_str()));
        git(repo, &add)?;
    }
    Ok(format!(
        "{name}: {count} actions, HTTP cases 0 and 4, predecessor {}\n",
        chain[0].name
    ))
}

/// An exclusive lock on the fixture folder. The drop releases it by name:
/// a program that another thread starts holds a copy of the descriptor for a
/// short time, and a close alone would leave the folder locked (#1978).
struct FolderLock(fs::File);

impl FolderLock {
    fn take(folder: fs::File) -> Result<Self, String> {
        // SAFETY: `folder` is an open descriptor for the whole call.
        if unsafe { libc::flock(folder.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(Self(folder))
    }
}

impl Drop for FolderLock {
    fn drop(&mut self) {
        // SAFETY: the file is still open. A failed unlock ends with the close.
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

/// Runs the command in `repo`. One run at a time holds a lock on the
/// fixture folder. Returns the line to print, or the error text.
pub fn run(
    repo: &Path,
    name: Option<&str>,
    rebase: bool,
    onto: Option<&str>,
) -> Result<String, String> {
    let folder = fs::File::open(repo.join(FIXTURES)).map_err(|error| error.to_string())?;
    let _lock = FolderLock::take(folder)?;
    generate(repo, name, rebase, onto)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_of_the_descriptor_does_not_keep_the_folder_locked() {
        let dir = tempfile::tempdir().unwrap();
        let open = || fs::File::open(dir.path()).unwrap();
        let folder = open();
        // A program that another thread starts holds such a copy.
        let copy = folder.try_clone().unwrap();
        let lock = FolderLock::take(folder).unwrap();
        assert!(FolderLock::take(open()).is_err());
        drop(lock);
        assert!(FolderLock::take(open()).is_ok());
        drop(copy);
    }

    #[test]
    fn a_value_is_written_as_python_writes_it() {
        let source = "{\"b\": [1, -2.5, \"\\u00e9\\ud83d\\ude00\\n\\\"\"], \"a\": {}, \"c\": [], \"d\": null, \"e\": true}";
        let value = parse(source.as_bytes()).unwrap();
        assert_eq!(dumps(&value, None), source);
        assert_eq!(
            dumps(&value, Some(1)),
            "{\n \"b\": [\n  1,\n  -2.5,\n  \"\\u00e9\\ud83d\\ude00\\n\\\"\"\n ],\n \"a\": {},\n \"c\": [],\n \"d\": null,\n \"e\": true\n}"
        );
    }

    #[test]
    fn a_number_python_would_print_differently_is_refused() {
        for token in [
            "1.50", "1e3", "1E3", "01", "1.", "-", "1e-7", "+1", "-0", "0.00001",
        ] {
            assert!(parse(token.as_bytes()).is_err(), "{token}");
        }
        for token in ["0", "-7", "1.5", "0.1", "-0.25", "100.0", "0.0001", "-0.0"] {
            assert!(parse(token.as_bytes()).is_ok(), "{token}");
        }
    }

    #[test]
    fn equality_ignores_key_order_and_number_form() {
        let one = parse(b"{\"a\": 1, \"b\": [1.0, null]}").unwrap();
        let two = parse(b"{\"b\": [1, null], \"a\": 1}").unwrap();
        assert!(same(&one, &two));
        assert!(!same(&one, &parse(b"{\"a\": 1}").unwrap()));
    }

    #[test]
    fn a_repeated_key_keeps_its_first_place_and_last_value() {
        let value = parse(b"{\"a\": 1, \"b\": 2, \"a\": 3}").unwrap();
        assert_eq!(dumps(&value, None), "{\"a\": 3, \"b\": 2}");
    }

    #[test]
    fn a_chain_is_read_and_written_back() {
        let hash = "0".repeat(64);
        let text = format!("catalog!(\n    (\"new-v2\", \"{hash}\", \"{hash}\", 3, 2),\n    (\"old-v1\", \"{hash}\", \"{hash}\", 2, 2),\n);\n");
        let refs = read_chain(&text).unwrap();
        assert_eq!(refs.len(), 2);
        assert_eq!(refs[0].row(), text.lines().nth(1).unwrap());
        for bad in [
            "catalog!(\n);\n".to_owned(),
            text.replace("new-v2", "New"),
            text.replace("old-v1", "new-v2"),
            format!("{text}\n"),
        ] {
            assert!(read_chain(&bad).is_err(), "{bad}");
        }
    }

    fn repo_root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf()
    }

    fn current(root: &Path) -> Reference {
        read_chain(&fs::read_to_string(root.join(CHAIN)).unwrap())
            .unwrap()
            .remove(0)
    }

    /// The committed pair came from Python. Writing it back must change no
    /// byte, and the stored lengths must be the lengths this code counts.
    #[test]
    fn the_frozen_pair_is_written_back_byte_for_byte() {
        let root = repo_root();
        let [actions_path, http_path] = current(&root).paths();
        let actions = fs::read(root.join(actions_path)).unwrap();
        let written = dumps(&parse(&actions).unwrap(), Some(1)) + "\n";
        assert!(written.as_bytes() == actions, "the action file differs");
        let http_bytes = fs::read(root.join(http_path)).unwrap();
        let http = parse(&http_bytes).unwrap();
        let written = dumps(&http, Some(2)) + "\n";
        assert!(written.as_bytes() == http_bytes, "the HTTP file differs");
        for index in [0, 4] {
            let case = &http.items().unwrap()[index];
            let length = dumps(case.get("body").unwrap(), None).len().to_string();
            let stored = case.get("headers").unwrap().get("content-length");
            assert!(matches!(stored, Some(Json::Str(text)) if *text == length));
        }
    }

    #[test]
    fn the_registry_rows_are_the_frozen_catalog() {
        let root = repo_root();
        let live = live_catalog(&root).unwrap();
        assert_eq!(digest(live.as_bytes()), current(&root).actions_hash);
    }

    fn git(root: &Path, args: &[&str]) -> std::process::Output {
        Command::new("git")
            .args(args)
            .current_dir(root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap()
    }

    fn ok(root: &Path, args: &[&str]) -> String {
        let done = git(root, args);
        assert!(
            done.status.success(),
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&done.stderr)
        );
        String::from_utf8(done.stdout).unwrap()
    }

    /// Rewrites the registry as Python does, with a new help text on the
    /// first or the last row when one is given.
    fn update_row(root: &Path, last: bool, help: Option<&str>) {
        let path = root.join(REGISTRY);
        let mut registry = parse(&fs::read(&path).unwrap()).unwrap();
        if let Some(help) = help {
            let Some(Json::Array(rows)) = registry.get_mut("rows") else {
                panic!("the registry has no rows");
            };
            let row = if last {
                rows.last_mut()
            } else {
                rows.first_mut()
            };
            row.unwrap().set("help", Json::Str(help.to_owned()));
        }
        fs::write(path, dumps(&registry, Some(2)) + "\n").unwrap();
    }

    fn pair(root: &Path, name: &str) -> [std::path::PathBuf; 2] {
        ["actions", "http"]
            .map(|kind| root.join(format!("{FIXTURES}/{kind}-reference-{name}.json")))
    }

    fn bytes(paths: &[std::path::PathBuf; 2]) -> [Vec<u8>; 2] {
        [fs::read(&paths[0]).unwrap(), fs::read(&paths[1]).unwrap()]
    }

    fn help_of(row: &Json) -> &str {
        match row.get("help") {
            Some(Json::Str(text)) => text,
            _ => panic!("a row has no help text"),
        }
    }

    /// The new HTTP file is the old one with the new rows and lengths in
    /// cases 0 and 4, and nothing else changed.
    fn assert_http_delta(before: &Path, after: &Path, actions: &Json) {
        let mut expected = parse(&fs::read(before).unwrap()).unwrap();
        for index in [0, 4] {
            let Json::Array(cases) = &mut expected else {
                panic!("the HTTP reference is not a list");
            };
            let body = cases[index].get_mut("body").unwrap();
            body.set("actions", actions.clone());
            let length = dumps(body, None).len().to_string();
            cases[index]
                .get_mut("headers")
                .unwrap()
                .set("content-length", Json::Str(length));
        }
        assert!(same(&parse(&fs::read(after).unwrap()).unwrap(), &expected));
    }

    #[test]
    fn a_parallel_catalog_merge_rebuilds_the_branch_pair() {
        rebuild_across(None);
    }

    /// A stack is rebuilt on a train branch while main has not moved (#1801).
    #[test]
    fn a_train_branch_can_be_the_base_of_the_rebuild() {
        rebuild_across(Some("train"));
    }

    /// Runs the real command across two synthetic catalog branches. The other
    /// successor is on `main`, or on the branch `base` names.
    fn rebuild_across(base: Option<&str>) {
        let source = repo_root();
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("checkout");
        fs::create_dir(&root).unwrap();
        ok(&root, &["init", "-b", "main"]);
        ok(&root, &["config", "user.name", "Fixture"]);
        ok(&root, &["config", "user.email", "fixture@example.invalid"]);
        // Three synthetic Python files stand for the source tree that the
        // chain counts. The text file must not count.
        for file in ["a.py", "work/b.py", "work/deep/c.py", "work/notes.txt"] {
            let path = root.join("src/careerbrew").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let first = current(&source);
        let mut copied = vec![CHAIN.to_owned(), REGISTRY.to_owned()];
        copied.extend(first.paths());
        for path in copied {
            fs::create_dir_all(root.join(&path).parent().unwrap()).unwrap();
            fs::copy(source.join(&path), root.join(&path)).unwrap();
        }
        update_row(&root, false, None);
        ok(&root, &["add", "."]);
        ok(&root, &["commit", "-m", "base catalog"]);
        let initial_chain = fs::read(root.join(CHAIN)).unwrap();
        assert!(run(&root, Some("../escape"), false, None).is_err());
        assert_eq!(fs::read(root.join(CHAIN)).unwrap(), initial_chain);
        let frozen = bytes(&pair(&root, &first.name));
        ok(&root, &["switch", "-c", "feature"]);
        update_row(&root, false, Some("synthetic feature action"));
        run(&root, Some("feature"), false, None).unwrap();
        // A second run with the same name is refused: the chain has it.
        assert!(run(&root, Some("feature"), false, None).is_err());
        ok(&root, &["add", "."]);
        ok(&root, &["commit", "-m", "feature catalog"]);
        ok(&root, &["switch", "main"]);
        if let Some(train) = base {
            ok(&root, &["switch", "-c", train]);
        }
        update_row(&root, true, Some("synthetic main action"));
        run(&root, Some("upstream"), false, None).unwrap();
        ok(&root, &["add", "."]);
        ok(&root, &["commit", "-m", "main catalog"]);
        let upstream = bytes(&pair(&root, "upstream"));
        ok(&root, &["switch", "feature"]);
        if base.is_none() {
            let merge = git(&root, &["merge", "--no-commit", "main"]);
            assert_eq!(merge.status.code(), Some(1));
            let unresolved = ok(&root, &["diff", "--name-only", "--diff-filter=U"]);
            assert_eq!(unresolved.lines().collect::<Vec<_>>(), [CHAIN]);
        } else {
            // main has no newer successor, and a missing ref starts no merge.
            assert!(run(&root, None, true, None).is_err());
            let error = run(&root, None, true, Some("absent")).unwrap_err();
            assert!(error.contains("absent"), "{error}");
            assert!(revision(&root, "MERGE_HEAD").is_none());
        }
        // An edited feature pair must survive a refusal.
        let [new_actions, new_http] = pair(&root, "feature");
        let saved = fs::read(&new_actions).unwrap();
        fs::write(&new_actions, b"pending synthetic edit").unwrap();
        assert!(run(&root, None, true, base).is_err());
        assert_eq!(fs::read(&new_actions).unwrap(), b"pending synthetic edit");
        fs::write(&new_actions, saved).unwrap();
        let line = run(&root, None, true, base).unwrap();
        assert!(line.contains("predecessor upstream"), "{line}");
        assert!(ok(&root, &["diff", "--name-only", "--diff-filter=U"]).is_empty());
        assert!(ok(&root, &["diff", "--name-only"]).is_empty());
        let rows = parse(&fs::read(&new_actions).unwrap()).unwrap();
        let items = rows.items().unwrap();
        assert_eq!(help_of(&items[0]), "synthetic feature action");
        assert_eq!(help_of(items.last().unwrap()), "synthetic main action");
        let registry = parse(&fs::read(root.join(REGISTRY)).unwrap()).unwrap();
        assert!(same(&rows, registry.get("rows").unwrap()));
        assert_http_delta(&pair(&root, "upstream")[1], &new_http, &rows);
        assert!(bytes(&pair(&root, &first.name)) == frozen);
        assert!(bytes(&pair(&root, "upstream")) == upstream);
        let chain = fs::read_to_string(root.join(CHAIN)).unwrap();
        let entry = chain.lines().nth(1).unwrap();
        for path in [&new_actions, &new_http] {
            assert!(entry.contains(&digest(&fs::read(path).unwrap())));
        }
        assert!(
            entry.ends_with(&format!(", {}, 3),", items.len())),
            "{entry}"
        );
    }
}
