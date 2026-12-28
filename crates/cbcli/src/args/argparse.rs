//! Every argument form the conservative reader in `args` leaves open, read as
//! CPython 3.12's `argparse._parse_known_args` reads it: flag prefixes,
//! `--flag=value`, `--`, values in Python's number syntax, any order of
//! positionals and flags, and its error texts.
//!
//! It differs on purpose in one place. A number that no command means (below
//! zero, not finite, or too large) stops with a usage error before any write.
//! argparse's own errors and the help page still come first.

use super::measurement::{ascii_digits, option_like, FLOAT, INT};
use super::unread::Supplied;
use super::{default_of, is_number, specs, Parsed, Registry, Spec, Value, UNRECOGNIZED};
use crate::registry::Json;
use careerbrew_career::py::repr;
use careerbrew_policy::text::{is_decimal, strip};
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};

/// What argparse does with the words after a command.
#[derive(Debug, PartialEq)]
pub enum Read {
    Parsed(Parsed),
    /// The text after `error: `. The top parser words the ones that start
    /// with `UNRECOGNIZED` and `DATA_SET`.
    Error(String),
    /// The command's help page was asked for.
    Help,
}

/// `cli.main` words unknown words after `data set` without showing them.
pub(crate) const DATA_SET: &str = "invalid data set arguments";

