//! `cargo xtask mutate-exercises [exercise-id ...]`: do the tests of an exercise
//! refuse a nearly right answer? Change each reference solution in one place
//! and run the exercise's tests on the result.
//!
//! Exit 0 when 90% or more of the mutants fail and no exercise has 3 or more
//! survivors, else 1. Mutants that answer like the reference are listed in
//! `scripts/mutate-exercises-equivalent.yaml` and left out of the count.
//!
//! The solutions are Python, so a mutant runs under `python3` (or
//! `CAREERBREW_PYTHON`) with the harness of the practice app. The mutants, their
//! order and the printed lines are those of the retired
//! `scripts/mutate-exercises.py`, which edited the Python syntax tree. Here each
//! changed node replaces its own text, in parentheses, so the tree is the same.

use careerbrew_vault::{
    canon::Canon,
    json_yaml::{json_compact_python, yaml_read},
};
use ruff_python_ast::{
    visitor::source_order::{walk_expr, walk_stmt, SourceOrderVisitor},
    BoolOp, CmpOp, Expr, Number, Parameters, Stmt, UnaryOp,
};
use ruff_python_parser::parse_module;
use ruff_text_size::{Ranged, TextRange};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    io::{Read, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

const PRACTICE: &str = include_str!("../../src/careerbrew/tutor/exercises.py");
const EQUIVALENT: &str = "scripts/mutate-exercises-equivalent.yaml";
const MEMORY_BYTES: u64 = 768 * 1024 * 1024;

/// A mutant that loops for ever counts as caught.
#[derive(Clone, Copy)]
pub struct Limits {
    pub cpu: u64,
    pub wall: u64,
}

pub const COMMAND_LIMITS: Limits = Limits { cpu: 2, wall: 5 };

pub struct Mutant {
    /// The source line of the changed node, without its indent.
    pub line: String,
    /// The change. A change that repeats on the same line gets a number.
    pub change: String,
    pub code: String,
}

pub struct Report {
    pub order: i64,
    pub id: String,
    pub counted: usize,
    pub killed: usize,
    pub survivors: Vec<String>,
    /// Listed equivalents that match no mutant, or whose mutant fails.
    pub stale: Vec<String>,
}

// ---------- mutants ----------

struct Collect<'a> {
    source: &'a str,
    /// In the order Python's `ast.NodeVisitor` meets the nodes.
    found: Vec<(TextRange, String, String)>,
    error: Option<String>,
}

impl Collect<'_> {
    fn text(&self, node: &Expr) -> String {
        format!("({})", &self.source[node.range()])
    }

    fn add(&mut self, node: TextRange, label: impl Into<String>, replacement: String) {
        self.found.push((node, label.into(), replacement));
    }

    fn edits(&mut self, node: &Expr) {
        match node {
            Expr::Compare(compare) => {
                for (i, op) in compare.ops.iter().enumerate() {
                    let Some(new) = flip(*op) else { continue };
                    let mut out = self.text(&compare.operands[0]);
                    for (j, other) in compare.ops.iter().enumerate() {
                        let op = if i == j { new } else { *other };
                        out += &format!(" {} ", symbol(op));
                        out += &self.text(&compare.operands[j + 1]);
                    }
                    let label = format!("{} -> {}", symbol(*op), symbol(new));
                    self.add(node.range(), label, format!("({out})"));
                }
            }
            Expr::BoolOp(bools) => {
                let (label, word) = match bools.op {
                    BoolOp::And => ("and -> or", " or "),
                    BoolOp::Or => ("or -> and", " and "),
                };
                let values: Vec<String> = bools.values.iter().map(|v| self.text(v)).collect();
                self.add(node.range(), label, format!("({})", values.join(word)));
            }
            Expr::UnaryOp(unary) if unary.op == UnaryOp::Not => {
                let operand = self.text(&unary.operand);
                self.add(node.range(), "drop not", operand);
            }
            Expr::NumberLiteral(number) => {
                let Number::Int(value) = &number.value else {
                    return;
                };
                let Some(value) = value.as_i64().filter(|v| *v < i64::MAX) else {
                    self.error = Some("a whole number in a solution is too large".into());
                    return;
                };
                for step in [1, -1] {
                    let new = value + step;
                    self.add(
                        node.range(),
                        format!("{value} -> {new}"),
                        format!("({new})"),
                    );
                }
            }
            Expr::Name(name) if matches!(name.id.as_str(), "min" | "max") => {
                let other = if name.id.as_str() == "min" {
                    "max"
                } else {
                    "min"
                };
                let label = format!("{} -> {other}", name.id.as_str());
                self.add(node.range(), label, other.into());
            }
            _ => {}
        }
    }
}

