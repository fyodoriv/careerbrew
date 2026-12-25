//! Validate saved commands against the CLI registry without running them.
//! The execution parser can still leave unusual syntax to Python.

use super::{specs, Json, Registry, Spec};
use careerbrew_policy::text::{is_decimal, strip};
use regex::Regex;
use std::{collections::BTreeSet, sync::LazyLock};

const START_FLAGS: &[&str] = &["--no-watch", "--no-web", "--no-refresh"];
const DEFAULT_GROUPS: &[&str] = &[
    "config",
    "day question",
    "work agent",
    "work claim",
    "work feed",
    "work live",
    "work priority",
    "work promise",
    "work session",
    "work team",
];

// Unlike a value following "--", a hyphenated word is usually an option.
static NEGATIVE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A-(?:\d+|\d*\.\d+)\z").unwrap());
pub(super) static FLOAT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\A[+-]?(?i:inf(?:inity)?|nan|(?:[0-9](?:_?[0-9])*(?:\.(?:[0-9](?:_?[0-9])*)?)?|\.[0-9](?:_?[0-9])*)(?:e[+-]?[0-9](?:_?[0-9])*)?)\z").unwrap()
});
pub(super) static INT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[+-]?[0-9](?:_?[0-9])*\z").unwrap());

pub(super) fn option_like(value: &str) -> bool {
    value.starts_with('-') && value != "-" && !value.contains(' ') && !NEGATIVE.is_match(value)
}

fn option<'a>(word: &str, flags: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    if !word.starts_with("--") || word == "--" {
        return None;
    }
    let mut found = None;
    let mut ambiguous = false;
    for flag in flags {
        if word == flag {
            return Some(flag);
        }
        if flag.starts_with(word) {
            ambiguous |= found.replace(flag).is_some();
        }
    }
    if ambiguous {
        None
    } else {
        found
    }
}

fn command_end(words: &[String], path: &str) -> Option<usize> {
    let mut end = 0;
    for expected in path.split_ascii_whitespace() {
        if words.get(end).is_some_and(|word| word == "--") {
            end += 1;
        }
        if words.get(end)?.as_str() != expected {
            return None;
        }
        end += 1;
    }
    Some(end)
}

pub(crate) fn accepts_measurement(reg: &Registry, argv: &[String]) -> bool {
    let mut words = argv;
    while let Some(word) = words
        .first()
        .filter(|word| option_like(word) && *word != "--")
    {
        if option(word, START_FLAGS.iter().copied()).is_none() {
            return false;
        }
        words = &words[1..];
    }
    if words.is_empty() {
        return true;
    }
    if DEFAULT_GROUPS
        .iter()
        .any(|group| command_end(words, group) == Some(words.len()))
    {
        return true;
    }
    let found = reg
        .rows
        .iter()
        .filter_map(|row| {
            let path = row.get("command")?.as_str()?.strip_prefix("careerbrew ")?;
            let end = command_end(words, path)?;
            Some((row, end))
        })
        .max_by_key(|(_, end)| *end);
    let Some((row, end)) = found else {
        return false;
    };
    let (Some(name), Some(specs)) = (row.get("name").and_then(Json::as_str), specs(row)) else {
        return false;
    };
    leaf(reg, name, &specs, &words[end..])
}

