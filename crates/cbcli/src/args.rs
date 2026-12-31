//! A conservative argparse reader for routed commands, built from each
//! command's argument spec in the generated registry.
//!
//! `parse_command` accepts only forms whose meaning is certain: exact `--flag`
//! names or a clear prefix, plain decimal numbers, values that do not start
//! with `-` (except signed `report list --top` integers), and listed choices.
//! Anything else returns `None`, and `read` (`argparse`) reads it as argparse
//! does, so a step command never hands its arguments to Python.
use crate::registry::{Json, Registry};
use std::collections::{BTreeMap, BTreeSet};

mod argparse;
pub use argparse::{read, Read};
pub(crate) use argparse::{read_with_extras, DATA_SET};
mod measurement;
mod unread;
pub(crate) use measurement::{accepts_measurement, option_like, DEFAULT_GROUPS, START_FLAGS};
pub(crate) use unread::unread;

/// One parsed value. A flag that was not given holds its registry default
/// (`Missing` when there is none), as argparse's namespace does.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Missing,
    Flag(bool),
    Text(String),
    Int(i64),
    /// The number as typed; argparse's `float()` would read it the same.
    Number(String),
    List(Vec<String>),
}

/// The parsed arguments of one command, by argparse destination name.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Parsed {
    // Private: `get` is the only way to read, so every read is seen.
    values: BTreeMap<String, Value>,
    /// The arguments the user typed, by destination name.
    supplied: BTreeMap<String, unread::Supplied>,
    read: unread::Reads,
}

impl Parsed {
    pub fn get(&self, name: &str) -> &Value {
        self.read.mark(name);
        self.values.get(name).unwrap_or(&Value::Missing)
    }

    /// Say that this return does not need these arguments, so the unread
    /// check (`unread`) passes them. Call it at that return only: the other
    /// paths stay checked.
    pub fn accept(&self, names: &[&str]) {
        for name in names {
            self.read.mark(name);
        }
    }

    /// True for a given `--flag`.
    pub fn flag(&self, name: &str) -> bool {
        matches!(self.get(name), Value::Flag(true))
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        match self.get(name) {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn int(&self, name: &str) -> Option<i64> {
        match self.get(name) {
            Value::Int(value) => Some(*value),
            _ => None,
        }
    }

    pub fn list(&self, name: &str) -> &[String] {
        match self.get(name) {
            Value::List(items) => items,
            _ => &[],
        }
    }
}

// Native-only options must not change the legacy ambiguity diagnostics.
// Both parsers check exact spellings before they look for abbreviations.
fn matches_prefix(command: &str, option: &str, prefix: &str) -> bool {
    if (command, option, prefix) == ("work.project.set", "--goal", "--g") {
        return false;
    }
    !matches!(
        (command, option),
        ("cards.next", "--answer")
            | ("exercises.list", "--number")
            | ("day.start", "--gate")
            | ("teach.next", "--daily")
            | ("sync.export" | "sync.import", "--scores")
            | (
                "work.proofs.list",
                "--check" | "--one-to-one" | "--week-page" | "--prep"
            )
            | ("work.proofs.view", "--fill")
    ) && option.starts_with(prefix)
}

struct Spec<'a> {
    name: &'a str,
    flag: Option<&'a str>,
    kind: &'a str,
    choices: Option<Vec<&'a str>>,
    required: bool,
    many: bool,
    default: &'a Json,
}

fn specs<'a>(row: &'a Json) -> Option<Vec<Spec<'a>>> {
    let mut out = Vec::new();
    for arg in row.get("args")?.as_array()? {
        let choices = match arg.get("choices") {
            Some(Json::Array(items)) => {
                Some(items.iter().map(Json::as_str).collect::<Option<Vec<_>>>()?)
            }
            _ => None,
        };
        out.push(Spec {
            name: arg.get("name")?.as_str()?,
            flag: arg.get("flag").and_then(Json::as_str),
            kind: arg.get("kind")?.as_str()?,
            choices,
            required: matches!(arg.get("required"), Some(Json::Bool(true))),
            many: matches!(arg.get("many"), Some(Json::Bool(true))),
            default: arg.get("default").unwrap_or(&Json::Null),
        });
    }
    if matches!(
        row.get("name").and_then(Json::as_str),
        Some("career.gain.add" | "career.gains")
    ) {
        out.iter_mut()
            .filter(|spec| spec.name == "tool")
            .for_each(add_gain_tools);
    }
    // Native-only option. Keep the frozen Python action registry intact.
    if row.get("name").and_then(Json::as_str) == Some("work.proofs.list") {
        for (name, flag) in [
            ("one-to-one", "--one-to-one"),
            ("week-page", "--week-page"),
            ("prep", "--prep"),
        ] {
            out.push(Spec {
                name,
                flag: Some(flag),
                kind: "flag",
                choices: None,
                required: false,
                many: false,
                default: &Json::Null,
            });
        }
    }
    let extra = match row.get("name").and_then(Json::as_str) {
        Some("cards.next") => Some(("answer", "--answer", "text")),
        Some("exercises.list") => Some(("number", "--number", "text")),
        Some("day.start") => Some(("gate", "--gate", "flag")),
        Some("work.proofs.list") => Some(("check", "--check", "text")),
        Some("teach.next") => Some(("daily", "--daily", "flag")),
        Some("learn.concepts") => Some(("json", "--json", "flag")),
        Some("work.proofs.view") => Some(("fill", "--fill", "flag")),
        _ => None,
    };
    if let Some((name, flag, kind)) = extra {
        out.push(Spec {
            name,
            flag: Some(flag),
            kind,
            choices: None,
            required: false,
            many: false,
            default: &Json::Null,
        });
    }
    Some(out)
}