/// `args.parse_command` for the forms it reads, and all of argparse for the
/// rest, its errors included. None only for a command the registry cannot
/// describe.
pub fn read(reg: &Registry, name: &str, rest: &[String]) -> Option<Read> {
    // Two commands check `--days` while parsing, and a script's `--` can go
    // with the script name.
    let whole = matches!(name, "telemetry.users" | "day.history")
        || (name == "ops.run" && rest.iter().any(|word| word == "--"));
    match super::parse_command(reg, name, rest) {
        Some(Ok(parsed)) if !whole => Some(Read::Parsed(parsed)),
        _ => read_with_extras(reg, name, rest, Vec::new()),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Nargs {
    One,
    Optional,
    Star,
    Plus,
    Remainder,
}

enum Stop {
    Error(String),
    Help,
    /// The native-only refusal. It waits for the checks argparse makes.
    Own(String),
}

/// One option an argument word may name: the action (None: unknown), the
/// option string, and the value attached to it with its `=`.
struct Match<'a> {
    action: Option<usize>,
    flag: &'a str,
    value: Option<(bool, &'a str)>,
}

struct Parser<'a> {
    reg: &'a Registry,
    name: &'a str,
    specs: Vec<Spec<'a>>,
    /// `-h`, `--help`, then each flag, with its action (the spec's index, or
    /// `specs.len()` for help), in the order argparse registers them.
    options: Vec<(&'a str, usize)>,
    values: BTreeMap<String, Value>,
    seen: BTreeSet<usize>,
    given: BTreeSet<usize>,
    supplied: BTreeMap<String, Supplied>,
    positionals: Vec<usize>,
    extras: Vec<String>,
    refused: Option<String>,
}

/// Options collected by parent parsers stay unknown even if the leaf
/// accepts that flag. Apply the leaf's error policy to all extras together.
pub(crate) fn read_with_extras(
    reg: &Registry,
    name: &str,
    rest: &[String],
    extras: Vec<String>,
) -> Option<Read> {
    let row = reg
        .rows
        .iter()
        .find(|row| row.get("name").and_then(Json::as_str) == Some(name))?;
    let specs = specs(row)?;
    let help = specs.len();
    let mut options = vec![("-h", help), ("--help", help)];
    let mut values = BTreeMap::new();
    let mut positionals = Vec::new();
    for (at, spec) in specs.iter().enumerate() {
        values.insert(spec.name.to_owned(), default_of(spec)?);
        match spec.flag {
            Some(flag) => options.push((flag, at)),
            None => positionals.push(at),
        }
    }
    let mut parser = Parser {
        reg,
        name,
        specs,
        options,
        values,
        seen: BTreeSet::new(),
        given: BTreeSet::new(),
        supplied: BTreeMap::new(),
        positionals,
        extras,
        refused: None,
    };
    Some(match parser.run(rest) {
        Ok(()) => Read::Parsed(Parsed {
            values: parser.values,
            supplied: parser.supplied,
            read: Default::default(),
        }),
        Err(Stop::Error(message) | Stop::Own(message)) => Read::Error(message),
        Err(Stop::Help) => Read::Help,
    })
}

impl<'a> Parser<'a> {
    fn nargs(&self, at: usize) -> Nargs {
        let spec = &self.specs[at];
        match (spec.flag, spec.required, spec.many) {
            // An `extend` flag takes `+`; an `append` flag takes one word.
            (Some(_), _, true) if self.reg.list_mode(self.name, spec.name) == Some("extend") => {
                Nargs::Plus
            }
            (Some(_), _, _) => Nargs::One,
            (None, true, false) => Nargs::One,
            (None, false, false) => Nargs::Optional,
            (None, true, true) => Nargs::Plus,
            (None, false, true) if self.name == "ops.run" => Nargs::Remainder,
            (None, false, true) => Nargs::Star,
        }
    }

    /// `_get_action_name`. No positional here has a metavar.
    fn title(&self, at: usize) -> &str {
        match self.specs.get(at) {
            Some(spec) => spec.flag.unwrap_or(spec.name),
            None => "-h/--help",
        }
    }

    fn fail(&self, at: usize, message: &str) -> Stop {
        Stop::Error(format!("argument {}: {message}", self.title(at)))
    }

    /// `_parse_optional`: None for a word that is a positional.
    fn classify<'w>(&self, word: &'w str) -> Option<Vec<Match<'w>>>
    where
        'a: 'w,
    {
        let exact = |text: &str| self.options.iter().find(|(flag, _)| *flag == text);
        fn found<'w>(&(flag, at): &(&'w str, usize), value: Option<(bool, &'w str)>) -> Match<'w> {
            Match {
                action: Some(at),
                flag,
                value,
            }
        }
        if !word.starts_with('-') {
            return None;
        }
        if let Some(option) = exact(word) {
            return Some(vec![found(option, None)]);
        }
        if word.len() == 1 {
            return None;
        }
        let (head, value) = match word.split_once('=') {
            Some((head, value)) => (head, Some((true, value))),
            None => (word, None),
        };
        if let (Some(option), true) = (exact(head), value.is_some()) {
            return Some(vec![found(option, value)]);
        }
        let long = word.starts_with("--");
        let short: String = word.chars().take(2).collect();
        let matches: Vec<_> = self
            .options
            .iter()
            .filter_map(|option| {
                if !long && option.0 == short {
                    Some(found(option, Some((false, &word[short.len()..]))))
                } else {
                    super::matches_prefix(self.name, option.0, head).then(|| found(option, value))
                }
            })
            .collect();
        if !matches.is_empty() {
            return Some(matches);
        }
        if !option_like(word) {
            return None;
        }
        Some(vec![Match {
            action: None,
            flag: word,
            value: None,
        }])
    }

    fn run(&mut self, words: &[String]) -> Result<(), Stop> {
        let mut found: BTreeMap<usize, Vec<Match<'_>>> = BTreeMap::new();
        let mut kinds = String::new();
        let mut separated = false;
        for (at, word) in words.iter().enumerate() {
            if separated {
                kinds.push('A');
            } else if word == "--" {
                separated = true;
                kinds.push('-');
            } else if let Some(matches) = self.classify(word) {
                found.insert(at, matches);
                kinds.push('O');
            } else {
                kinds.push('A');
            }
        }
        let last = found.keys().next_back().copied();
        let mut start = 0;
        while last.is_some_and(|last| start <= last) {
            let Some(next) = found.range(start..).next().map(|(at, _)| *at) else {
                break;
            };
            if start != next {
                let end = self.consume_positionals(start, &kinds, words)?;
                if end > start {
                    start = end;
                    continue;
                }
            }
            if !found.contains_key(&start) {
                self.extras.extend_from_slice(&words[start..next]);
                start = next;
            }
            start = self.consume_option(start, &found[&start], &kinds, words)?;
        }
        let stop = self.consume_positionals(start, &kinds, words)?;
        self.extras
            .extend_from_slice(&words[stop.min(words.len())..]);
        self.finish()
    }

    fn consume_option(
        &mut self,
        start: usize,
        matches: &[Match<'_>],
        kinds: &str,
        words: &[String],
    ) -> Result<usize, Stop> {
        let [option] = matches else {
            let listed: Vec<_> = matches.iter().map(|m| m.flag).collect();
            return Err(Stop::Error(format!(
                "ambiguous option: {} could match {}",
                words[start],
                listed.join(", ")
            )));
        };
        let Some(at) = option.action else {
            self.extras.push(words[start].clone());
            return Ok(start + 1);
        };
        let takes = match self.specs.get(at) {
            Some(spec) if spec.kind != "flag" => Some(self.nargs(at)),
            _ => None,
        };
        let (args, stop) = match option.value {
            Some((equals, value)) => match takes {
                Some(_) => (vec![value.to_owned()], start + 1),
                // `-hXY` shows the help; `-h=x` and `--help=x` do not.
                None if !option.flag.starts_with("--") && !equals && !value.starts_with('-') => {
                    (Vec::new(), start + 1)
                }
                None => {
                    let message = format!("ignored explicit argument {}", repr(value));
                    return Err(self.fail(at, &message));
                }
            },
            None => {
                let after = start + 1;
                let ahead = kinds[after..].bytes().take_while(|&k| k == b'A').count();
                let count = match takes {
                    None => 0,
                    Some(Nargs::Plus) if ahead == 0 => {
                        return Err(self.fail(at, "expected at least one argument"))
                    }
                    Some(Nargs::Plus) => ahead,
                    Some(_) if ahead == 0 => return Err(self.fail(at, "expected one argument")),
                    Some(_) => 1,
                };
                (words[after..after + count].to_vec(), after + count)
            }
        };
        self.take(at, &args)?;
        Ok(stop)
    }

    /// `_match_arguments_partial` and `consume_positionals`.
    fn consume_positionals(
        &mut self,
        start: usize,
        kinds: &str,
        words: &[String],
    ) -> Result<usize, Stop> {
        let shapes: Vec<_> = self
            .positionals
            .iter()
            .map(|&at| match self.nargs(at) {
                Nargs::One => "(-*A-*)",
                Nargs::Optional => "(-*A?-*)",
                Nargs::Star => "(-*[A-]*)",
                Nargs::Plus => "(-*A[A-]*)",
                Nargs::Remainder => "(.*)",
            })
            .collect();
        let tail = &kinds[start..];
        let mut lengths = Vec::new();
        for count in (1..=shapes.len()).rev() {
            let pattern = format!(r"\A{}", shapes[..count].concat());
            // The shapes are fixed text, so the pattern always compiles.
            let Some(groups) = Regex::new(&pattern).ok().and_then(|re| re.captures(tail)) else {
                continue;
            };
            lengths = (1..=count)
                .map(|i| groups.get(i).map_or(0, |group| group.len()))
                .collect();
            let end = groups.get(0).map_or(0, |whole| whole.end());
            if tail.as_bytes().get(end) == Some(&b'O') {
                while lengths.last() == Some(&0) {
                    lengths.pop();
                }
            }
            break;
        }
        let taken: Vec<_> = self.positionals.drain(..lengths.len()).collect();
        let mut start = start;
        for (at, length) in taken.into_iter().zip(lengths) {
            let mut args = words[start..start + length].to_vec();
            if self.nargs(at) != Nargs::Remainder && kinds[start..start + length].contains('-') {
                if let Some(separator) = args.iter().position(|word| word == "--") {
                    args.remove(separator);
                }
            }
            start += length;
            self.take(at, &args)?;
        }
        Ok(start)
    }

    /// `take_action`: convert, check the exclusive groups, store.
    fn take(&mut self, at: usize, args: &[String]) -> Result<(), Stop> {
        self.seen.insert(at);
        let Some(spec) = self.specs.get(at) else {
            return Err(Stop::Help);
        };
        let mut read = Vec::with_capacity(args.len());
        if spec.kind != "flag" {
            for word in args {
                // A script's own words are not checked.
                match self.value(at, word) {
                    Ok(value) => read.push(value),
                    Err(Stop::Own(message)) => {
                        self.refused.get_or_insert(message);
                    }
                    Err(stop) => return Err(stop),
                }
            }
        }
        if spec.flag.is_some() || !args.is_empty() {
            self.given.insert(at);
            let typed = match spec.flag {
                Some(flag) => Supplied::option(flag, spec.kind == "flag"),
                None => Supplied::word(spec.name),
            };
            self.supplied.insert(spec.name.to_owned(), typed);
            for group in self.groups() {
                if !group.0.contains(&spec.flag.unwrap_or(spec.name)) {
                    continue;
                }
                let other = self.given.iter().copied().find(|&other| {
                    other != at
                        && self.specs[other]
                            .flag
                            .is_some_and(|flag| group.0.contains(&flag))
                });
                if let Some(other) = other {
                    let message = format!("not allowed with argument {}", self.title(other));
                    return Err(self.fail(at, &message));
                }
            }
        }
        let name = spec.name.to_owned();
        if spec.kind == "flag" {
            self.values.insert(name, Value::Flag(true));
        } else if spec.many {
            let texts = read.into_iter().filter_map(|value| match value {
                Value::Text(text) => Some(text),
                _ => None,
            });
            match self.values.get_mut(&name) {
                Some(Value::List(items)) if spec.flag.is_some() => items.extend(texts),
                _ => {
                    self.values.insert(name, Value::List(texts.collect()));
                }
            }
        } else if let Some(value) = read.pop() {
            // An optional word that took nothing keeps its default.
            self.values.insert(name, value);
        }
        Ok(())
    }

    /// The exclusive groups: their flags, and whether one is required.
    fn groups(&self) -> Vec<(Vec<&'a str>, bool)> {
        let reg: &'a Registry = self.reg;
        let groups = reg.exclusive.get(self.name).and_then(Json::as_array);
        groups
            .into_iter()
            .flatten()
            .map(|group| {
                let flags = group.get("flags").and_then(Json::as_array);
                (
                    flags
                        .into_iter()
                        .flatten()
                        .filter_map(Json::as_str)
                        .collect(),
                    group.get("required") == Some(&Json::Bool(true)),
                )
            })
            .collect()
    }

    fn own(&self, at: usize, message: &str) -> Stop {
        Stop::Own(format!("argument {}: {message}", self.title(at)))
    }

    /// `_get_value` and `_check_value`.
    fn value(&self, at: usize, word: &str) -> Result<Value, Stop> {
        let spec = &self.specs[at];
        let choose = |shown: &str, choices: &[&str]| {
            let message = format!(
                "invalid choice: {} (choose from {})",
                repr(shown),
                choices.join(", ")
            );
            self.fail(at, &message)
        };
        if spec.flag == Some("--days") && matches!(self.name, "telemetry.users" | "day.history") {
            return self.days(at, word);
        }
        let number = ascii_digits(strip(word));
        // Numbers as choices are `type=int` in Python: it reads the number,
        // then checks it.
        let numbered = spec.choices.as_ref().is_some_and(|choices| {
            choices
                .iter()
                .all(|choice| choice.bytes().all(|b| b.is_ascii_digit()))
        });
        let kind = if numbered { "int" } else { spec.kind };
        match kind {
            "int" => {
                let digits = number.bytes().filter(u8::is_ascii_digit).count();
                if digits > 4300 || !INT.is_match(&number) {
                    let message = format!("invalid int value: {}", repr(word));
                    return Err(self.fail(at, &message));
                }
                let plain = number.replace('_', "");
                let Ok(value) = plain.parse::<i64>() else {
                    return Err(self.own(at, "use a smaller plain number"));
                };
                if let Some(choices) = &spec.choices {
                    let shown = value.to_string();
                    if !choices.contains(&shown.as_str()) {
                        return Err(choose(&shown, choices));
                    }
                }
                // Two commands read a negative limit as Python's slice does.
                let signed = matches!(self.name, "report.list" | "jobs.interview-gaps")
                    && spec.flag == Some("--top");
                if value < 0 && !signed {
                    return Err(self.own(at, "use 0 or a larger number"));
                }
                Ok(if spec.kind == "int" {
                    Value::Int(value)
                } else {
                    Value::Text(value.to_string())
                })
            }
            "number" => {
                if !FLOAT.is_match(&number) {
                    let message = format!("invalid float value: {}", repr(word));
                    return Err(self.fail(at, &message));
                }
                let value = number.replace('_', "").parse::<f64>().ok();
                // A bet's metric can fall below zero.
                let signed = matches!(
                    (self.name, spec.flag),
                    ("indie.measure", Some("--value"))
                        | ("indie.bet", Some("--success" | "--pivot"))
                );
                // Every income goal reaches its handler, whose refusal of a
                // negative or non-finite number names US-112 (#2424).
                let goal = (self.name, spec.flag) == ("indie.goal", Some("--monthly"));
                // So does every task hours value: the rule words and logs
                // its own refusal (#2088).
                let hours = matches!(
                    (self.name, spec.flag),
                    ("work.task" | "work.task-set", Some("--hours")) | ("work.done", None)
                );
                let Some(value) = value.filter(|value| {
                    goal || hours || (value.is_finite() && (*value >= 0.0 || signed))
                }) else {
                    return Err(self.own(at, "use 0 or a larger number"));
                };
                Ok(Value::Number(if is_number(word) {
                    word.to_owned()
                } else {
                    value.to_string()
                }))
            }
            _ => match &spec.choices {
                Some(choices) if !choices.contains(&word) => Err(choose(word, choices)),
                _ => Ok(Value::Text(word.to_owned())),
            },
        }
    }

    /// `_users_days` and `_history_days`.
    fn days(&self, at: usize, word: &str) -> Result<Value, Stop> {
        let (max, more) = if self.name == "telemetry.users" {
            (365, "")
        } else {
            (120, " (the history keeps 120)")
        };
        let days = (!word.is_empty() && word.chars().all(is_decimal))
            .then(|| ascii_digits(word).parse::<i64>().ok())
            .flatten()
            .filter(|days| (1..=max).contains(days));
        match days {
            Some(days) => Ok(Value::Text(days.to_string())),
            None => Err(self.fail(
                at,
                &format!("use a whole number of days from 1 to {max}{more}"),
            )),
        }
    }

    /// The checks argparse makes once every word is read.
    fn finish(&self) -> Result<(), Stop> {
        let missing: Vec<_> = (0..self.specs.len())
            .filter(|at| self.specs[*at].required && !self.seen.contains(at))
            .map(|at| self.title(at))
            .collect();
        if !missing.is_empty() {
            return Err(Stop::Error(format!(
                "the following arguments are required: {}",
                missing.join(", ")
            )));
        }
        for (flags, required) in self.groups() {
            let given = self.given.iter().any(|&at| {
                self.specs[at]
                    .flag
                    .is_some_and(|flag| flags.contains(&flag))
            });
            if required && !given {
                return Err(Stop::Error(format!(
                    "one of the arguments {} is required",
                    flags.join(" ")
                )));
            }
        }
        match self.extras.as_slice() {
            [] => match &self.refused {
                Some(message) => Err(Stop::Error(message.clone())),
                None => Ok(()),
            },
            _ if self.name == "data.set" => Err(Stop::Error(DATA_SET.to_owned())),
            extras => Err(Stop::Error(format!("{UNRECOGNIZED}{}", extras.join(" ")))),
        }
    }
}