fn flip(op: CmpOp) -> Option<CmpOp> {
    Some(match op {
        CmpOp::Gt => CmpOp::GtE,
        CmpOp::GtE => CmpOp::Gt,
        CmpOp::Lt => CmpOp::LtE,
        CmpOp::LtE => CmpOp::Lt,
        CmpOp::Eq => CmpOp::NotEq,
        CmpOp::NotEq => CmpOp::Eq,
        _ => return None,
    })
}

fn symbol(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Eq => "==",
        CmpOp::NotEq => "!=",
        CmpOp::Lt => "<",
        CmpOp::LtE => "<=",
        CmpOp::Gt => ">",
        CmpOp::GtE => ">=",
        CmpOp::Is => "is",
        CmpOp::IsNot => "is not",
        CmpOp::In => "in",
        CmpOp::NotIn => "not in",
    }
}

/// Ruff walks in source order. Python walks the fields of each node, which
/// differs for a conditional expression, a dict, parameter defaults and
/// decorators.
impl<'ast> SourceOrderVisitor<'ast> for Collect<'_> {
    fn visit_expr(&mut self, expr: &'ast Expr) {
        self.edits(expr);
        match expr {
            Expr::If(node) => {
                self.visit_expr(&node.test);
                self.visit_expr(&node.body);
                self.visit_expr(&node.orelse);
            }
            Expr::Dict(node) => {
                for key in node.items.iter().filter_map(|item| item.key.as_ref()) {
                    self.visit_expr(key);
                }
                for item in &node.items {
                    self.visit_expr(&item.value);
                }
            }
            _ => walk_expr(self, expr),
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        match stmt {
            Stmt::FunctionDef(node) => {
                self.visit_parameters(&node.parameters);
                for stmt in &node.body {
                    self.visit_stmt(stmt);
                }
                for decorator in &node.decorator_list {
                    self.visit_expr(&decorator.expression);
                }
                if let Some(returns) = &node.returns {
                    self.visit_expr(returns);
                }
            }
            Stmt::ClassDef(node) => {
                if let Some(arguments) = &node.arguments {
                    for base in &arguments.args {
                        self.visit_expr(base);
                    }
                    for keyword in &arguments.keywords {
                        self.visit_expr(&keyword.value);
                    }
                }
                for stmt in &node.body {
                    self.visit_stmt(stmt);
                }
                for decorator in &node.decorator_list {
                    self.visit_expr(&decorator.expression);
                }
            }
            _ => walk_stmt(self, stmt),
        }
    }

    fn visit_parameters(&mut self, parameters: &'ast Parameters) {
        let positional = || parameters.posonlyargs.iter().chain(&parameters.args);
        let annotations = positional()
            .map(|p| &p.parameter)
            .chain(parameters.vararg.as_deref())
            .chain(parameters.kwonlyargs.iter().map(|p| &p.parameter));
        for annotation in annotations.filter_map(|p| p.annotation.as_deref()) {
            self.visit_expr(annotation);
        }
        for default in parameters.kwonlyargs.iter().filter_map(|p| p.default()) {
            self.visit_expr(default);
        }
        if let Some(annotation) = parameters
            .kwarg
            .as_deref()
            .and_then(|p| p.annotation.as_deref())
        {
            self.visit_expr(annotation);
        }
        for default in positional().filter_map(|p| p.default()) {
            self.visit_expr(default);
        }
    }
}