/// Intentional difference (#3325): enabler bets add `--tool` names to the
/// registry's four. With no such bet, every message is Python's.
fn add_gain_tools(spec: &mut Spec) {
    let Ok(vault) = careerbrew_vault::transfer::Context::from_env() else {
        return;
    };
    match careerbrew_career::gain_tools::names(&vault.root) {
        Ok(names) => {
            if let Some(choices) = &mut spec.choices {
                for name in names {
                    if !choices.contains(&name.as_str()) {
                        choices.push(interned(name));
                    }
                }
            }
        }
        // Damaged bets: take any name, so the command says what to fix.
        Err(_) => {
            spec.kind = "text";
            spec.choices = None;
        }
    }
}

/// `name` kept for the life of the program, once for each distinct name.
fn interned(name: String) -> &'static str {
    static NAMES: std::sync::Mutex<BTreeSet<&'static str>> = std::sync::Mutex::new(BTreeSet::new());
    let mut names = NAMES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(known) = names.get(name.as_str()) {
        return known;
    }
    let kept: &'static str = Box::leak(name.into_boxed_str());
    names.insert(kept);
    kept
}

/// With no words after the command, every required argument is missing.
/// argparse lists these in declaration order and uses the flag spelling
/// for options. Never include user input in this diagnostic.
pub(crate) fn missing_required(reg: &Registry, row: &Json, name: &str) -> Option<String> {
    let missing: Vec<_> = specs(row)?
        .into_iter()
        .filter(|arg| arg.required)
        .map(|arg| arg.flag.unwrap_or(arg.name))
        .collect();
    if missing.is_empty() {
        return None;
    }
    let path = name.replace('.', " ");
    let (usage, _) = reg.help(&path)?.split_once("\n\n")?;
    Some(format!(
        "{usage}\ncareerbrew {path}: error: the following arguments are required: {}\n",
        missing.join(", ")
    ))
}

fn is_int(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

fn is_number(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    let mut parts = body.splitn(2, '.');
    let whole = parts.next().unwrap_or("");
    let frac = parts.next();
    !whole.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && frac.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
}

/// Reads one value of `spec`'s kind, or None for a form argparse could read
/// differently (or reject).
fn value_of(spec: &Spec, text: &str) -> Option<Value> {
    if text.is_empty() && spec.kind != "text" {
        return None;
    }
    if let Some(choices) = &spec.choices {
        if !choices.contains(&text) {
            return None;
        }
    }
    match spec.kind {
        "int" if is_int(text) => text.parse().ok().map(Value::Int),
        "number" if is_number(text) => Some(Value::Number(text.to_owned())),
        "text" | "choice" => Some(Value::Text(text.to_owned())),
        _ => None,
    }
}

/// The registry default, in the form a given value would take.
fn default_of(spec: &Spec) -> Option<Value> {
    Some(match (spec.default, spec.kind) {
        (Json::Null, "flag") => Value::Flag(false),
        (Json::Null, _) if spec.many => Value::List(Vec::new()),
        (Json::Null, _) => Value::Missing,
        (Json::Bool(value), _) => Value::Flag(*value),
        (Json::Number(text), "int") => Value::Int(text.parse().ok()?),
        (Json::Number(text), _) => Value::Number(text.clone()),
        (Json::Str(text), _) if spec.many => {
            // A text default on an append flag: argparse appends to it,
            // which the registry cannot show; refuse such a command.
            if text.is_empty() {
                Value::List(Vec::new())
            } else {
                return None;
            }
        }
        (Json::Str(text), _) => Value::Text(text.clone()),
        (Json::Array(items), _) if spec.many && items.is_empty() => Value::List(Vec::new()),
        _ => return None,
    })
}

/// Whether `flag` of `name` takes a value word.
pub(crate) fn takes_value(reg: &Registry, name: &str, flag: &str) -> bool {
    reg.rows
        .iter()
        .find(|row| row.get("name").and_then(Json::as_str) == Some(name))
        .and_then(specs)
        .is_some_and(|specs| {
            specs
                .iter()
                .any(|s| s.flag == Some(flag) && s.kind != "flag")
        })
}

/// Text whose Python `repr` is the text in quotes.
fn plain_word(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|c| (' '..='~').contains(&c) && !matches!(c, '\'' | '\\'))
}

