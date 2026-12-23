//! Select, inspect and export the public files from a commit without checking it out.
#[path = "release-tree/audit.rs"]
mod audit;
#[path = "release-tree/media.rs"]
mod media;
#[path = "release-tree/pattern.rs"]
mod pattern;
#[path = "release-tree/readiness.rs"]
mod readiness;

use regex::Regex;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::OsStr,
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{symlink, PermissionsExt},
    },
    path::{Component, Path},
    process::{Command, ExitCode, Stdio},
};
type Result<T> = io::Result<T>;
const LIST: &str = "config/public-release-exclude.txt";
const SIGNATURES: &str = "docs/proof/public-readiness.md";
fn error(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

struct Blob {
    entry: String,
    oid: String,
    mode: String,
    bytes: Vec<u8>,
}
struct Tree {
    commit: String,
    files: BTreeMap<String, Blob>,
    order: Vec<String>,
    omitted: BTreeSet<String>,
    drop: Vec<String>,
    keep: Vec<String>,
    released: bool,
    problem: Option<(usize, &'static str)>,
}
fn covers(rule: &str, path: &str) -> bool {
    if rule.ends_with('/') {
        path.starts_with(rule)
    } else {
        path == rule
    }
}
fn matches(rules: &[String], path: &str) -> bool {
    rules.iter().any(|rule| covers(rule, path))
}
fn git(args: &[&str]) -> Result<String> {
    let output = Command::new("git").args(args).output()?;
    if !output.status.success() {
        return Err(error(format!("git {} failed", args[0])));
    }
    String::from_utf8(output.stdout).map_err(|_| error("unsupported non-UTF-8 tree entry"))
}

fn load_blobs(files: &mut BTreeMap<String, Blob>) -> Result<()> {
    let mut child = Command::new("git")
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut read = || -> Result<()> {
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        for file in files.values_mut() {
            writeln!(input, "{}", file.oid)?;
            let mut header = String::new();
            output.read_line(&mut header)?;
            let mut fields = header.split_whitespace();
            if fields.next() != Some(&file.oid) || fields.next() != Some("blob") {
                return Err(error("invalid blob"));
            }
            let size = fields
                .next()
                .and_then(|n| n.parse().ok())
                .ok_or_else(|| error("invalid blob size"))?;
            file.bytes.resize(size, 0);
            output.read_exact(&mut file.bytes)?;
            let mut end = [0];
            output.read_exact(&mut end)?;
            if end != *b"\n" {
                return Err(error("invalid blob terminator"));
            }
        }
        Ok(())
    };
    let result = read();
    if !child.wait()?.success() {
        return Err(error("git cat-file failed"));
    }
    result
}

impl Tree {
    fn select(reference: &str, released: bool) -> Result<Self> {
        let commit = git(&[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &format!("{reference}^{{commit}}"),
        ])
        .map_err(|_| error("the ref is not a commit"))?
        .trim()
        .to_owned();
        if !matches!(commit.len(), 40 | 64) || !commit.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(error("the ref is not a commit"));
        }
        let mut files = BTreeMap::new();
        let mut order = vec![];
        let mut modules = 0;
        for entry in git(&["ls-tree", "-r", "-z", &commit])?.split_terminator('\0') {
            let (meta, path) = entry.split_once('\t').ok_or_else(|| error("bad listing"))?;
            let mut fields = meta.split(' ');
            let mode = fields.next().unwrap_or_default();
            if fields.next() != Some("blob") {
                modules += 1;
                continue;
            }
            let oid = fields.next().ok_or_else(|| error("missing object"))?;
            if !matches!(mode, "100644" | "100755" | "120000")
                || Path::new(path)
                    .components()
                    .any(|part| !matches!(part, Component::Normal(_)))
            {
                return Err(error("unsafe tree entry"));
            }
            files.insert(
                path.to_owned(),
                Blob {
                    entry: entry.to_owned(),
                    mode: mode.to_owned(),
                    oid: oid.to_owned(),
                    bytes: vec![],
                },
            );
            order.push(path.to_owned());
        }
        let list = files
            .get(LIST)
            .map(|file| git(&["cat-file", "blob", &file.oid]))
            .transpose()?;
        let (mut drop, mut keep) = (vec![], vec![]);
        for rule in list
            .as_deref()
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
        {
            if let Some(path) = rule.strip_prefix('!') {
                keep.push(path.trim().to_string())
            } else {
                drop.push(rule.to_string())
            }
        }
        let dropped: BTreeSet<_> = files
            .keys()
            .filter(|p| matches(&drop, p))
            .cloned()
            .collect();
        let omitted: BTreeSet<_> = dropped
            .iter()
            .filter(|p| !matches(&keep, p))
            .cloned()
            .collect();
        let lower: Vec<_> = drop.iter().map(|s| s.to_lowercase()).collect();
        let variants = files
            .keys()
            .filter(|p| !dropped.contains(*p) && matches(&lower, &p.to_lowercase()))
            .count();
        let stale = if released {
            keep.iter()
                .filter(|r| !files.keys().any(|p| covers(r, p)))
                .count()
        } else {
            drop.iter()
                .filter(|r| !files.keys().any(|p| covers(r, p)))
                .count()
                + keep
                    .iter()
                    .filter(|r| !dropped.iter().any(|p| covers(r, p)))
                    .count()
        };
        let problem = if modules > 0 {
            Some((modules, "the tree holds a submodule"))
        } else if list.is_none() {
            Some((0, "the exclusion list is missing"))
        } else if drop.is_empty() {
            Some((0, "no line of the exclusion list leaves a path out"))
        } else if omitted.len() == files.len() {
            Some((omitted.len(), "the exclusion list leaves every file out"))
        } else if omitted.contains(LIST) {
            Some((1, "the exclusion list leaves itself out"))
        } else if variants > 0 {
            Some((
                variants,
                "a path differs from a line of the exclusion list only by letter case",
            ))
        } else if released && !omitted.is_empty() {
            Some((
                omitted.len(),
                "the release commit holds files that the exclusion list leaves out",
            ))
        } else if stale > 0 {
            Some((stale, "a line of the exclusion list matches no file"))
        } else if !released && omitted.is_empty() {
            Some((0, "the exclusion list leaves no file out"))
        } else {
            None
        };
        files.retain(|p, _| !omitted.contains(p));
        order.retain(|p| !omitted.contains(p));
        Ok(Self {
            commit,
            files,
            order,
            omitted,
            drop,
            keep,
            released,
            problem,
        })
    }
    fn require_valid(&self) -> Result<()> {
        match self.problem {
            Some((count, note)) => Err(error(format!("{LIST}: {note} ({count})"))),
            None => Ok(()),
        }
    }

    fn gone(&self, path: &str, folder: bool) -> bool {
        if self.files.contains_key(path) {
            return false;
        }
        let prefix = format!("{path}/");
        let empty = || folder && !self.files.keys().any(|p| p.starts_with(&prefix));
        if self.released {
            (matches(&self.drop, path) && !matches(&self.keep, path))
                || (self
                    .drop
                    .iter()
                    .any(|r| r.ends_with('/') && prefix.starts_with(r))
                    && empty())
        } else {
            self.omitted.contains(path)
                || (self.omitted.iter().any(|p| p.starts_with(&prefix)) && empty())
        }
    }
    fn review_hash(&self) -> String {
        let listing = self
            .order
            .iter()
            .filter(|p| p.as_str() != SIGNATURES)
            .map(|p| self.files[p].entry.as_str())
            .collect::<Vec<_>>()
            .join("\0");
        format!("{:x}", Sha256::digest(listing.as_bytes()))
    }
    fn tree_id(&self) -> Result<String> {
        let tmp = tempfile::tempdir()?;
        let mut remove = tempfile::tempfile()?;
        for path in &self.omitted {
            write!(remove, "{path}\0")?
        }
        use io::Seek;
        remove.rewind()?;
        let mut result = String::new();
        for args in [
            &["read-tree", self.commit.as_str()][..],
            &["update-index", "--force-remove", "-z", "--stdin"],
            &["write-tree"],
        ] {
            let mut cmd = Command::new("git");
            cmd.env("GIT_INDEX_FILE", tmp.path().join("index"))
                .args(args);
            if args[0] == "update-index" {
                cmd.stdin(remove.try_clone()?);
            }
            let out = cmd.output()?;
            if !out.status.success() {
                return Err(error(format!("git {} failed", args[0])));
            }
            result = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        }
        Ok(result)
    }
    fn export(&self, target: &Path) -> Result<()> {
        if target.is_symlink()
            || target.try_exists()? && (!target.is_dir() || target.read_dir()?.next().is_some())
        {
            return Err(error("the release tree folder must be new or empty"));
        }
        let absolute = std::path::absolute(target)?;
        let mut ancestor = absolute.as_path();
        while !ancestor.try_exists()? {
            // A dangling symlink cannot serve as an export parent.
            if ancestor.is_symlink() {
                return Err(error("the release tree parent cannot be resolved"));
            }
            ancestor = ancestor.parent().ok_or_else(|| error("no export parent"))?;
        }
        let suffix = absolute.strip_prefix(ancestor).unwrap();
        if suffix
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(error("the release tree parent cannot be resolved"));
        }
        let resolved = ancestor.canonicalize()?.join(suffix);
        if absolute.ancestors().any(Path::is_symlink) {
            let checkout =
                fs::canonicalize(git(&["rev-parse", "--show-toplevel"])?.trim_end_matches('\n'))?;
            if resolved.starts_with(checkout) {
                return Err(error("the release tree parent points into the checkout"));
            }
        }
        let target = resolved.as_path();
        fs::create_dir_all(target)?;
        // Create directories and regular files before links. Never follow an
        // exported link while creating another entry on case-folding systems.
        for (name, file) in &self.files {
            let path = target.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            if file.mode == "120000" {
                continue;
            }
            let mut handle = fs::File::create_new(path)?;
            handle.write_all(&file.bytes)?;
            handle.set_permissions(fs::Permissions::from_mode(if file.mode == "100755" {
                0o755
            } else {
                0o644
            }))?;
        }
        for (name, file) in &self.files {
            if file.mode == "120000" {
                symlink(OsStr::from_bytes(&file.bytes), target.join(name))?
            }
        }
        Ok(())
    }
}