pub fn mutants(source: &str) -> Result<Vec<Mutant>, String> {
    let parsed = parse_module(source).map_err(|e| format!("cannot parse a solution: {e}"))?;
    let mut collect = Collect {
        source,
        found: Vec::new(),
        error: None,
    };
    for stmt in &parsed.syntax().body {
        collect.visit_stmt(stmt);
    }
    if let Some(error) = collect.error {
        return Err(error);
    }
    let lines: Vec<&str> = source.split('\n').collect();
    let mut seen = HashMap::new();
    Ok(collect
        .found
        .into_iter()
        .map(|(range, label, replacement)| {
            let (start, end) = (usize::from(range.start()), usize::from(range.end()));
            let line = lines[source[..start].matches('\n').count()]
                .trim()
                .to_owned();
            let count: &mut usize = seen.entry((line.clone(), label.clone())).or_default();
            *count += 1;
            let change = if *count == 1 {
                label
            } else {
                format!("{label} (#{count})")
            };
            let code = format!("{}{replacement}{}", &source[..start], &source[end..]);
            Mutant { line, change, code }
        })
        .collect())
}

// ---------- running a mutant ----------

fn harness() -> Result<&'static str, String> {
    PRACTICE
        .split_once("HARNESS = r\"\"\"")
        .and_then(|(_, rest)| rest.split_once("\"\"\""))
        .map(|(body, _)| body)
        .ok_or_else(|| "missing practice harness".into())
}

fn set_limits(cpu: u64) -> std::io::Result<()> {
    let limit = |value: u64| libc::rlimit {
        rlim_cur: value as libc::rlim_t,
        rlim_max: value as libc::rlim_t,
    };
    // SAFETY: setrlimit is async-signal-safe and only reads the struct.
    if unsafe { libc::setrlimit(libc::RLIMIT_CPU, &limit(cpu)) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: as above; macOS refuses this limit and the wall clock still holds.
    unsafe {
        libc::setrlimit(libc::RLIMIT_AS, &limit(MEMORY_BYTES));
    }
    Ok(())
}

fn get<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    match value {
        Canon::Map(pairs) => pairs
            .iter()
            .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
            .map(|(_, v)| v),
        _ => None,
    }
}

fn need_str<'a>(value: &'a Canon, key: &str) -> Result<&'a str, String> {
    match get(value, key) {
        Some(Canon::Str(s)) => Ok(s),
        _ => Err(format!("an exercise or list entry has no text `{key}`")),
    }
}

/// JSON with the keys of every mapping in the order of the file, as the script's
/// `json.dumps` wrote it. A solution may depend on that order.
fn json(value: &Canon) -> Result<String, String> {
    let joined = |items: Vec<String>| items.join(", ");
    Ok(match value {
        Canon::List(items) => format!(
            "[{}]",
            joined(items.iter().map(json).collect::<Result<_, _>>()?)
        ),
        Canon::Map(pairs) => {
            let mut rows = Vec::new();
            for (key, value) in pairs {
                let key = match key {
                    Canon::Str(_) => json(key)?,
                    other => format!("\"{}\"", json(other)?),
                };
                rows.push(format!("{key}: {}", json(value)?));
            }
            format!("{{{}}}", joined(rows))
        }
        scalar => json_compact_python(scalar)?,
    })
}

struct Runner {
    python: PathBuf,
    harness: &'static str,
    limits: Limits,
}

