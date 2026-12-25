//! Finds an argument the user typed that a native handler never read (#1846,
//! after `indie measure --remove-last` in #1844). `steps::run` asks after
//! each handler in debug builds, so every hosted CLI test runs the check.
//! The rules are in `docs/rust-migration.md`, "Unread arguments".
use super::Parsed;
use crate::UNSUPPORTED;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

/// One typed argument.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Supplied {
    shown: String,
    switch: bool,
}

impl Supplied {
    pub(super) fn option(flag: &str, switch: bool) -> Self {
        Self {
            shown: flag.to_owned(),
            switch,
        }
    }

    pub(super) fn word(name: &str) -> Self {
        Self {
            shown: name.to_owned(),
            switch: false,
        }
    }
}

/// The names read so far. A clone shares them, so a shared reader that keeps
/// a copy still counts. They never make two argument sets differ.
#[derive(Debug, Clone, Default)]
pub(super) struct Reads(Arc<Mutex<BTreeSet<String>>>);

impl Reads {
    pub(super) fn mark(&self, name: &str) {
        let mut names = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !names.contains(name) {
            names.insert(name.to_owned());
        }
    }

    fn has(&self, name: &str) -> bool {
        let names = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        names.contains(name)
    }
}

impl PartialEq for Reads {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The typed arguments that a handler with exit `code` should have read and
/// did not. `code` is None when the handler refused, so Python runs it all.
///
/// A success must read every one. An error may stop before it reads a value,
/// but not before it reads a switch: a switch picks what the command does.
/// `--json` and `--yes` pick the format and the consent, not the action.
pub(crate) fn unread(args: &Parsed, code: Option<i32>) -> Vec<&str> {
    let Some(code) = code.filter(|code| *code != UNSUPPORTED) else {
        return Vec::new();
    };
    args.supplied
        .iter()
        .filter(|(name, _)| !args.read.has(name))
        .filter(|(_, arg)| {
            code == 0 || (arg.switch && !matches!(arg.shown.as_str(), "--json" | "--yes"))
        })
        .map(|(_, arg)| arg.shown.as_str())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Registry;

    const UNDO: &str = "demo --remove-last --yes";

    /// Runs a planted handler on real `indie measure` words.
    fn check(line: &str, handler: impl FnOnce(&Parsed) -> Option<i32>) -> Vec<String> {
        let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        let args = super::super::parse(&Registry::load().unwrap(), "indie.measure", &words)
            .expect("the registry takes these words");
        let code = handler(&args);
        unread(&args, code).into_iter().map(str::to_owned).collect()
    }

    fn reads_the_rest(args: &Parsed) {
        args.text("id");
        args.flag("yes");
    }

    #[test]
    fn a_planted_ignored_flag_is_found() {
        for code in [0, 2] {
            let found = check(UNDO, |args| {
                reads_the_rest(args);
                Some(code)
            });
            assert_eq!(found, ["--remove-last"], "exit {code}");
        }
    }

    #[test]
    fn a_short_flag_and_an_attached_value_keep_the_full_name() {
        // The registry takes `--value` or `--remove-last`, never both.
        for (typed, full) in [("--remove-l", "--remove-last"), ("--val=1", "--value")] {
            let found = check(&format!("demo {typed} --yes"), |args| {
                reads_the_rest(args);
                Some(0)
            });
            assert_eq!(found, [full]);
        }
    }

    #[test]
    fn arguments_the_whole_reader_took_are_checked_too() {
        let reg = Registry::load().expect("the registry loads");
        // `+3` is a form only the whole reader takes.
        let words = ["demo", "--value", "+3", "--yes"].map(str::to_owned);
        assert!(super::super::parse(&reg, "indie.measure", &words).is_none());
        let Some(super::super::Read::Parsed(args)) =
            super::super::read(&reg, "indie.measure", &words)
        else {
            panic!("the whole reader takes these words");
        };
        assert_eq!(unread(&args, Some(0)), ["id", "--value", "--yes"]);
    }

    #[test]
    fn a_fallback_to_python_is_not_flagged() {
        assert!(check(UNDO, |_| None).is_empty());
        assert!(check(UNDO, |_| Some(UNSUPPORTED)).is_empty());
    }

    #[test]
    fn a_shared_reader_of_a_copy_counts() {
        fn shared(args: Parsed, name: &str) {
            args.flag(name);
        }
        let found = check(UNDO, |args| {
            reads_the_rest(args);
            shared(args.clone(), &"remove-last".replace('-', "_"));
            Some(0)
        });
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn an_early_error_may_skip_values_but_a_success_may_not() {
        let line = "demo --value 1 --yes";
        assert!(check(line, |_| Some(2)).is_empty());
        assert_eq!(check(line, |_| Some(0)), ["id", "--value", "--yes"]);
    }
}