fn binary(path: &str, data: &[u8]) -> bool {
    data.contains(&0)
        || data.starts_with(b"\xff\xfe")
        || data.starts_with(b"\xfe\xff")
        || media::named(path)
        || opaque_media(path, data)
}

fn opaque_media(path: &str, data: &[u8]) -> bool {
    const NAMES: &[&str] = &[
        "jpg", "jpeg", "gif", "webp", "pdf", "ico", "bmp", "tif", "tiff", "heic", "avif", "mp3",
        "mp4", "m4a", "mov", "ogg", "webm", "flac", "woff", "woff2", "ttf", "otf", "eot", "zip",
        "gz", "tgz", "bz2", "xz", "7z", "tar", "jar", "whl", "dmg", "docx", "xlsx", "pptx",
    ];
    const MAGIC: &[&[u8]] = &[
        b"\xff\xd8\xff",
        b"GIF8",
        b"%PDF-",
        b"PK\x03\x04",
        b"\x1f\x8b",
        b"wOFF",
        b"wOF2",
        b"OTTO",
        b"BZh",
        b"\xfd7zXZ",
        b"7z\xbc\xaf",
        b"ID3",
        b"OggS",
        b"fLaC",
    ];
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| NAMES.contains(&ext.to_ascii_lowercase().as_str()))
        || MAGIC.iter().any(|magic| data.starts_with(magic))
        || (data.starts_with(b"RIFF") && data.get(8..12) != Some(b"WAVE"))
}

