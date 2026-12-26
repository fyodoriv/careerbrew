//! Fast activation-manifest-v2 checks. Resolve declarations only after reading
//! every table, since calls can refer to nodes in a different file.
use careerbrew_policy::{
    approvals::py_repr,
    text::{is_space, splitlines, strip},
};
use std::{
    collections::HashMap,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
};

const PREFIX: &str = "2026-11-04-rust-activation-";
const VERSION: &str = "activation-manifest-v2";

struct Node {
    location: String,
    symbol: String,
    path: String,
}

struct Anchor {
    location: String,
    caller: String,
    offset: i64,
    expression: String,
}

#[derive(Default)]
struct Manifest {
    nodes: Vec<Node>,
    index: HashMap<String, usize>,
    anchors: Vec<Anchor>,
    findings: Vec<String>,
}

impl Manifest {
    fn row(&mut self, location: &str, line: &str) -> Result<(), String> {
        let fields = line.split('\t').collect::<Vec<_>>();
        let kind = fields[0];
        let (caller, raw, expression) = match fields.as_slice() {
            ["node", symbol, owner, path] => {
                if !symbol.contains('.') || owner.is_empty() || path.is_empty() {
                    return Err("invalid node row".into());
                }
                if let Some(&first) = self.index.get(*symbol) {
                    return Err(format!(
                        "duplicate node {symbol} (first in {})",
                        self.nodes[first].location
                    ));
                }
                self.index.insert(symbol.to_string(), self.nodes.len());
                self.nodes.push(Node {
                    location: location.into(),
                    symbol: symbol.to_string(),
                    path: path.to_string(),
                });
                return Ok(());
            }
            ["cross" | "local", caller, _, raw, expression]
            | ["unresolved", caller, raw, expression, _] => (caller, raw, expression),
            ["data", _, access, caller, raw, expression] => {
                if !matches!(*access, "read" | "write") {
                    return Err("invalid data row".into());
                }
                (caller, raw, expression)
            }
            _ => return Err("invalid row".into()),
        };
        let offset = raw
            .parse::<i64>()
            .ok()
            .filter(|v| v.to_string() == *raw && fields.iter().all(|f| !f.is_empty()))
            .ok_or_else(|| format!("invalid {kind} row"))?;
        self.anchors.push(Anchor {
            location: format!("{location}: {kind}"),
            caller: caller.to_string(),
            offset,
            expression: expression.to_string(),
        });
        Ok(())
    }

    fn table(&mut self, root: &Path, relative: &Path) {
        let name = relative.display();
        let file = root.join(relative);
        if file.is_symlink() || (!file.is_file() && !file.is_dir()) {
            self.findings
                .push(format!("{name}: expected a regular table file"));
            return;
        }
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) => {
                let reason = match e.kind() {
                    io::ErrorKind::InvalidData => "UnicodeDecodeError",
                    io::ErrorKind::IsADirectory => "IsADirectoryError",
                    io::ErrorKind::NotFound => "FileNotFoundError",
                    io::ErrorKind::PermissionDenied => "PermissionError",
                    _ => "OSError",
                };
                self.findings
                    .push(format!("{name}: cannot read table ({reason})"));
                return;
            }
        };
        let mut rows = splitlines(&text).into_iter();
        let header = rows
            .next()
            .unwrap_or_default()
            .split('\t')
            .collect::<Vec<_>>();
        if !matches!(header.as_slice(), [VERSION, rev, "partial"] if !strip(rev).is_empty()) {
            self.findings
                .push(format!("{name}:1: invalid {VERSION} header"));
            return;
        }
        for (i, line) in rows.enumerate() {
            if !line.is_empty() {
                let location = format!("{name}:{}", i + 2);
                if let Err(problem) = self.row(&location, line) {
                    self.findings.push(format!("{location}: {problem}"));
                }
            }
        }
    }

    fn verify(&mut self, root: &Path) {
        let mut files = HashMap::new();
        let mut declared = HashMap::new();
        for node in &self.nodes {
            let lines = files
                .entry(&node.path)
                .or_insert_with(|| source(root, &node.path));
            match node.declaration(lines.as_deref()) {
                Ok(index) => {
                    declared.insert(&node.symbol, index);
                }
                Err(reason) => self
                    .findings
                    .push(format!("{}: node {}: {reason}", node.location, node.symbol)),
            }
        }
        for anchor in &self.anchors {
            let location = &anchor.location;
            let caller = &anchor.caller;
            let Some(&index) = self.index.get(caller) else {
                self.findings
                    .push(format!("{location} caller {caller} has no node row"));
                continue;
            };
            let path = &self.nodes[index].path;
            if let (Some(lines), Some(&start)) = (&files[path], declared.get(caller)) {
                if let Some(reason) = anchor.problem(path, lines, start) {
                    self.findings.push(format!("{location} {caller}: {reason}"));
                }
            }
        }
    }
}

