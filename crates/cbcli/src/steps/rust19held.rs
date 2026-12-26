//! Saved levels.fyi text with lone surrogates (#2562). Python holds them in a
//! `str` and a Rust string cannot. Here a lone surrogate is U+E000 and then
//! U+0100 plus its offset from U+D800, and a real character from U+E000 up is
//! U+E001 and then itself. Held strings sort and compare as Python's do.
//! `written` and `printed` give the characters back.

use careerbrew_career::py;
use careerbrew_vault::{canon::Canon, json_yaml::json_read, transfer::Context};

const LONE: char = '\u{e000}';
const REAL: char = '\u{e001}';
/// Stands for a lone surrogate in a line while the sensitive terms are removed.
const HOLE: char = '\u{fdd0}';

pub(super) fn encode(text: &str) -> String {
    let mut held = String::with_capacity(text.len());
    for c in text.chars() {
        if c >= LONE {
            held.push(REAL);
        }
        held.push(c);
    }
    held
}

pub(super) fn encode_value(value: &Canon) -> Canon {
    match value {
        Canon::Str(text) => Canon::Str(encode(text)),
        Canon::List(list) => Canon::List(list.iter().map(encode_value).collect()),
        Canon::Map(map) => Canon::Map(
            map.iter()
                .map(|(key, item)| (encode_value(key), encode_value(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

enum Unit {
    Char(char),
    Lone(u32),
}

fn units(held: &str) -> impl Iterator<Item = Unit> + '_ {
    let mut chars = held.chars();
    std::iter::from_fn(move || {
        Some(match chars.next()? {
            LONE => Unit::Lone(0xd800 + u32::from(chars.next()?).checked_sub(0x100)?),
            REAL => Unit::Char(chars.next()?),
            c => Unit::Char(c),
        })
    })
}

fn plain(held: &str, hole: char) -> String {
    units(held)
        .map(|unit| match unit {
            Unit::Char(c) => c,
            Unit::Lone(_) => hole,
        })
        .collect()
}

/// The text with U+FFFD for each lone surrogate, for a slug.
pub(super) fn decoded(held: &str) -> String {
    plain(held, '\u{fffd}')
}

/// Python's `repr` of a held string.
pub(super) fn repr(held: &str) -> String {
    let has = |quote| units(held).any(|unit| matches!(unit, Unit::Char(c) if c == quote));
    let quote = if has('\'') && !has('"') { '"' } else { '\'' };
    let mut out = String::from(quote);
    for unit in units(held) {
        match unit {
            Unit::Lone(code) => out.push_str(&format!("\\u{code:04x}")),
            Unit::Char(c) if c == quote => {
                out.push('\\');
                out.push(c);
            }
            Unit::Char(c @ ('\'' | '"')) => out.push(c),
            Unit::Char(c) => {
                let one = py::repr(&c.to_string());
                out.push_str(one.get(1..one.len() - 1).unwrap_or_default());
            }
        }
    }
    out.push(quote);
    out
}

/// What `say` prints for a held line, or the message of the error Python's
/// `print` raises for a lone surrogate that is left in it.
pub(super) fn printed(line: &str, terms: &[String]) -> Result<String, String> {
    let said = super::say_text(&plain(line, HOLE), terms);
    let lone = units(line).find_map(|unit| match unit {
        Unit::Lone(code) => Some(code),
        Unit::Char(_) => None,
    });
    let (Some(code), Some(at)) = (lone, said.chars().position(|c| c == HOLE)) else {
        return Ok(said);
    };
    let run = said.chars().skip(at).take_while(|c| *c == HOLE).count();
    let what = if run == 1 {
        format!("character '\\u{code:04x}' in position {at}")
    } else {
        format!("characters in position {at}-{}", at + run - 1)
    };
    Err(format!(
        "'utf-8' codec can't encode {what}: surrogates not allowed"
    ))
}

/// The code of the `\uXXXX` escape that starts `text`.
fn escape(text: &str) -> Option<u32> {
    let hex = text.strip_prefix("\\u")?.get(..4)?;
    u32::from_str_radix(hex, 16).ok()
}

/// JSON text with each string held, and true when it has a lone surrogate.
fn held_text(text: &str) -> Option<(String, bool)> {
    let mut held = String::with_capacity(text.len());
    let (mut quoted, mut lone) = (false, false);
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        let mut taken = next.len_utf8();
        if quoted && next == '\\' {
            let code = escape(rest);
            let pair = matches!(code, Some(0xd800..=0xdbff))
                && matches!(rest.get(6..).and_then(escape), Some(0xdc00..=0xdfff));
            match code {
                _ if pair => {
                    taken = 12;
                    held.push(REAL);
                    held.push_str(rest.get(..taken)?);
                }
                Some(code @ 0xd800..=0xdfff) => {
                    lone = true;
                    taken = 6;
                    held.push(LONE);
                    held.push(char::from_u32(0x100 + code - 0xd800)?);
                }
                code => {
                    if code.is_some_and(|code| code >= 0xe000) {
                        held.push(REAL);
                    }
                    taken += rest.get(1..)?.chars().next()?.len_utf8();
                    held.push_str(rest.get(..taken)?);
                }
            }
        } else {
            if quoted && next >= LONE {
                held.push(REAL);
            }
            quoted ^= next == '"';
            held.push(next);
        }
        rest = rest.get(taken..)?;
    }
    Some((held, lone))
}

/// JSON as Python reads it, and true when its strings are held: a lone
/// surrogate is no error there.
pub(super) fn json(text: &str) -> serde_json::Result<(serde_json::Value, bool)> {
    let error = match serde_json::from_str(text) {
        Ok(value) => return Ok((value, false)),
        Err(error) => error,
    };
    match held_text(text) {
        Some((held, true)) => serde_json::from_str(&held).map(|value| (value, true)),
        _ => Err(error),
    }
}

/// The text of a held string, with each lone surrogate as its `\uXXXX`
/// escape, so that JSON inside it can be read.
pub(super) fn raw(held: &str) -> String {
    units(held)
        .map(|unit| match unit {
            Unit::Char(c) => c.to_string(),
            Unit::Lone(code) => format!("\\u{code:04x}"),
        })
        .collect()
}

/// A saved file with a lone surrogate, held. None for every other file and for
/// one that `json_read` still refuses.
pub(super) fn file(vault: &Context, path: &std::path::Path) -> Option<Canon> {
    let text = vault.store().read_text(path, None, false).ok()??;
    let (held, lone) = held_text(&text)?;
    json_read(&held).ok().filter(|_| lone)
}

/// JSON written from held values, as Python writes the characters.
pub(super) fn written(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    let mut rest = json;
    while let Some(at) = rest.find('\\') {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        rest = from;
        let lone = rest.strip_prefix("\\ue000").and_then(|tail| {
            let code = escape(tail)?.checked_sub(0x100)?;
            Some((code, tail.get(6..)?))
        });
        let taken = if let Some((code, tail)) = lone {
            out.push_str(&format!("\\u{:04x}", 0xd800 + code));
            rest = tail;
            0
        } else if let Some(tail) = rest.strip_prefix("\\ue001") {
            // The escape of the real character stays as it is.
            rest = tail;
            6
        } else {
            2
        };
        let (escaped, tail) = rest.split_at(taken.min(rest.len()));
        out.push_str(escaped);
        rest = tail;
    }
    out.push_str(rest);
    out
}