/// argparse's message for one wrong value of a flag. None for a value
/// whose `repr` needs escapes, and for a kind it words another way.
fn bad_value(spec: &Spec, flag: &str, word: &str) -> Option<String> {
    if !plain_word(word) {
        return None;
    }
    match &spec.choices {
        // Numbers as choices are `type=int` in Python: it converts first,
        // then names the number it read.
        Some(choices) if choices.iter().all(|choice| is_int(choice)) => {
            let listed = choices.join(", ");
            match word.parse::<i64>() {
                Err(_) if !is_int(word) => {
                    Some(format!("argument {flag}: invalid int value: '{word}'"))
                }
                Ok(number) if !choices.contains(&number.to_string().as_str()) => Some(format!(
                    "argument {flag}: invalid choice: '{number}' (choose from {listed})"
                )),
                _ => None,
            }
        }
        Some(choices) if spec.kind != "int" && !choices.contains(&word) => {
            // CPython 3.12.16 prints the choices without quotes.
            Some(format!(
                "argument {flag}: invalid choice: '{word}' (choose from {})",
                choices.join(", ")
            ))
        }
        None if spec.kind == "int" && !is_int(word) => {
            Some(format!("argument {flag}: invalid int value: '{word}'"))
        }
        _ => None,
    }
}

/// The start of the one message that argparse's top parser words.
pub(crate) const UNRECOGNIZED: &str = "unrecognized arguments: ";

/// Whether every word so far is a value its positional takes.
fn reads_all(positionals: &[&Spec], words: &[&str]) -> bool {
    positionals
        .iter()
        .zip(words)
        .all(|(spec, word)| value_of(spec, word).is_some())
}

/// Whether argparse would only set this word aside: a leaf command, and
/// printable text its message shows as it is.
fn sets_aside(reg: &Registry, name: &str, word: &str) -> bool {
    let parent = format!("{name}.");
    !matches!(name, "data.set" | "ops.run" | "start")
        && word.chars().all(|c| (' '..='~').contains(&c))
        && !word.is_empty()
        && !reg.rows.iter().any(|row| {
            row.get("name")
                .and_then(Json::as_str)
                .is_some_and(|other| other.starts_with(&parent))
        })
}

/// Parses `rest` (the words after the command's own words) for the
/// registry command `name`.
pub fn parse(reg: &Registry, name: &str, rest: &[String]) -> Option<Parsed> {
    parse_command(reg, name, rest)?.ok()
}

