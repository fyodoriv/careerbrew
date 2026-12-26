//! Direct Python clock reads must have a scope, a count and a reason.
use careerbrew_xtask::python_source;
use ruff_python_ast::{
    visitor::{self, Visitor},
    Expr, Stmt,
};
use ruff_text_size::Ranged;
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    process::Command,
};

const ALLOWED: &[(&str, usize, &str)] = &[
    (
        "calendar.py::now",
        1,
        "The clock owner uses real time without a pin",
    ),
    (
        "events.py::utc_now",
        1,
        "Events record when the command actually ran",
    ),
    (
        "day/watch.py::run_cycle",
        4,
        "Throttling and cycle statistics measure elapsed time",
    ),
    (
        "day/watch.py::loop",
        2,
        "Record watcher process start and reload times",
    ),
    (
        "day/watch.py::pause",
        1,
        "Record when the watcher process paused",
    ),
    (
        "teacher.py::_step",
        1,
        "Start measuring real time for this step",
    ),
    (
        "teacher.py::complete",
        2,
        "Stop measuring real time for this step",
    ),
];

#[derive(Default)]
struct Reads {
    modules: HashSet<String>,
    types: HashSet<String>,
    scopes: Vec<String>,
    // Resolve aliases after traversal, even for imports below a function.
    calls: Vec<(bool, String, String, usize)>,
}

impl<'a> Visitor<'a> for Reads {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::Import(import) => {
                for alias in &import.names {
                    if alias.name.as_str() == "datetime" {
                        self.modules
                            .insert(alias.asname.as_ref().unwrap_or(&alias.name).to_string());
                    }
                }
            }
            Stmt::ImportFrom(import)
                if import
                    .module
                    .as_ref()
                    .is_some_and(|m| m.as_str() == "datetime") =>
            {
                for alias in &import.names {
                    if matches!(alias.name.as_str(), "date" | "datetime") {
                        self.types
                            .insert(alias.asname.as_ref().unwrap_or(&alias.name).to_string());
                    }
                }
            }
            _ => {}
        }
        let name = match stmt {
            Stmt::FunctionDef(f) => Some(&f.name),
            Stmt::ClassDef(c) => Some(&c.name),
            _ => None,
        };
        if let Some(n) = name {
            self.scopes.push(n.to_string());
        }
        visitor::walk_stmt(self, stmt);
        if name.is_some() {
            self.scopes.pop();
        }
    }
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Call(call) = expr {
            if let Expr::Attribute(attr) = call.func.as_ref() {
                if matches!(attr.attr.as_str(), "now" | "today" | "utcnow") {
                    let receiver = match attr.value.as_ref() {
                        Expr::Name(n) => Some((false, n.id.as_str())),
                        Expr::Attribute(a) if matches!(a.attr.as_str(), "date" | "datetime") => {
                            a.value.as_name_expr().map(|n| (true, n.id.as_str()))
                        }
                        _ => None,
                    };
                    if let Some((module, id)) = receiver {
                        let scope = if self.scopes.is_empty() {
                            "<module>".into()
                        } else {
                            self.scopes.join(".")
                        };
                        self.calls
                            .push((module, id.to_string(), scope, expr.start().to_usize()));
                    }
                }
            }
        }
        visitor::walk_expr(self, expr);
    }
}

fn reads(source: &str) -> Vec<(String, usize)> {
    let mut scan = Reads::default();
    python_source::visit(source, &mut scan).unwrap();
    scan.calls
        .into_iter()
        .filter(|(module, id, _, _)| {
            if *module {
                scan.modules.contains(id)
            } else {
                scan.types.contains(id)
            }
        })
        .map(|(_, _, scope, offset)| (scope, 1 + source[..offset].matches('\n').count()))
        .collect()
}

#[test]
fn direct_clock_reads_match_the_reviewed_counts() {
    // Retired with Python (#304): it counts clock reads in Python files.
    if careerbrew_xtask::project::retired_here() {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let files = Command::new("git")
        .current_dir(root)
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            "src/careerbrew/*.py",
        ])
        .output()
        .unwrap();
    assert!(files.status.success());
    let mut found = BTreeMap::new();
    for file in std::str::from_utf8(&files.stdout)
        .unwrap()
        .split_terminator('\0')
    {
        let source = match python_source::read(root, file) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => panic!("{file}: {e}"),
        };
        for (scope, line) in reads(&source) {
            let key = format!("{}::{scope}", file.strip_prefix("src/careerbrew/").unwrap());
            assert!(
                ALLOWED.iter().any(|(allowed, _, _)| *allowed == key),
                "{file}:{line} ({scope}) use calendar.now() or calendar.now_utc()"
            );
            *found.entry(key).or_insert(0) += 1;
        }
    }
    let expected = ALLOWED
        .iter()
        .map(|&(key, n, reason)| {
            assert!(n > 0 && reason.split_whitespace().count() >= 5);
            (key.to_string(), n)
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(found, expected);
}

#[test]
fn aliases_nested_scopes_and_pinned_helpers() {
    let source = r#"import datetime
import datetime as dtm
from datetime import date, datetime as dt
from . import calendar
from .day import results
def a():
    return dt.now(), dt.utcnow(), date.today(), datetime.date.today(), dtm.datetime.now()
class B:
    def c(self):
        return dt.today()
def ok():
    return calendar.now(), calendar.now_utc(), results.today(), dt.fromisoformat("2026-01-05")
"#;
    let mut expected = vec![("a".to_owned(), 7); 5];
    expected.push(("B.c".to_owned(), 10));
    assert_eq!(reads(source), expected);
    assert_eq!(
        reads("async def f(): return d.today()\nfrom datetime import date as d"),
        [("f".into(), 1)]
    );
}