fn source(root: &Path, relative: &str) -> Option<Vec<String>> {
    // Never use an untrusted table to follow a source link or leave the tree.
    if !relative.starts_with("src/careerbrew/") || !relative.ends_with(".py") {
        return None;
    }
    let mut path = root.to_path_buf();
    for part in Path::new(relative).components() {
        let std::path::Component::Normal(name) = part else {
            return None;
        };
        path.push(name);
        if path.is_symlink() {
            return None;
        }
    }
    if !path.is_file() {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    Some(splitlines(&text).into_iter().map(str::to_owned).collect())
}

fn indent(line: &str) -> usize {
    line.chars().take_while(|c| is_space(*c)).count()
}

fn ends_block(line: &str, margin: usize) -> bool {
    let code = line.trim_start_matches(is_space);
    !code.is_empty() && !code.starts_with('#') && indent(line) <= margin
}

impl Node {
    fn declaration(&self, lines: Option<&[String]>) -> Result<usize, String> {
        let path = &self.path;
        let lines = lines.ok_or_else(|| format!("source file {path} is missing or not UTF-8"))?;
        let module = path["src/careerbrew/".len()..path.len() - 3].replace('/', ".");
        let invalid = || format!("{path} cannot own this symbol");
        let member = self
            .symbol
            .strip_prefix(&format!("{module}."))
            .ok_or_else(invalid)?;
        let parts = member.split('.').collect::<Vec<_>>();
        let (class, name) = match parts.as_slice() {
            [name] if !name.is_empty() => (None, name),
            [owner, name]
                if owner.starts_with(|c: char| c.is_ascii_uppercase()) && !name.is_empty() =>
            {
                (Some(owner), name)
            }
            _ => return Err(invalid()),
        };
        let def = format!("def {name}(");
        let mut found = vec![];
        let place = if let Some(owner) = class {
            let heads = [format!("class {owner}("), format!("class {owner}:")];
            let mut inside = false;
            for (i, line) in lines.iter().enumerate() {
                if ends_block(line, 0) {
                    inside = heads.iter().any(|head| line.starts_with(head));
                } else if inside && line.trim_start_matches(is_space).starts_with(&def) {
                    found.push(i);
                }
            }
            format!("in class {owner}")
        } else {
            found.extend((0..lines.len()).filter(|&i| lines[i].starts_with(&def)));
            "at the left margin".into()
        };
        if let [index] = found.as_slice() {
            return Ok(*index);
        }
        let seen = if found.is_empty() {
            "nowhere".into()
        } else {
            let numbers = found
                .iter()
                .map(|i| (i + 1).to_string())
                .collect::<Vec<_>>()
                .join(", ");
            format!("{} times (lines {numbers})", found.len())
        };
        Err(format!(
            "{path} must declare '{def}' once {place}; found {seen}"
        ))
    }
}

impl Anchor {
    fn hint(&self, lines: &[String], start: usize, expected: i128, path: &str) -> String {
        let margin = indent(&lines[start]);
        let decorator = start > 0
            && lines[start - 1]
                .trim_start_matches(is_space)
                .starts_with('@');
        let first = start - usize::from(decorator);
        let end = (start + 1..lines.len())
            .take_while(|&i| !ends_block(&lines[i], margin))
            .filter(|&i| {
                !lines[i].trim_start_matches(is_space).starts_with('#')
                    && !strip(&lines[i]).is_empty()
            })
            .last()
            .unwrap_or(start);
        (first..=end)
            .filter(|&i| lines[i].contains(&self.expression))
            .min_by_key(|&i| (i as i128).abs_diff(expected))
            .map(|i| {
                format!(
                    " (expression is at {path}:{}: set the offset to {})",
                    i + 1,
                    i as i128 - start as i128
                )
            })
            .unwrap_or_default()
    }

    fn problem(&self, path: &str, lines: &[String], start: usize) -> Option<String> {
        let expected = start as i128 + i128::from(self.offset);
        let line = expected + 1;
        let Some(index) = usize::try_from(expected)
            .ok()
            .filter(|&i| lines.get(i).is_some_and(|s| s.contains(&self.expression)))
        else {
            return Some(format!(
                "{path}:{line} (offset {} from the declaration at line {}) does not contain {}{}",
                self.offset,
                start + 1,
                py_repr(&self.expression),
                self.hint(lines, start, expected, path)
            ));
        };
        if self.offset < 0 {
            return (self.offset != -1 || !self.expression.starts_with('@')).then(|| {
                format!(
                    "{path}:{line} precedes {} without being its decorator",
                    self.caller
                )
            });
        }
        let margin = indent(&lines[start]);
        lines[start + 1..=index]
            .iter()
            .any(|s| ends_block(s, margin))
            .then(|| format!("{path}:{line} is outside its function"))
    }
}

pub fn command(args: &[OsString]) -> ExitCode {
    let root = match args {
        [] => match std::env::current_dir() {
            Ok(dir) => dir,
            Err(e) => {
                eprintln!("check-activation-anchors: {e}");
                return ExitCode::from(2);
            }
        },
        [dir] => PathBuf::from(dir),
        _ => {
            eprintln!("usage: cargo xtask check-activation-anchors [<repo-root>]");
            return ExitCode::from(2);
        }
    };
    // Every anchor points into `src/careerbrew/*.py`: the map of what each port replaced.
    if careerbrew_xtask::project::python_retired(&root) {
        println!("check-activation-anchors: retired: #304 removed the Python files it anchors");
        return ExitCode::SUCCESS;
    }
    let plans = Path::new("docs/plans");
    if root.join("docs").is_symlink() || root.join(plans).is_symlink() {
        eprintln!("check-activation-anchors: expected a local plans directory");
        return ExitCode::from(2);
    }
    let mut tables = vec![];
    match fs::read_dir(root.join(plans)) {
        Ok(entries) => {
            for entry in entries {
                let Ok(entry) = entry else {
                    eprintln!("check-activation-anchors: cannot list tables");
                    return ExitCode::from(2);
                };
                let name = entry.file_name();
                let text = name.to_string_lossy();
                if text.starts_with(PREFIX) && text.ends_with(".tsv") {
                    tables.push(plans.join(name));
                }
            }
        }
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) => {}
        Err(e) => {
            eprintln!("check-activation-anchors: {e}");
            return ExitCode::from(2);
        }
    }
    if tables.is_empty() {
        eprintln!(
            "check-activation-anchors: no {PREFIX}*.tsv tables under {}",
            root.join(plans).display()
        );
        return ExitCode::from(2);
    }
    tables.sort();
    let mut manifest = Manifest::default();
    for table in &tables {
        manifest.table(&root, table);
    }
    manifest.verify(&root);
    if !manifest.findings.is_empty() {
        for finding in &manifest.findings {
            eprintln!("{finding}");
        }
        eprintln!("check-activation-anchors: {} finding(s); refresh the offsets in docs/plans/{PREFIX}*.tsv (docs/rust-migration.md#source-map-refresh-rule)", manifest.findings.len());
        return ExitCode::FAILURE;
    }
    println!(
        "check-activation-anchors: {} anchors verified across {} tables",
        manifest.nodes.len() + manifest.anchors.len(),
        tables.len()
    );
    ExitCode::SUCCESS
}