impl Runner {
    /// The practice app's own run, without the timing check.
    fn passes(&self, exercise: &Canon, code: &str) -> Result<bool, String> {
        let need = |key: &str| {
            get(exercise, key)
                .cloned()
                .ok_or_else(|| format!("an exercise has no `{key}`"))
        };
        let text = |s: &str| Canon::Str(s.to_owned());
        let compare = get(exercise, "compare")
            .cloned()
            .unwrap_or_else(|| text("exact"));
        let payload = json(&Canon::Map(vec![
            (text("code"), text(code)),
            (text("function"), need("function")?),
            (text("tests"), need("tests")?),
            (text("compare"), compare),
            (text("scale"), Canon::Null),
        ]))?;
        let folder = tempfile::Builder::new()
            .prefix("cb-run-")
            .tempdir()
            .map_err(|e| format!("cannot create the run folder: {e}"))?;
        let mut command = Command::new(&self.python);
        command
            .args(["-I", "-c", self.harness])
            .current_dir(folder.path())
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("PYTHONHASHSEED", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let cpu = self.limits.cpu;
        // SAFETY: the closure only calls setrlimit between fork and exec.
        unsafe {
            command.pre_exec(move || set_limits(cpu));
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", self.python.display()))?;
        let mut stdin = child.stdin.take().ok_or("the run has no stdin")?;
        let mut stdout = child.stdout.take().ok_or("the run has no stdout")?;
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(payload.as_bytes());
        });
        let reader = std::thread::spawn(move || {
            let mut buffer = Vec::new();
            let _ = stdout.read_to_end(&mut buffer);
            buffer
        });
        let status = child
            .wait_timeout(Duration::from_secs(self.limits.wall))
            .map_err(|e| format!("cannot wait for the run: {e}"))?;
        if status.is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = writer.join();
        let output = reader.join().unwrap_or_default();
        Ok(status.is_some() && all_pass(&String::from_utf8_lossy(&output)))
    }

    fn measure(
        &self,
        exercise: &Canon,
        listed: &BTreeSet<(String, String)>,
    ) -> Result<Report, String> {
        let id = need_str(exercise, "id")?.to_owned();
        let solution = need_str(exercise, "solution")?;
        if !self.passes(exercise, solution)? {
            return Err(format!("{id}: the reference solution fails its own tests"));
        }
        let mut report = Report {
            order: order(exercise)?,
            id,
            counted: 0,
            killed: 0,
            survivors: Vec::new(),
            stale: Vec::new(),
        };
        let mut used = BTreeSet::new();
        for mutant in mutants(solution)? {
            let survived = self.passes(exercise, &mutant.code)?;
            let key = (mutant.line, mutant.change);
            if survived && listed.contains(&key) {
                used.insert(key);
                continue;
            }
            report.counted += 1;
            if survived {
                report.survivors.push(format!("{} in `{}`", key.1, key.0));
            } else {
                report.killed += 1;
            }
        }
        report.stale = listed
            .difference(&used)
            .map(|(line, change)| format!("{change} in `{line}`"))
            .collect();
        Ok(report)
    }
}

/// The last printed line is the result of the harness.
fn all_pass(stdout: &str) -> bool {
    let Some(result) = stdout
        .trim()
        .lines()
        .last()
        .and_then(|line| serde_json::from_str::<serde_json::Value>(line).ok())
    else {
        return false;
    };
    let error = &result["error"];
    let failed = !(error.is_null() || error == "" || error == false);
    // A run that ends before its first test reports no result.
    !failed
        && result["results"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty() && rows.iter().all(|row| row["ok"] == true))
}

// ---------- files and report ----------