fn leaf(reg: &Registry, name: &str, specs: &[Spec<'_>], words: &[String]) -> bool {
    let flags: Vec<_> = specs.iter().filter(|spec| spec.flag.is_some()).collect();
    let mut positionals = specs
        .iter()
        .filter(|spec| spec.flag.is_none())
        .collect::<Vec<_>>();
    if name == "ops.run" {
        return match words {
            [first, ..] if first != "--" => !option_like(first),
            [_, _, ..] => true,
            _ => false,
        };
    }
    let mut given = BTreeSet::new();
    let kinds = pattern(&flags, words);
    let mut at = 0;
    while at < words.len() {
        if kinds.as_bytes()[at] != b'O' {
            let Some((length, matched)) =
                consume_positionals(&kinds[at..], &positionals, &words[at..])
            else {
                return false;
            };
            if length == 0 {
                return false;
            }
            at += length;
            positionals.drain(..matched);
            continue;
        }
        let word = &words[at];
        let (flag, value) = word
            .split_once('=')
            .map_or((word.as_str(), None), |(flag, value)| (flag, Some(value)));
        let Some(flag) = option(
            flag,
            flags.iter().filter_map(|spec| spec.flag).chain(["--help"]),
        ) else {
            return false;
        };
        let Some(spec) = flags.iter().find(|spec| spec.flag == Some(flag)) else {
            return false; // The silent parser does not accept a request for help.
        };
        given.insert(flag);
        at += 1;
        if spec.kind == "flag" {
            if value.is_some() {
                return false;
            }
            continue;
        }
        if let Some(value) = value {
            if !valid_value(spec, name, value) {
                return false;
            }
            continue;
        }
        if kinds.as_bytes().get(at) != Some(&b'A') || !valid_value(spec, name, &words[at]) {
            return false;
        }
        at += 1;
        if spec.many && reg.list_mode(name, spec.name) == Some("extend") {
            while kinds.as_bytes().get(at) == Some(&b'A') {
                if !valid_value(spec, name, &words[at]) {
                    return false;
                }
                at += 1;
            }
        }
    }
    positionals.iter().all(|spec| !spec.required)
        && flags
            .iter()
            .all(|spec| !spec.required || spec.flag.is_some_and(|flag| given.contains(flag)))
        && groups_ok(reg, name, &given)
}

fn pattern(flags: &[&Spec<'_>], words: &[String]) -> String {
    let mut after_separator = false;
    words
        .iter()
        .map(|word| {
            if after_separator {
                return 'A';
            }
            if word == "--" {
                after_separator = true;
                return '-';
            }
            let name = word.split_once('=').map_or(word.as_str(), |(name, _)| name);
            if option_like(word)
                || option(
                    name,
                    flags.iter().filter_map(|spec| spec.flag).chain(["--help"]),
                )
                .is_some()
            {
                'O'
            } else {
                'A'
            }
        })
        .collect()
}

// argparse takes the longest prefix of positional specs that can read this
// part of argv. Argparse leaves empty trailing groups for the next pass
// when an option follows the matched words.
fn consume_positionals(
    kinds: &str,
    specs: &[&Spec<'_>],
    words: &[String],
) -> Option<(usize, usize)> {
    let shapes: Vec<_> = specs
        .iter()
        .map(|spec| match (spec.required, spec.many) {
            (true, false) => "(-*A-*)",
            (false, false) => "(-*A?-*)",
            (true, true) => "(-*A[A-]*)",
            (false, true) => "(-*[A-]*)",
        })
        .collect();
    for count in (1..=shapes.len()).rev() {
        let pattern = format!(r"\A{}", shapes[..count].concat());
        let regex = Regex::new(&pattern).ok()?;
        let Some(groups) = regex.captures(kinds) else {
            continue;
        };
        let end = groups.get(0)?.end();
        let mut count = count;
        if kinds.as_bytes().get(end) == Some(&b'O') {
            while count > 0 && groups.get(count)?.is_empty() {
                count -= 1;
            }
        }
        for (i, spec) in specs[..count].iter().enumerate() {
            let group = groups.get(i + 1)?;
            for at in group.range().filter(|&at| kinds.as_bytes()[at] != b'-') {
                if !valid_value(spec, "", &words[at]) {
                    return None;
                }
            }
        }
        return Some((end, count));
    }
    Some((0, 0))
}

fn groups_ok(reg: &Registry, name: &str, given: &BTreeSet<&str>) -> bool {
    let Some(groups) = reg.exclusive.get(name).and_then(Json::as_array) else {
        return true;
    };
    groups.iter().all(|group| {
        let Some(flags) = group.get("flags").and_then(Json::as_array) else {
            return false;
        };
        let chosen = flags
            .iter()
            .filter_map(Json::as_str)
            .filter(|flag| given.contains(flag))
            .count();
        chosen == 1 || (chosen == 0 && group.get("required") == Some(&Json::Bool(false)))
    })
}

pub(super) fn ascii_digits(text: &str) -> String {
    text.chars()
        .map(|ch| {
            if ch.is_ascii() || !is_decimal(ch) {
                return ch;
            }
            // Every Unicode decimal digit set runs from zero to nine in order.
            let mut start = ch as u32;
            while start
                .checked_sub(1)
                .and_then(char::from_u32)
                .is_some_and(is_decimal)
            {
                start -= 1;
            }
            char::from(b'0' + ((ch as u32 - start) % 10) as u8)
        })
        .collect()
}

fn valid_value(spec: &Spec<'_>, name: &str, value: &str) -> bool {
    if let Some(choices) = &spec.choices {
        return choices.contains(&value);
    }
    if spec.flag == Some("--days") && matches!(name, "telemetry.users" | "day.history") {
        let max = if name == "telemetry.users" { 365 } else { 120 };
        return !value.is_empty()
            && value.chars().all(is_decimal)
            && ascii_digits(value)
                .parse::<u32>()
                .is_ok_and(|days| (1..=max).contains(&days));
    }
    match spec.kind {
        "int" => {
            let value = ascii_digits(strip(value));
            value.bytes().filter(u8::is_ascii_digit).count() <= 4300 && INT.is_match(&value)
        }
        "number" => FLOAT.is_match(&ascii_digits(strip(value))),
        _ => true,
    }
}
