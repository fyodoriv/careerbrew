//! What the gate stories really start (#316). Each story runs once plain and
//! once under Linux `strace`. Every started file of the checkout must be a row
//! of the code inventory, and every start of Python is listed with its story.
//!
//! The output holds counts, story names, program names and paths below the
//! checkout. It never holds file content or a path outside the checkout.
//!
//! Limits: a script in a copy of the checkout is outside it, and the kernel
//! reads a `#!` line with no system call, so a removed script of that kind
//! shows only by its own name.

use std::collections::{BTreeMap, BTreeSet};
use std::io::BufRead;

/// One program that started: the `execve` path and its arguments.
#[derive(Debug, PartialEq, Eq)]
pub struct Exec {
    pub path: String,
    pub args: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Report {
    /// Inventory rows that started.
    pub assigned: BTreeSet<String>,
    /// Build outputs and dependencies below the checkout.
    pub built: BTreeSet<String>,
    /// Programs outside the checkout.
    pub external: BTreeSet<String>,
    /// Target to the stories that start it.
    pub unassigned: BTreeMap<String, BTreeSet<String>>,
    /// A relative script argument with no row: its folder is not traced.
    pub unresolved: BTreeMap<String, BTreeSet<String>>,
    /// (story, program) to the number of starts.
    pub python: BTreeMap<(String, String), usize>,
}

/// Read the combined output of `strace -f -xx -e trace=execve,execveat`.
/// Only successful starts come back. An unknown record refuses the trace.
pub fn parse(_trace: &mut dyn BufRead) -> Result<Vec<Exec>, String> {
    Err("not built".into())
}

impl Report {
    /// Add one story's starts. `shebang` gives the first line of a script.
    pub fn add(
        &mut self,
        _story: &str,
        _execs: &[Exec],
        _root: &str,
        _inventory: &BTreeSet<String>,
        _shebang: &dyn Fn(&str) -> Option<String>,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> String {
        let bytes: String = text.bytes().map(|b| format!("\\x{b:02x}")).collect();
        format!("\"{bytes}\"")
    }

    fn call(path: &str, args: &[&str]) -> String {
        let args: Vec<String> = args.iter().map(|arg| hex(arg)).collect();
        format!(
            "execve({}, [{}], 0x7ffd /* 9 vars */",
            hex(path),
            args.join(", ")
        )
    }

    fn line(pid: u32, path: &str, args: &[&str]) -> String {
        format!("{pid}  {}) = 0\n", call(path, args))
    }

    fn read(trace: &str) -> Result<Vec<Exec>, String> {
        parse(&mut trace.as_bytes())
    }

    fn exec(path: &str, args: &[&str]) -> Exec {
        Exec {
            path: path.into(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        }
    }

    fn report(execs: &[Exec]) -> Report {
        let inventory = ["scripts/check.sh", "tests/e2e/us-01-setup.sh"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let mut report = Report::default();
        report.add("us-01-setup", execs, "/work", &inventory, &|path| {
            (path == "/usr/bin/tool").then(|| "#!/usr/bin/python3".into())
        });
        report
    }

    fn keys(map: &BTreeMap<String, BTreeSet<String>>) -> Vec<&str> {
        map.keys().map(String::as_str).collect()
    }

    #[test]
    fn successful_starts_are_read_with_their_arguments() {
        let trace = [
            line(10, "/usr/bin/bash", &["bash", "a.sh"]),
            format!("11  {}) = -1 ENOENT (No such file)\n", call("/bin/x", &[])),
            format!("11  {} <unfinished ...>\n", call("/bin/true", &["true"])),
            "12  +++ exited with 0 +++\n".into(),
            "11  <... execve resumed>) = 0\n".into(),
            "11  +++ exited with 0 +++\n".into(),
        ]
        .concat();
        assert_eq!(
            read(&trace).unwrap(),
            [
                exec("/usr/bin/bash", &["bash", "a.sh"]),
                exec("/bin/true", &["true"])
            ]
        );
    }

    #[test]
    fn a_thread_that_execs_takes_the_leader_pid() {
        let trace = [
            format!("11  {} <unfinished ...>\n", call("/bin/true", &[])),
            "10  +++ superseded by execve in pid 11 +++\n".into(),
            "10  <... execve resumed>) = 0\n".into(),
        ]
        .concat();
        assert_eq!(read(&trace).unwrap(), [exec("/bin/true", &[])]);
    }

    #[test]
    fn unknown_records_and_empty_traces_are_refused() {
        for bad in ["", "10  openat(1) = 0\n", "nonsense\n"] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_planted_unlisted_script_is_reported_once() {
        let report = report(&[
            exec("/work/scripts/check.sh", &[]),
            exec("/work/planted.sh", &[]),
            exec("/usr/bin/bash", &["bash", "-eu", "/work/planted.sh"]),
            exec("/usr/bin/bash", &["bash", "-o", "pipefail", "/tmp/x.sh"]),
            exec("/usr/bin/bash", &["bash", "-ec", "/work/not-a-script"]),
            exec("/work/target/debug/careerbrew", &[]),
        ]);
        assert_eq!(keys(&report.unassigned), ["planted.sh"]);
        assert_eq!(report.assigned.len(), 1);
        assert_eq!(report.built.len(), 1);
        assert_eq!(report.external.len(), 2);
        assert!(report.unresolved.is_empty());
    }

    #[test]
    fn relative_script_arguments_resolve_by_name_or_stay_open() {
        let report = report(&[
            exec("/usr/bin/bash", &["bash", "scripts/check.sh"]),
            exec("/usr/bin/bash", &["bash", "e2e/us-01-setup.sh"]),
            exec("/usr/bin/bash", &["bash", "made-up.sh"]),
        ]);
        assert!(report.unassigned.is_empty());
        assert_eq!(keys(&report.unresolved), ["made-up.sh"]);
        assert_eq!(report.assigned.len(), 2);
    }

    #[test]
    fn every_python_start_is_counted_for_its_story() {
        let report = report(&[
            exec("/usr/bin/python3", &["python3", "-c", "1"]),
            exec("/usr/bin/python3", &["python3", "-m", "x"]),
            exec("/work/.venv/bin/careerbrew", &[]),
            exec("/usr/bin/tool", &[]),
            exec("/usr/bin/pythonic-not", &[]),
        ]);
        let starts: Vec<(&str, usize)> = report
            .python
            .iter()
            .map(|((story, program), count)| {
                assert_eq!(story, "us-01-setup");
                (program.as_str(), *count)
            })
            .collect();
        assert_eq!(
            starts,
            [(".venv/bin/careerbrew", 1), ("python3", 2), ("tool", 1)]
        );
    }
}
