//! Python's `json.loads(bytes)` for a small request body (rust-25).
//!
//! The same inputs pass and fail as in Python 3.12, with the same error text:
//! `json.detect_encoding` picks UTF-8 (a BOM is skipped), UTF-16 or UTF-32,
//! the bytes decode with `surrogatepass` (a lone surrogate passes), and the C
//! scanner reads `NaN`, `Infinity` and `-Infinity` too. An error is the
//! `str()` of the `UnicodeDecodeError` or `JSONDecodeError` Python raises.
//! The parser recurses once per nested array or object: callers give it
//! bodies of at most a few thousand bytes.

/// A decoded JSON value. Strings keep a lone surrogate as U+FFFD.
#[derive(Debug, PartialEq)]
pub enum PyJson {
    Null,
    Bool(bool),
    Int,
    Float(f64),
    Str(String),
    Array(Vec<PyJson>),
    /// The pairs in order; a repeated key keeps every pair (a dict keeps the last).
    Object(Vec<(String, PyJson)>),
}

impl PyJson {
    /// The value of `key` in an object, as `dict.get` sees it (the last pair wins).
    pub fn get(&self, key: &str) -> Option<&PyJson> {
        match self {
            Self::Object(pairs) => pairs.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Python `str(value)` when that text can be a lowercase word: a string,
    /// `nan` or `inf` (`-inf` for minus infinity). None for every other
    /// value: its text holds a digit, a bracket or a capital letter.
    pub fn word(&self) -> Option<String> {
        match self {
            Self::Str(text) => Some(text.clone()),
            Self::Float(f) if f.is_nan() => Some("nan".into()),
            Self::Float(f) if f.is_infinite() => Some(if *f > 0.0 { "inf" } else { "-inf" }.into()),
            _ => None,
        }
    }
}

/// `json.loads(raw)`; Err holds Python's exception text.
pub fn loads(raw: &[u8]) -> Result<PyJson, String> {
    let s = decode(raw)?;
    let start = skip_ws(&s, 0);
    match scan_once(&s, start) {
        Ok((value, end)) => {
            let end = skip_ws(&s, end);
            if end == s.len() {
                Ok(value)
            } else {
                Err(json_error(&s, "Extra data", end))
            }
        }
        Err(Stop::Value(pos)) => Err(json_error(&s, "Expecting value", pos)),
        Err(Stop::Error(message, pos)) => Err(json_error(&s, message, pos)),
    }
}

/// `JSONDecodeError.__str__`: `msg: line L column C (char P)`, counted in code points.
fn json_error(s: &[u32], message: &str, pos: usize) -> String {
    let before = &s[..pos.min(s.len())];
    let line = before.iter().filter(|&&c| c == u32::from(b'\n')).count() + 1;
    let column = match before.iter().rposition(|&c| c == u32::from(b'\n')) {
        Some(nl) => pos - nl,
        None => pos + 1,
    };
    format!("{message}: line {line} column {column} (char {pos})")
}

/// `UnicodeDecodeError.__str__` for bytes `start..end` of `raw`.
fn decode_error(codec: &str, raw: &[u8], start: usize, end: usize, reason: &str) -> String {
    if end - start == 1 {
        format!(
            "'{codec}' codec can't decode byte 0x{:02x} in position {start}: {reason}",
            raw[start]
        )
    } else {
        format!(
            "'{codec}' codec can't decode bytes in position {start}-{}: {reason}",
            end - 1
        )
    }
}

/// `raw.decode(json.detect_encoding(raw), "surrogatepass")` as code points.
fn decode(raw: &[u8]) -> Result<Vec<u32>, String> {
    if raw.starts_with(&[0, 0, 0xFE, 0xFF]) {
        return utf32(raw, 4, true);
    }
    if raw.starts_with(&[0xFF, 0xFE, 0, 0]) {
        return utf32(raw, 4, false);
    }
    if raw.starts_with(&[0xFE, 0xFF]) {
        return utf16(raw, 2, true);
    }
    if raw.starts_with(&[0xFF, 0xFE]) {
        return utf16(raw, 2, false);
    }
    if let Some(rest) = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        // `utf-8-sig` decodes the rest as `utf-8`: positions count from after the BOM.
        return utf8(rest);
    }
    if raw.len() >= 4 {
        if raw[0] == 0 {
            return if raw[1] != 0 {
                utf16(raw, 0, true)
            } else {
                utf32(raw, 0, true)
            };
        }
        if raw[1] == 0 {
            return if raw[2] != 0 || raw[3] != 0 {
                utf16(raw, 0, false)
            } else {
                utf32(raw, 0, false)
            };
        }
    } else if raw.len() == 2 {
        if raw[0] == 0 {
            return utf16(raw, 0, true);
        }
        if raw[1] == 0 {
            return utf16(raw, 0, false);
        }
    }
    utf8(raw)
}

fn utf8(raw: &[u8]) -> Result<Vec<u32>, String> {
    let mut out = Vec::with_capacity(raw.len());
    let mut at = 0;
    while at < raw.len() {
        match std::str::from_utf8(&raw[at..]) {
            Ok(text) => {
                out.extend(text.chars().map(u32::from));
                break;
            }
            Err(e) => {
                let good = at + e.valid_up_to();
                let text = std::str::from_utf8(&raw[at..good]).unwrap_or_default();
                out.extend(text.chars().map(u32::from));
                // `surrogatepass` takes an encoded surrogate: ED A0..BF 80..BF.
                if let &[0xED, b1 @ 0xA0..=0xBF, b2 @ 0x80..=0xBF, ..] = &raw[good..] {
                    out.push(0xD000 | (u32::from(b1 & 0x3F) << 6) | u32::from(b2 & 0x3F));
                    at = good + 3;
                    continue;
                }
                let (end, reason) = match e.error_len() {
                    None => (raw.len(), "unexpected end of data"),
                    Some(n) if matches!(raw[good], 0xC2..=0xF4) => {
                        (good + n, "invalid continuation byte")
                    }
                    Some(_) => (good + 1, "invalid start byte"),
                };
                return Err(decode_error("utf-8", raw, good, end, reason));
            }
        }
    }
    Ok(out)
}

/// UTF-16 from `skip` on; a lone surrogate passes as itself.
fn utf16(raw: &[u8], skip: usize, big: bool) -> Result<Vec<u32>, String> {
    let codec = if big { "utf-16-be" } else { "utf-16-le" };
    let body = &raw[skip..];
    let units = body
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| {
            u32::from(if big {
                u16::from_be_bytes(pair)
            } else {
                u16::from_le_bytes(pair)
            })
        })
        .collect::<Vec<_>>();
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        let unit = units[i];
        if (0xD800..0xDC00).contains(&unit)
            && units
                .get(i + 1)
                .is_some_and(|n| (0xDC00..0xE000).contains(n))
        {
            out.push(0x10000 + ((unit - 0xD800) << 10) + (units[i + 1] - 0xDC00));
            i += 2;
        } else {
            out.push(unit);
            i += 1;
        }
    }
    if body.len() % 2 == 1 {
        let at = raw.len() - 1;
        return Err(decode_error(codec, raw, at, raw.len(), "truncated data"));
    }
    Ok(out)
}