fn load(path: &Path) -> Result<Canon, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    yaml_read(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn order(exercise: &Canon) -> Result<i64, String> {
    match get(exercise, "order") {
        Some(Canon::Int(n)) => n.to_string().parse().map_err(|_| "bad order".into()),
        _ => Err("an exercise has no whole number `order`".into()),
    }
}

/// The exercises in their order: `CAREERBREW_EXERCISES` or the course's own.
pub fn exercises(root: &Path) -> Result<Vec<(i64, Canon)>, String> {
    let dir = std::env::var_os("CAREERBREW_EXERCISES")
        .filter(|v| !v.is_empty())
        .map_or_else(|| root.join("knowledge/exercises"), PathBuf::from);
    let mut paths = Vec::new();
    if dir.is_dir() {
        for entry in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().is_some_and(|e| e == "yaml") {
                paths.push(path);
            }
        }
    }
    paths.sort();
    let mut rows = Vec::new();
    for path in paths {
        let exercise = load(&path)?;
        rows.push((order(&exercise)?, exercise));
    }
    rows.sort_by_key(|(order, _)| *order);
    Ok(rows)
}

fn listed(table: &Canon, id: &str) -> Result<BTreeSet<(String, String)>, String> {
    let Some(Canon::List(rows)) = get(table, id) else {
        return Ok(BTreeSet::new());
    };
    rows.iter()
        .map(|row| {
            Ok((
                need_str(row, "line")?.to_owned(),
                need_str(row, "change")?.to_owned(),
            ))
        })
        .collect()
}

/// The solutions of the chosen exercises; without ids, the AI engineering ones.
pub fn chosen(root: &Path, ids: &[String]) -> Result<Vec<(i64, Canon)>, String> {
    let mut rows = exercises(root)?;
    rows.retain(|(order, exercise)| {
        if ids.is_empty() {
            (201..=251).contains(order)
        } else {
            need_str(exercise, "id").is_ok_and(|id| ids.iter().any(|want| want == id))
        }
    });
    Ok(rows)
}

/// Measure the rows, one report at a time.
pub fn measure(
    root: &Path,
    rows: &[(i64, Canon)],
    limits: Limits,
    mut each: impl FnMut(&Report),
) -> Result<(), String> {
    let table = load(&root.join(EQUIVALENT))?;
    let runner = Runner {
        python: std::env::var_os("CAREERBREW_PYTHON")
            .filter(|v| !v.is_empty())
            .map_or_else(|| PathBuf::from("python3"), PathBuf::from),
        harness: harness()?,
        limits,
    };
    for (_, exercise) in rows {
        let listed = listed(&table, need_str(exercise, "id")?)?;
        each(&runner.measure(exercise, &listed)?);
    }
    Ok(())
}

fn run(root: &Path, ids: &[String]) -> Result<bool, String> {
    let (mut total, mut caught, mut bad) = (0, 0, 0);
    let rows = chosen(root, ids)?;
    measure(root, &rows, COMMAND_LIMITS, |report| {
        total += report.counted;
        caught += report.killed;
        bad += usize::from(report.survivors.len() >= 3 || !report.stale.is_empty());
        println!(
            "{}-{}: mutants {}, killed {}, survivors {}",
            report.order,
            report.id,
            report.counted,
            report.killed,
            report.survivors.len()
        );
        for row in &report.survivors {
            println!("  survives: {row}");
        }
        for row in &report.stale {
            println!("  stale equivalent entry: {row}");
        }
    })?;
    let share = if total == 0 {
        0.0
    } else {
        caught as f64 / total as f64
    };
    println!(
        "total: mutants {total}, killed {caught} ({:.1}%), survivors {}, exercises over the limit {bad}",
        share * 100.0,
        total - caught
    );
    Ok(share >= 0.9 && bad == 0)
}

/// `mutate-exercises [--root DIR] [exercise-id ...]`. The root is this checkout
/// by default.
pub fn command(args: &[std::ffi::OsString]) -> ExitCode {
    let mut args = args.iter().map(|a| a.to_string_lossy().into_owned());
    let mut root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut ids = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--root" {
            let Some(dir) = args.next() else {
                eprintln!("usage: cargo xtask mutate-exercises [--root <dir>] [exercise-id ...]");
                return ExitCode::from(2);
            };
            root = PathBuf::from(dir);
        } else {
            ids.push(arg);
        }
    }
    match run(&root, &ids) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