fn normalize(here: &str, link: &str, escapes: &Regex) -> String {
    let raw = link.split(['#', '?']).next().unwrap();
    let decoded = escapes.replace_all(raw, |c: &regex::Captures<'_>| {
        let bytes: Vec<_> = c[0]
            .as_bytes()
            .as_chunks::<3>()
            .0
            .iter()
            .map(|part| u8::from_str_radix(std::str::from_utf8(&part[1..]).unwrap(), 16).unwrap())
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let mut parts = vec![];
    let base = if decoded.starts_with('/') { "" } else { here };
    for part in base.split('/').chain(decoded.split('/')) {
        match part {
            "" | "." => (),
            ".." if !parts.is_empty() && parts.last() != Some(&"..") => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}
fn dangling(tree: &Tree) -> Result<BTreeMap<&str, usize>> {
    let mut counts = BTreeMap::new();
    let prefixes = tree
        .drop
        .iter()
        .map(|s| regex::escape(s))
        .collect::<Vec<_>>()
        .join("|");
    let plain = Regex::new(&format!(
        r"(?:^|[^A-Za-z0-9_./-])((?:{prefixes})[A-Za-z0-9_./-]*)"
    ))
    .map_err(|_| error("exclusion rules too large"))?;
    let md = Regex::new(r"\]\(\s*<?([^)\s>]+)").unwrap();
    let scheme = Regex::new(r"^[A-Za-z][A-Za-z0-9+.-]*:").unwrap();
    let escapes = Regex::new(r"(?:%[0-9a-fA-F]{2})+").unwrap();
    let extension = Regex::new(r"\.[A-Za-z0-9]+$").unwrap();
    for (path, file) in &tree.files {
        if path == LIST || file.bytes.contains(&0) {
            continue;
        }
        let text = String::from_utf8_lossy(&file.bytes);
        let here = path.rsplit_once('/').map_or("", |(here, _)| here);
        let mut found = BTreeSet::new();
        let mut link = |url: &str| {
            if !url.starts_with('#') && !scheme.is_match(url) {
                let target = normalize(here, url, &escapes);
                if tree.gone(&target, true) {
                    found.insert(target);
                }
            }
        };
        if file.mode == "120000" {
            link(&text)
        } else {
            if [".md", ".mdx", ".markdown"]
                .iter()
                .any(|ext| path.to_ascii_lowercase().ends_with(ext))
            {
                for capture in md.captures_iter(&text) {
                    link(&capture[1])
                }
            }
            for capture in plain.captures_iter(&text) {
                let name = capture[1].trim_end_matches('.');
                if tree.gone(name, false) && (!tree.released || extension.is_match(name)) {
                    found.insert(name.to_owned());
                }
            }
        }
        if !found.is_empty() {
            counts.insert(path.as_str(), found.len());
        }
    }
    Ok(counts)
}

fn run() -> Result<ExitCode> {
    let mut pattern_check = false;
    let (mut readiness, mut release, mut first_run) = (false, false, false);
    let mut audit = false;
    let mut reviews = false;
    let mut owner_guards = false;
    let (mut owner_words, mut allow_override) = (false, false);
    let mut args = env::args().skip(1);
    let mut reference = "HEAD".to_string();
    let (mut released, mut hash, mut id, mut links, mut binaries) =
        (false, false, false, false, false);
    let mut target = None;
    while let Some(arg) = args.next() {
        if let Some(value) = arg.strip_prefix("--tree=") {
            if value.is_empty() || value.starts_with('-') {
                return Err(error("argument --tree: expected one argument"));
            }
            reference = value.to_owned();
            continue;
        }
        if let Some(value) = arg.strip_prefix("--write-release-tree=") {
            if value.is_empty() {
                return Err(error(
                    "argument --write-release-tree: expected one argument",
                ));
            }
            target = Some(value.to_owned());
            continue;
        }

        match arg.as_str() {
            "--tree" => {
                reference = args
                    .next()
                    .filter(|s| !s.starts_with('-') && !s.is_empty())
                    .ok_or_else(|| error("argument --tree: expected one argument"))?
            }
            "--released" => released = true,
            "--readiness" => readiness = true,
            "--release" => release = true,
            "--first-run" => first_run = true,
            "--help" | "-h" => {
                println!("Usage: scripts/public-readiness.sh [--release] [--released] [--first-run] [--allow-home-override] [--tree <git-ref>] [--tree-hash | --release-tree-id | --write-release-tree <dir> | --list-dangling | --list-binaries]");
                return Ok(ExitCode::SUCCESS);
            }
            "--pattern-check" => pattern_check = true,
            "--audit" => audit = true,
            "--review-status" => reviews = true,
            "--tree-hash" => hash = true,
            "--release-tree-id" => id = true,
            "--list-dangling" => links = true,
            "--list-binaries" => binaries = true,
            "--owner-guards" => owner_guards = true,
            "--owner-words" => owner_words = true,
            "--allow-home-override" => allow_override = true,
            "--write-release-tree" => {
                target = Some(
                    args.next()
                        .filter(|s| !s.starts_with('-') && !s.is_empty())
                        .ok_or_else(|| {
                            error("argument --write-release-tree: expected one argument")
                        })?,
                )
            }
            _ => return Err(error("unknown option")),
        }
    }
    let other = hash || id || links || binaries || target.is_some();
    if readiness && (pattern_check || audit || reviews || owner_guards || owner_words)
        || !readiness && (release || first_run)
    {
        return Err(error("incompatible release tree actions"));
    }
    if pattern_check {
        if audit || reviews || owner_guards || owner_words || other {
            return Err(error(
                "use --pattern-check on its own with --tree or --released",
            ));
        }
        let tree = Tree::select(&reference, released)?;
        tree.require_valid()?;
        return pattern::run(&tree);
    }
    if allow_override && !owner_words && !readiness {
        return Err(error("use --allow-home-override with --owner-words"));
    }
    if owner_words && (audit || reviews || owner_guards || other) {
        return Err(error(
            "use --owner-words on its own with --tree or --released",
        ));
    }
    if owner_guards && (audit || reviews || other) {
        return Err(error(
            "use --owner-guards on its own with --tree or --released",
        ));
    }
    if reviews && (audit || other) {
        return Err(error(
            "use --review-status on its own with --tree or --released",
        ));
    }
    if audit && other {
        return Err(error("use --audit on its own with --tree or --released"));
    }
    if !audit && !owner_guards && !owner_words && !reviews && !other && !readiness {
        return Err(error("select a release tree action"));
    }
    let mut tree = Tree::select(&reference, released)?;
    if readiness && !other {
        return readiness::run(tree, release, first_run, allow_override);
    }
    tree.require_valid()?;
    if audit || owner_guards || owner_words || reviews || links || binaries || target.is_some() {
        load_blobs(&mut tree.files)?
    }
    if reviews {
        return audit::reviews::run(&tree);
    }
    if owner_words {
        return audit::owner_words(&tree, allow_override);
    }
    if audit || owner_guards {
        return audit::run(&tree, owner_guards);
    }
    if links {
        for (path, count) in dangling(&tree)? {
            println!("{count}\t{path}");
        }
    }
    if binaries {
        for (name, file) in &tree.files {
            if file.mode != "120000" && binary(name, &file.bytes) {
                println!("{name}\t{:x}", Sha256::digest(&file.bytes))
            }
        }
    }
    if hash {
        println!("{}", tree.review_hash())
    }
    if id {
        println!("{}", tree.tree_id()?)
    }
    if let Some(path) = target {
        tree.export(Path::new(&path))?;
        println!(
            "public-readiness: wrote {} file(s), left out {}",
            tree.files.len(),
            tree.omitted.len()
        );
    }
    Ok(ExitCode::SUCCESS)
}
fn main() -> ExitCode {
    // The private pattern comes only on stdin. A value from the caller's shell reaches no child.
    for key in [
        concat!("OSS_READINESS_", "INTERNAL_PATTERN"),
        "PUBLIC_READINESS_PATTERN",
        "PUBLIC_READINESS_PATTERN_FD",
        "PUBLIC_READINESS_PATTERN_FILE",
    ] {
        env::remove_var(key);
    }
    match run() {
        Ok(status) => status,
        Err(e) => {
            eprintln!("public-readiness: {e}");
            ExitCode::from(2)
        }
    }
}