/// UTF-32 from `skip` on; a surrogate passes, a value past U+10FFFF fails.
fn utf32(raw: &[u8], skip: usize, big: bool) -> Result<Vec<u32>, String> {
    let codec = if big { "utf-32-be" } else { "utf-32-le" };
    let mut out = Vec::new();
    let mut at = skip;
    while at + 4 <= raw.len() {
        let p = [raw[at], raw[at + 1], raw[at + 2], raw[at + 3]];
        let ch = if big {
            u32::from_be_bytes(p)
        } else {
            u32::from_le_bytes(p)
        };
        if ch > 0x10FFFF {
            return Err(decode_error(
                codec,
                raw,
                at,
                at + 4,
                "code point not in range(0x110000)",
            ));
        }
        out.push(ch);
        at += 4;
    }
    if at < raw.len() {
        return Err(decode_error(codec, raw, at, raw.len(), "truncated data"));
    }
    Ok(out)
}

/// The scanner's two failures: `StopIteration(pos)` (no value starts there,
/// which the decoder reports as "Expecting value") and a named error.
enum Stop {
    Value(usize),
    Error(&'static str, usize),
}

type Scan<T> = Result<(T, usize), Stop>;

fn is_ws(c: u32) -> bool {
    matches!(c, 0x20 | 0x09 | 0x0A | 0x0D)
}

fn skip_ws(s: &[u32], mut idx: usize) -> usize {
    while idx < s.len() && is_ws(s[idx]) {
        idx += 1;
    }
    idx
}

fn at(s: &[u32], idx: usize) -> u32 {
    s.get(idx).copied().unwrap_or(u32::MAX)
}

fn is(s: &[u32], idx: usize, c: u8) -> bool {
    at(s, idx) == u32::from(c)
}

fn digit(c: u32) -> bool {
    (u32::from(b'0')..=u32::from(b'9')).contains(&c)
}

/// The literal `word` at `idx`, when the scanner's length check lets it match.
fn literal(s: &[u32], idx: usize, word: &str) -> bool {
    idx + word.len() - 1 < s.len()
        && word
            .bytes()
            .enumerate()
            .all(|(i, b)| s[idx + i] == u32::from(b))
}

/// `scan_once_unicode`.
fn scan_once(s: &[u32], idx: usize) -> Scan<PyJson> {
    if idx >= s.len() {
        return Err(Stop::Value(idx));
    }
    match char::from_u32(s[idx]).unwrap_or('\u{FFFD}') {
        '"' => scan_string(s, idx + 1).map(|(text, end)| (PyJson::Str(text), end)),
        '{' => parse_object(s, idx + 1),
        '[' => parse_array(s, idx + 1),
        'n' if literal(s, idx, "null") => Ok((PyJson::Null, idx + 4)),
        't' if literal(s, idx, "true") => Ok((PyJson::Bool(true), idx + 4)),
        'f' if literal(s, idx, "false") => Ok((PyJson::Bool(false), idx + 5)),
        'N' if literal(s, idx, "NaN") => Ok((PyJson::Float(f64::NAN), idx + 3)),
        'I' if literal(s, idx, "Infinity") => Ok((PyJson::Float(f64::INFINITY), idx + 8)),
        '-' if literal(s, idx, "-Infinity") => Ok((PyJson::Float(f64::NEG_INFINITY), idx + 9)),
        _ => match_number(s, idx),
    }
}

/// `_match_number_unicode`, with its bounds checks as they are.
fn match_number(s: &[u32], start: usize) -> Scan<PyJson> {
    let end_idx = s.len() - 1;
    let mut idx = start;
    let mut is_float = false;
    if is(s, idx, b'-') {
        idx += 1;
        if idx > end_idx {
            return Err(Stop::Value(start));
        }
    }
    if (u32::from(b'1')..=u32::from(b'9')).contains(&s[idx]) {
        idx += 1;
        while idx <= end_idx && digit(s[idx]) {
            idx += 1;
        }
    } else if is(s, idx, b'0') {
        idx += 1;
    } else {
        return Err(Stop::Value(start));
    }
    if idx < end_idx && is(s, idx, b'.') && digit(s[idx + 1]) {
        is_float = true;
        idx += 2;
        while idx <= end_idx && digit(s[idx]) {
            idx += 1;
        }
    }
    if idx < end_idx && (is(s, idx, b'e') || is(s, idx, b'E')) {
        let e_start = idx;
        idx += 1;
        if idx < end_idx && (is(s, idx, b'-') || is(s, idx, b'+')) {
            idx += 1;
        }
        while idx <= end_idx && digit(s[idx]) {
            idx += 1;
        }
        if digit(s[idx - 1]) {
            is_float = true;
        } else {
            idx = e_start;
        }
    }
    if !is_float {
        return Ok((PyJson::Int, idx));
    }
    let text = s[start..idx]
        .iter()
        .filter_map(|&c| char::from_u32(c))
        .collect::<String>();
    Ok((PyJson::Float(text.parse().unwrap_or(f64::NAN)), idx))
}

fn hex(c: u32) -> Option<u32> {
    char::from_u32(c).and_then(|c| c.to_digit(16))
}

/// Four hex digits from `from`. A bad digit fails at `from - 1`, the `u`
/// before the digits (Python's `end - 5`).
fn hex4(s: &[u32], from: usize) -> Result<u32, Stop> {
    let mut value = 0;
    for &c in &s[from..from + 4] {
        match hex(c) {
            Some(d) => value = (value << 4) | d,
            None => return Err(Stop::Error("Invalid \\uXXXX escape", from - 1)),
        }
    }
    Ok(value)
}

/// `scanstring_unicode` (strict): the text after the opening quote at `end - 1`.
fn scan_string(s: &[u32], mut end: usize) -> Scan<String> {
    let begin = end - 1;
    let len = s.len();
    let mut out: Vec<u32> = Vec::new();
    loop {
        let mut next = end;
        let mut c = 0;
        while next < len {
            c = s[next];
            if c == u32::from(b'"') || c == u32::from(b'\\') {
                break;
            }
            if c <= 0x1F {
                return Err(Stop::Error("Invalid control character at", next));
            }
            next += 1;
        }
        if c != u32::from(b'"') && c != u32::from(b'\\') {
            return Err(Stop::Error("Unterminated string starting at", begin));
        }
        out.extend_from_slice(&s[end..next]);
        next += 1;
        if c == u32::from(b'"') {
            end = next;
            break;
        }
        if next == len {
            return Err(Stop::Error("Unterminated string starting at", begin));
        }
        let escape = s[next];
        let ch = if escape != u32::from(b'u') {
            end = next + 1;
            match char::from_u32(escape).unwrap_or('\0') {
                '"' => u32::from(b'"'),
                '\\' => u32::from(b'\\'),
                '/' => u32::from(b'/'),
                'b' => 0x08,
                'f' => 0x0C,
                'n' => 0x0A,
                'r' => 0x0D,
                't' => 0x09,
                _ => return Err(Stop::Error("Invalid \\escape", end - 2)),
            }
        } else {
            next += 1;
            end = next + 4;
            if end >= len {
                return Err(Stop::Error("Invalid \\uXXXX escape", next - 1));
            }
            let mut ch = hex4(s, next)?;
            if (0xD800..0xDC00).contains(&ch)
                && end + 6 < len
                && is(s, end, b'\\')
                && is(s, end + 1, b'u')
            {
                let low = hex4(s, end + 2)?;
                if (0xDC00..0xE000).contains(&low) {
                    ch = 0x10000 + ((ch - 0xD800) << 10) + (low - 0xDC00);
                    end += 6;
                }
            }
            ch
        };
        out.push(ch);
    }
    let text = out
        .iter()
        .map(|&c| char::from_u32(c).unwrap_or('\u{FFFD}'))
        .collect();
    Ok((text, end))
}

/// `_parse_object_unicode`: the members after the `{` before `idx`.
fn parse_object(s: &[u32], idx: usize) -> Scan<PyJson> {
    let mut pairs = Vec::new();
    let mut idx = skip_ws(s, idx);
    if !is(s, idx, b'}') {
        loop {
            if !is(s, idx, b'"') {
                return Err(Stop::Error(
                    "Expecting property name enclosed in double quotes",
                    idx,
                ));
            }
            let (key, next) = scan_string(s, idx + 1)?;
            idx = skip_ws(s, next);
            if !is(s, idx, b':') {
                return Err(Stop::Error("Expecting ':' delimiter", idx));
            }
            idx = skip_ws(s, idx + 1);
            let (value, next) = scan_once(s, idx)?;
            pairs.push((key, value));
            idx = skip_ws(s, next);
            if is(s, idx, b'}') {
                break;
            }
            if !is(s, idx, b',') {
                return Err(Stop::Error("Expecting ',' delimiter", idx));
            }
            idx = skip_ws(s, idx + 1);
        }
    }
    Ok((PyJson::Object(pairs), idx + 1))
}

/// `_parse_array_unicode`: the items after the `[` before `idx`.
fn parse_array(s: &[u32], idx: usize) -> Scan<PyJson> {
    let mut items = Vec::new();
    let mut idx = skip_ws(s, idx);
    if !is(s, idx, b']') {
        loop {
            let (value, next) = scan_once(s, idx)?;
            items.push(value);
            idx = skip_ws(s, next);
            if is(s, idx, b']') {
                break;
            }
            if !is(s, idx, b',') {
                return Err(Stop::Error("Expecting ',' delimiter", idx));
            }
            idx = skip_ws(s, idx + 1);
        }
    }
    Ok((PyJson::Array(items), idx + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    /// What `server.Handler._open_tab` does with the body: the view, or the error.
    fn view(raw: &[u8]) -> String {
        let raw = if raw.is_empty() {
            b"{}".as_slice()
        } else {
            raw
        };
        match loads(raw) {
            Err(message) => format!("ERR bad request: {message}")
                .chars()
                .take(300 + 4)
                .collect(),
            Ok(body) => {
                let word = body.get("view").and_then(PyJson::word).unwrap_or_default();
                let ok = (1..=20).contains(&word.chars().count())
                    && word.chars().all(|c| c.is_ascii_lowercase());
                format!("VIEW {}", if ok { word.as_str() } else { "today" })
            }
        }
    }

    /// Python 3.12.16 truth table: `hex | answer` lines from
    /// `json.loads(raw or b"{}")` and the `_open_tab` view rule.
    const TRUTH: &str = include_str!("../../../tests/fixtures/web/pyjson-truth.txt");

    #[test]
    fn every_body_gets_the_answer_python_gives() {
        let mut checked = 0;
        for row in TRUTH
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let (input, expected) = row.split_once(" | ").expect("a truth row");
            assert_eq!(view(&unhex(input)), expected, "input {input}");
            checked += 1;
        }
        assert!(checked >= 60, "only {checked} truth rows");
    }

    #[test]
    fn a_planted_wrong_answer_fails_the_comparison() {
        // The control: an answer one character off is not Python's.
        assert_ne!(view(b"{\"view\": \"week\"}"), "VIEW weeks");
        assert_ne!(
            view(b"not json"),
            "ERR bad request: Expecting value: line 1 column 2 (char 0)"
        );
    }
}