/// None hands unsupported syntax to Python. A known invalid combination
/// carries the argparse diagnostic instead of arguments for a handler.
pub(crate) fn parse_command(
    reg: &Registry,
    name: &str,
    rest: &[String],
) -> Option<Result<Parsed, String>> {
    // Execution uses exact options and conservative argument forms.
    let row = reg
        .rows
        .iter()
        .find(|row| row.get("name").and_then(Json::as_str) == Some(name))?;
    let specs = specs(row)?;
    let mut values = BTreeMap::new();
    for spec in &specs {
        values.insert(spec.name.to_owned(), default_of(spec)?);
    }
    let dash_file = matches!(name, "work.feed.add" | "work.feed.research");
    let positionals: Vec<&Spec> = specs.iter().filter(|s| s.flag.is_none()).collect();
    // actions.argv_for places all positionals in one chunk after "--".
    // Exclude the script remainder, whose own options belong to the child.
    // Parse the prefix independently so a missing option value cannot consume
    // the first positional. No switch after the separator is reinterpreted.
    // `ops.run` keeps a `--` after the script name: it is the script's word.
    let separator = rest.iter().position(|word| word == "--");
    let (rest, tail) = match separator.filter(|i| name != "ops.run" || *i == 0) {
        Some(i) => {
            let tail = &rest[i + 1..];
            if name == "ops.run"
                || tail.is_empty()
                || tail
                    .iter()
                    .any(|word| word.starts_with('-') && !(dash_file && word == "-"))
            {
                return None;
            }
            (&rest[..i], tail)
        }
        None => (rest, &[][..]),
    };
    // Only the last positional may take many words. An optional positional
    // before the last one is read only when every positional word comes
    // before the first flag: argparse then fills them left to right in one
    // chunk. Any other shape depends on argparse's regex matching.
    let inner = positionals.iter().rev().skip(1);
    if inner.clone().any(|s| s.many) {
        return None;
    }
    let inner_optional = inner.clone().any(|s| !s.required);
    let trailing_list = positionals.last().is_some_and(|s| s.many);
    let mut positionals_closed = false;
    let mut words: Vec<&str> = Vec::new();
    let mut given: Vec<&str> = Vec::new();
    let mut extras: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        // After the script name, argparse gives the child every word.
        // Its flags are not careerbrew options.
        if name == "ops.run" && !words.is_empty() {
            words.extend(rest[i..].iter().map(String::as_str));
            break;
        }
        let arg = rest[i].as_str();
        if arg.starts_with('-') && !(dash_file && arg == "-") {
            if !arg.starts_with("--") || arg == "--" {
                return None;
            }
            let (flag, attached) = match arg.split_once('=') {
                Some((flag, value)) => (flag, Some(value)),
                None => (arg, None),
            };
            let spec = match specs.iter().find(|s| s.flag == Some(flag)) {
                Some(spec) => spec,
                None => {
                    let mut near = specs
                        .iter()
                        .filter(|s| s.flag.is_some_and(|f| matches_prefix(name, f, flag)));
                    let Some(spec) = near.next() else {
                        // A word after it may be its value or a positional.
                        let alone = attached.is_some()
                            || rest.get(i + 1).is_none_or(|next| next.starts_with("--"));
                        // A word with a space may be a positional.
                        if "--help".starts_with(flag)
                            || !alone
                            || arg.contains(' ')
                            || !sets_aside(reg, name, arg)
                        {
                            return None;
                        }
                        extras.push(arg);
                        i += 1;
                        continue;
                    };
                    if let Some(second) = near.next() {
                        let mut all = vec![spec.flag?, second.flag?];
                        all.extend(near.filter_map(|s| s.flag));
                        // `--help` is an option of every parser too.
                        if "--help".starts_with(flag) || !plain_word(arg) || !tail.is_empty() {
                            return None;
                        }
                        return Some(Err(format!(
                            "ambiguous option: {arg} could match {}",
                            all.join(", ")
                        )));
                    }
                    if "--help".starts_with(flag) {
                        return None;
                    }
                    spec
                }
            };
            let flag = spec.flag?;
            // Once argparse reaches a trailing list, it cannot resume it
            // after an option, even if the list took zero words.
            positionals_closed |= inner_optional
                || (trailing_list && !words.is_empty() && words.len() >= inner.len());
            given.push(spec.flag?);
            if spec.kind == "flag" {
                if let Some(value) = attached {
                    if reg.exclusive.get(name).is_some()
                        || !plain_word(value)
                        || !tail.is_empty()
                        || !reads_all(&positionals, &words)
                    {
                        return None;
                    }
                    return Some(Err(format!(
                        "argument {flag}: ignored explicit argument '{value}'"
                    )));
                }
                values.insert(spec.name.to_owned(), Value::Flag(true));
                i += 1;
                continue;
            }
            // Advance to the first unconsumed token in either spelling.
            i += 1;
            // Label letters may start with `-`, an unmarked row. argparse took
            // that for an option.
            let row_marks = |word: &str| {
                name == "jobs.profession"
                    && flag == "--labels"
                    && word != "--"
                    && !word.is_empty()
                    && word.bytes().all(|byte| matches!(byte, b'r' | b'w' | b'-'))
            };
            let word = match attached {
                Some(word) => word,
                None => {
                    let next = rest.get(i).map(String::as_str);
                    // The end of the line or another long option.
                    if next.is_none_or(|word| {
                        word.starts_with("--") && word != "--" && !row_marks(word)
                    }) {
                        if spec.many
                            || reg.exclusive.get(name).is_some()
                            || !reads_all(&positionals, &words)
                            || !tail.is_empty()
                        {
                            return None;
                        }
                        return Some(Err(format!("argument {flag}: expected one argument")));
                    }
                    i += 1;
                    next?
                }
            };
            let signed_limit = matches!(name, "report.list" | "jobs.interview-gaps")
                && flag == "--top"
                && spec.kind == "int";
            let standup_stream = name == "work.standup"
                && matches!(flag, "--rows" | "--talk" | "--extra" | "--proof")
                && word == "-";
            let stdin_word = word == "-"
                && matches!(
                    (name, flag),
                    ("work.feed.analyze", "--json")
                        | ("work.live.start", "--sources")
                        | ("work.review-ask", "--check")
                        | ("work.proofs.save", "--file")
                        | ("work.teacher", "--change")
                );
            if word.starts_with('-')
                && !signed_limit
                && !standup_stream
                && !stdin_word
                && !row_marks(word)
            {
                return None;
            }
            let accepts_prd_exponent = name == "work.project.prd"
                && flag == "--slot"
                && word
                    .split_once(['e', 'E'])
                    .is_some_and(|(mantissa, exponent)| {
                        let exponent = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
                        is_number(mantissa)
                            && !exponent.is_empty()
                            && exponent.bytes().all(|byte| byte.is_ascii_digit())
                    });
            let value = if accepts_prd_exponent {
                Value::Number(word.to_owned())
            } else {
                match value_of(spec, word) {
                    Some(value) => value,
                    // An exclusive group could report its conflict first.
                    // argparse converts an earlier positional word first,
                    // so a wrong one is the error it reports.
                    None if reg.exclusive.get(name).is_none()
                        && reads_all(&positionals, &words) =>
                    {
                        return bad_value(spec, flag, word).map(Err)
                    }
                    None => return None,
                }
            };
            if spec.many {
                let (Some(Value::List(items)), Value::Text(text)) =
                    (values.get_mut(spec.name), value)
                else {
                    return None;
                };
                items.push(text);
                // An append flag leaves the next word for a positional.
                // An extend flag consumes up to the next option.
                match reg.list_mode(name, spec.name)? {
                    "append" => {}
                    "extend" => {
                        // argparse takes one word for an attached value, so
                        // the next word is a positional there. Python parses it.
                        if attached.is_some()
                            && rest.get(i).is_some_and(|next| !next.starts_with('-'))
                        {
                            return None;
                        }
                        while let Some(next) = rest.get(i).filter(|word| !word.starts_with('-')) {
                            let Value::Text(text) = value_of(spec, next)? else {
                                return None;
                            };
                            items.push(text);
                            i += 1;
                        }
                    }
                    _ => return None,
                }
            } else {
                values.insert(spec.name.to_owned(), value);
            }
        } else {
            if positionals_closed {
                return None;
            }
            words.push(arg);
            i += 1;
        }
    }
    if !tail.is_empty() {
        if !words.is_empty() {
            return None;
        }
        words.extend(tail.iter().map(String::as_str));
    }
    let mut words = words.into_iter();
    let mut supplied = BTreeMap::new();
    for spec in &specs {
        if let Some(flag) = spec.flag.filter(|flag| given.contains(flag)) {
            let option = unread::Supplied::option(flag, spec.kind == "flag");
            supplied.insert(spec.name.to_owned(), option);
        }
    }
    for spec in &positionals {
        if spec.many {
            let rest: Vec<String> = words.by_ref().map(str::to_owned).collect();
            for word in &rest {
                value_of(spec, word)?;
            }
            if !rest.is_empty() {
                supplied.insert(spec.name.to_owned(), unread::Supplied::word(spec.name));
            }
            values.insert(spec.name.to_owned(), Value::List(rest));
        } else if let Some(word) = words.next() {
            let Some(value) = value_of(spec, word) else {
                // argparse names it by the metavar the usage shows, or by
                // its destination when the usage lists the choices.
                if reg.exclusive.get(name).is_some() || positionals.len() != 1 {
                    return None;
                }
                let usage = reg.help(&name.replace('.', " "))?.split_once("\n\n")?.0;
                let listed = spec
                    .choices
                    .as_ref()
                    .map(|choices| format!("{{{}}}", choices.join(",")));
                let named = usage
                    .split(|c: char| c.is_whitespace() || "[]".contains(c))
                    .any(|word| word == spec.name || listed.as_deref() == Some(word));
                if !named {
                    return None;
                }
                return bad_value(spec, spec.name, word).map(Err);
            };
            supplied.insert(spec.name.to_owned(), unread::Supplied::word(spec.name));
            values.insert(spec.name.to_owned(), value);
        }
    }
    // A command whose positionals are absent, or all required single words,
    // sets every further plain word aside, in order with the unknown options
    // only when there is one kind of them.
    let spare: Vec<&str> = words.collect();
    if !spare.is_empty() {
        if !positionals.iter().all(|s| s.required && !s.many)
            || !tail.is_empty()
            || !extras.is_empty()
            || !spare.iter().all(|word| sets_aside(reg, name, word))
        {
            return None;
        }
        extras = spare;
    }
    // argparse names every missing argument, in the parser's order.
    let missing: Vec<&str> = specs
        .iter()
        .filter(|s| s.required)
        .filter(|s| match s.flag {
            Some(flag) => !given.contains(&flag),
            None => match values.get(s.name) {
                Some(Value::List(items)) => items.is_empty(),
                Some(Value::Missing) => true,
                _ => false,
            },
        })
        .map(|s| s.flag.unwrap_or(s.name))
        .collect();
    let mut required_group = None;
    if let Some(groups) = reg.exclusive.get(name) {
        for group in groups.as_array()? {
            let flags = group
                .get("flags")?
                .as_array()?
                .iter()
                .map(Json::as_str)
                .collect::<Option<Vec<_>>>()?;
            let mut present = given.iter().copied().filter(|f| flags.contains(f));
            let error = match present.next() {
                Some(first) => present
                    .find(|f| *f != first)
                    .map(|second| format!("argument {second}: not allowed with argument {first}")),
                None if group.get("required")? == &Json::Bool(true) => Some(format!(
                    "one of the arguments {} is required",
                    flags.join(" ")
                )),
                None => None,
            };
            match error {
                Some(message) if message.starts_with("argument ") => return Some(Err(message)),
                Some(message) => required_group = required_group.or(Some(message)),
                None => {}
            }
        }
    }
    if !missing.is_empty() {
        // A positional with a metavar is named by it: Python words that.
        let usage = reg.help(&name.replace('.', " "))?.split_once("\n\n")?.0;
        let shown = |name: &&str| {
            name.starts_with('-')
                || usage
                    .split(|c: char| c.is_whitespace() || "[]".contains(c))
                    .any(|word| word == *name)
        };
        return missing.iter().all(shown).then(|| {
            Err(format!(
                "the following arguments are required: {}",
                missing.join(", ")
            ))
        });
    }
    match required_group {
        Some(message) => Some(Err(message)),
        None if !extras.is_empty() && !tail.is_empty() => None,
        None if !extras.is_empty() => Some(Err(format!("{UNRECOGNIZED}{}", extras.join(" ")))),
        None => Some(Ok(Parsed {
            values,
            supplied,
            read: Default::default(),
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg() -> Registry {
        Registry::load().unwrap()
    }

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn reads_positionals_flags_ints_and_repeats() {
        let got = parse(
            &reg(),
            "work.priority.set",
            &words("acme --rank 2 --match */acme --match PROJ-*"),
        )
        .unwrap();
        assert_eq!(got.text("project"), Some("acme"));
        assert_eq!(got.int("rank"), Some(2));
        assert_eq!(got.list("match"), ["*/acme", "PROJ-*"]);
    }

    #[test]
    fn project_set_keeps_the_group_short_form_alongside_goal() {
        let r = reg();
        let name = "work.project.set";
        let old = parse(&r, name, &words("billing --group team")).unwrap();
        assert_eq!(old.text("group"), Some("team"));
        for short in ["billing --g team", "billing --g=team"] {
            assert_eq!(parse(&r, name, &words(short)).unwrap(), old);
        }
        let both = parse(&r, name, &words("billing --g team --goal delivery")).unwrap();
        assert_eq!(both.text("group"), Some("team"));
        assert_eq!(both.text("goal"), Some("delivery"));
        for flag in ["--go", "--goa"] {
            assert_eq!(
                parse(
                    &r,
                    name,
                    &words(&format!("billing --g team {flag} delivery"))
                )
                .unwrap(),
                both
            );
        }
    }

    #[test]
    fn options_can_precede_unconsumed_positionals() {
        let r = reg();
        let got = parse(&r, "exercises.sync", &words("--leetcode user a b")).unwrap();
        assert_eq!(got.list("solved"), ["a", "b"]);
        let got = parse(&r, "work.priority.set", &words("--match x* --rank 2 acme")).unwrap();
        assert_eq!(got.text("project"), Some("acme"));
        assert_eq!(got.list("match"), ["x*"]);
    }

    #[test]
    fn a_trailing_list_closes_after_the_last_required_word() {
        let r = reg();
        let name = "work.project.gate";
        let got = parse(&r, name, &words("acme --undo links ref")).unwrap();
        assert_eq!(got.list("refs"), ["ref"]);
        assert_eq!(parse(&r, name, &words("acme links --undo ref")), None);
    }

    #[test]
    fn a_repeated_option_does_not_conflict_with_itself() {
        let r = reg();
        let got = parse(
            &r,
            "work.project.list",
            &words("--status all --status active"),
        )
        .unwrap();
        assert_eq!(got.text("status"), Some("active"));
        assert!(parse(&r, "work.project.list", &words("--all --all"))
            .unwrap()
            .flag("all"));
        assert_eq!(
            parse(&r, "work.project.list", &words("--active --active --all")),
            None
        );
        assert_eq!(
            parse(&r, "work.project.rules-set", &words("demo --yes")),
            None
        );
    }

    #[test]
    fn fills_defaults_and_unset_flags() {
        let got = parse(&reg(), "day.check", &[]).unwrap();
        assert!(!got.flag("json"));
        let got = parse(&reg(), "day.check", &words("--json")).unwrap();
        assert!(got.flag("json"));
    }

    #[test]
    fn options_with_choices_use_the_choice_kind() {
        for row in &reg().rows {
            let name = row.get("name").unwrap().as_str().unwrap();
            for arg in row.get("args").unwrap().as_array().unwrap() {
                if matches!(arg.get("choices"), Some(Json::Array(_))) {
                    let option = arg.get("name").unwrap().as_str().unwrap();
                    assert_eq!(
                        arg.get("kind").and_then(Json::as_str),
                        Some("choice"),
                        "{name} {option}"
                    );
                }
            }
        }
    }

    #[test]
    fn attached_and_separate_values_agree_across_the_registry() {
        let r = reg();
        let mut commands = 0;
        let mut options = 0;
        for row in &r.rows {
            let name = row.get("name").unwrap().as_str().unwrap();
            let specs = specs(row).unwrap();
            let mut split = Vec::new();
            let mut joined = Vec::new();
            // Supply positional arguments first, so no list is split by an option.
            for spec in specs.iter().filter(|s| s.flag.is_none()).chain(
                specs
                    .iter()
                    .filter(|s| s.flag.is_some() && s.kind != "flag"),
            ) {
                let word = match spec.kind {
                    "choice" => spec.choices.as_ref().unwrap()[0],
                    "int" => "2",
                    "number" => "1.5",
                    "text" => "a=b",
                    kind => panic!("unhandled {name} {kind}"),
                };
                if let Some(flag) = spec.flag {
                    options += 1;
                    // Check the undo form on its own so the other case can
                    // include --remove without making both invocations invalid.
                    if name == "work.project.source" && flag == "--undo-remove" {
                        let mut separate = split.clone();
                        separate.extend([flag.to_owned(), word.to_owned()]);
                        let mut attached = joined.clone();
                        attached.push(format!("{flag}={word}"));
                        let expected = parse(&r, name, &separate).unwrap();
                        assert_eq!(parse(&r, name, &attached), Some(expected), "{name}");
                        continue;
                    }
                    split.push(flag.to_owned());
                    joined.push(format!("{flag}={word}"));
                } else {
                    joined.push(word.to_owned());
                }
                split.push(word.to_owned());
            }
            if split == joined {
                continue;
            }
            let expected = parse(&r, name, &split).unwrap_or_else(|| panic!("{name} {split:?}"));
            assert_eq!(parse(&r, name, &joined), Some(expected), "{name}");
            commands += 1;
        }
        assert!(
            commands >= 130 && options >= 312,
            "{commands} commands, {options} options"
        );
    }

    #[test]
    fn attached_text_is_one_value_and_repeats_keep_order() {
        let r = reg();
        let got = parse(
            &r,
            "work.priority.set",
            &words("tools --match=a=b --rank=1 --match c --match="),
        )
        .unwrap();
        assert_eq!(got.list("match"), ["a=b", "c", ""]);
        assert_eq!(got.int("rank"), Some(1));
        assert!(parse(&r, "day.check", &words("--json=false")).is_none());
        assert!(parse(&r, "work.project.list", &words("--status=invalid")).is_none());
    }

    #[test]
    fn revealing_a_card_requires_the_full_flag() {
        let r = reg();
        for prefix in ["--", "-"] {
            let help = if prefix == "-" {
                "-h, --help"
            } else {
                "--help"
            };
            let input = format!("{prefix}=1");
            assert_eq!(
                read(&r, "cards.next", &words(&input)),
                Some(Read::Error(format!(
                    "ambiguous option: {input} could match {help}, --count, --json"
                )))
            );
        }
        assert!(matches!(
            read(&r, "cards.next", &words("--ans c1")),
            Some(Read::Error(_))
        ));
        for input in ["--answer c1", "--answer=c1"] {
            let parsed = parse(&r, "cards.next", &words(input)).unwrap();
            assert_eq!(parsed.text("answer"), Some("c1"));
        }
    }

    #[test]
    fn refuses_every_uncertain_form() {
        let r = reg();
        // A unique prefix names its flag, as in argparse.
        let near = parse(&r, "work.priority.set", &words("acme --ran=2")).unwrap();
        assert_eq!(near.int("rank"), Some(2));
        for argv in [
            "acme --rank two",
            "acme --rank=two",
            "acme --rank=",
            "acme --rank=2=3",
            "acme --match=one extra",
            "acme --match=--help",
            "acme --rank -2x",
            "acme extra",
            "--rank 2",
            "acme -- --rank",
        ] {
            assert_eq!(parse(&r, "work.priority.set", &words(argv)), None, "{argv}");
        }
        assert_eq!(parse(&r, "no.such.command", &[]), None);
    }

    #[test]
    fn inner_optional_positionals_fill_left_to_right_before_any_flag() {
        let r = reg();
        let got = parse(&r, "day.handoff", &words("add prs synthetic")).unwrap();
        assert_eq!(got.text("action"), Some("add"));
        assert_eq!(got.text("section"), Some("prs"));
        assert_eq!(got.text("text"), Some("synthetic"));
        let got = parse(&r, "day.handoff", &words("done h-1")).unwrap();
        assert_eq!(got.text("section"), Some("h-1"));
        assert_eq!(got.text("text"), None);
        assert!(parse(&r, "day.handoff", &words("show --today")).is_some());
        let got = parse(&r, "day.handoff", &words("add prs t --link u")).unwrap();
        assert_eq!(got.text("link"), Some("u"));
        // A positional word after a flag: argparse may split the chunk.
        assert_eq!(parse(&r, "day.handoff", &words("add --link u prs t")), None);
        assert_eq!(parse(&r, "day.handoff", &words("add prs --link u t")), None);
    }

    #[test]
    fn positional_separator_matches_plain_values_across_the_registry() {
        let r = reg();
        let mut commands = 0;
        for row in &r.rows {
            let name = row.get("name").unwrap().as_str().unwrap();
            if matches!(name, "actions" | "ops.run") {
                continue;
            }
            let mut options = Vec::new();
            let mut positionals = Vec::new();
            for spec in specs(row).unwrap() {
                let target = if let Some(flag) = spec.flag {
                    if !spec.required {
                        continue;
                    }
                    options.push(flag.to_owned());
                    &mut options
                } else {
                    &mut positionals
                };
                let value = match spec.kind {
                    "choice" => spec.choices.as_ref().unwrap()[0],
                    "int" => "2",
                    "number" => "1.5",
                    "text" => "example",
                    "flag" => continue,
                    kind => panic!("unknown kind {kind}"),
                };
                target.push(value.to_owned());
            }
            if positionals.is_empty() {
                continue;
            }
            // The group is required even though each member is optional.
            if name == "work.project.rules-set" {
                options.push("--clear".to_owned());
            }
            let mut plain = positionals.clone();
            plain.extend_from_slice(&options);
            let expected = parse(&r, name, &plain).unwrap_or_else(|| panic!("plain {name}"));
            options.push("--".to_owned());
            options.extend(positionals);
            assert_eq!(parse(&r, name, &options), Some(expected), "{name}");
            commands += 1;
        }
        assert!(commands >= 138, "only {commands} commands");
    }

    #[test]
    fn uncertain_separator_shapes_stay_on_the_fallback() {
        let r = reg();
        for (name, line) in [
            ("ops.run", "-- scan plain"),
            ("work.priority.set", "--rank -- tools"),
            ("work.priority.set", "-- tools --rank"),
            ("exercises.sync", "one -- two"),
            ("exercises.sync", "-- -- two"),
            ("day.check", "-- text"),
            ("machine.set", "-- invalid-role"),
            ("day.handoff", "--"),
        ] {
            assert!(parse(&r, name, &words(line)).is_none(), "{name} {line}");
        }
    }

    #[test]
    fn numbers_are_plain_decimals_only() {
        assert!(is_int("-12") && is_int("0") && !is_int("+1") && !is_int("1_0") && !is_int(""));
        assert!(
            is_number("1.5")
                && is_number("-2")
                && !is_number("1.")
                && !is_number(".5")
                && !is_number("1e3")
        );
    }
}
