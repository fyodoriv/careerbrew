//! Readers for the rest of `work project import` (rust-29n, #452): the JSON
//! values Python reads in file order (`json.loads` keeps each object's key
//! order, and a repeated key keeps its first place and its last value), the
//! text `str()` gives a JSON value (`repr` of a float, a list or a dict),
//! the case letters whose `str.lower()` Python 3.12 (Unicode 15.0) and
//! Rust's `to_lowercase` write the same way, and universal newlines.
//!
//! Each reader returns None where Python may read the input another way;
//! the caller then refuses (exit 64) and Python runs it.

/// One JSON value, with objects in file order. A number keeps its text.
#[derive(Clone)]
pub(super) enum Json {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

/// `json.loads(text)` in file order, for text `serde_json` already read
/// (so the syntax is valid). None for anything this reader cannot follow.
pub(super) fn parse(text: &str) -> Option<Json> {
    let mut p = Parser {
        b: text.as_bytes(),
        at: 0,
    };
    let value = p.value(0)?;
    p.ws();
    (p.at == p.b.len()).then_some(value)
}

struct Parser<'a> {
    b: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self
            .b
            .get(self.at)
            .is_some_and(|c| matches!(c, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.at += 1;
        }
    }

    fn eat(&mut self, c: u8) -> Option<()> {
        self.ws();
        (self.b.get(self.at) == Some(&c)).then(|| self.at += 1)
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > 200 {
            return None;
        }
        self.ws();
        match *self.b.get(self.at)? {
            b'{' => {
                self.at += 1;
                let mut pairs: Vec<(String, Json)> = Vec::new();
                if self.eat(b'}').is_some() {
                    return Some(Json::Obj(pairs));
                }
                loop {
                    self.ws();
                    let key = self.string()?;
                    self.eat(b':')?;
                    let value = self.value(depth + 1)?;
                    // A dict keeps a repeated key's first place, last value.
                    match pairs.iter_mut().find(|(k, _)| *k == key) {
                        Some(slot) => slot.1 = value,
                        None => pairs.push((key, value)),
                    }
                    if self.eat(b',').is_some() {
                        continue;
                    }
                    self.eat(b'}')?;
                    return Some(Json::Obj(pairs));
                }
            }
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                if self.eat(b']').is_some() {
                    return Some(Json::Arr(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    if self.eat(b',').is_some() {
                        continue;
                    }
                    self.eat(b']')?;
                    return Some(Json::Arr(items));
                }
            }
            b'"' => self.string().map(Json::Str),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'n' => self.word("null", Json::Null),
            _ => {
                let start = self.at;
                while self.b.get(self.at).is_some_and(|c| {
                    c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.' | b'e' | b'E')
                }) {
                    self.at += 1;
                }
                let num = std::str::from_utf8(&self.b[start..self.at]).ok()?;
                // `json.loads` raises ValueError past 4300 integer digits.
                if !num.contains(['.', 'e', 'E']) && num.len() > 4300 {
                    return None;
                }
                (!num.is_empty()).then(|| Json::Num(num.to_owned()))
            }
        }
    }

    fn word(&mut self, word: &str, value: Json) -> Option<Json> {
        let end = self.at + word.len();
        (self.b.get(self.at..end)? == word.as_bytes()).then(|| {
            self.at = end;
            value
        })
    }

    fn hex4(&mut self) -> Option<u32> {
        let digits = std::str::from_utf8(self.b.get(self.at..self.at + 4)?).ok()?;
        self.at += 4;
        u32::from_str_radix(digits, 16).ok()
    }

    fn string(&mut self) -> Option<String> {
        if self.b.get(self.at) != Some(&b'"') {
            return None;
        }
        self.at += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = *self.b.get(self.at)?;
            self.at += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.b.get(self.at)?;
                    self.at += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let hi = self.hex4()?;
                            if (0xD800..0xDC00).contains(&hi) {
                                // Only a whole pair: a lone half refuses.
                                if self.b.get(self.at..self.at + 2)? != b"\\u" {
                                    return None;
                                }
                                self.at += 2;
                                let lo = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return None;
                                }
                                char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00))?
                            } else {
                                char::from_u32(hi)?
                            }
                        }
                        _ => return None,
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                c => out.push(c),
            }
        }
    }
}

/// Python's `str(value)` of a JSON value; None where it could differ.
pub(super) fn py_str(value: &Json) -> Option<String> {
    match value {
        Json::Str(s) => Some(s.clone()),
        other => py_repr(other),
    }
}

/// Python's `repr(value)` of a JSON value; None where it could differ
/// (non-ASCII text, whose `isprintable()` this port does not hold, and an
/// integer longer than Python's 4300-digit limit).
pub(super) fn py_repr(value: &Json) -> Option<String> {
    Some(match value {
        Json::Null => "None".to_owned(),
        Json::Bool(true) => "True".to_owned(),
        Json::Bool(false) => "False".to_owned(),
        Json::Num(text) => py_number(text)?,
        Json::Str(s) => py_str_repr(s)?,
        Json::Arr(items) => {
            let parts: Vec<String> = items.iter().map(py_repr).collect::<Option<_>>()?;
            format!("[{}]", parts.join(", "))
        }
        Json::Obj(pairs) => {
            let mut parts = Vec::new();
            for (key, value) in pairs {
                parts.push(format!("{}: {}", py_str_repr(key)?, py_repr(value)?));
            }
            format!("{{{}}}", parts.join(", "))
        }
    })
}

/// `repr(text)` for ASCII text; None for any other character.
fn py_str_repr(text: &str) -> Option<String> {
    if !text.is_ascii() {
        return None;
    }
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if c < ' ' || c == '\x7f' => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(quote);
    Some(out)
}

/// `str()` of the number `json.loads` makes from a JSON number token: an
/// `int` for a token with no fraction or exponent, else a `float`.
fn py_number(text: &str) -> Option<String> {
    if text.contains(['.', 'e', 'E']) {
        let value: f64 = text.parse().ok()?;
        return Some(py_float(value));
    }
    let digits = text.trim_start_matches('-');
    if digits.is_empty() || digits.len() > 4300 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if digits.bytes().all(|b| b == b'0') {
        return Some("0".to_owned());
    }
    Some(text.to_owned())
}

/// `repr(value)` of a float: the shortest digits that read back, fixed
/// notation for a decimal point position in (-4, 16], else `1e+16` form.
pub(super) fn py_float(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.to_owned();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value == 0.0 {
        return format!("{sign}0.0");
    }
    let sci = format!("{:e}", value.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i64 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let n = digits.len() as i64;
    let decpt = exp + 1;
    let body = if -4 < decpt && decpt <= 16 {
        if decpt <= 0 {
            format!("0.{}{digits}", "0".repeat((-decpt) as usize))
        } else if decpt >= n {
            format!("{digits}{}.0", "0".repeat((decpt - n) as usize))
        } else {
            format!(
                "{}.{}",
                &digits[..decpt as usize],
                &digits[decpt as usize..]
            )
        }
    } else {
        let rest = &digits[1..];
        let mant = if rest.is_empty() {
            digits[..1].to_owned()
        } else {
            format!("{}.{rest}", &digits[..1])
        };
        let e = decpt - 1;
        format!("{mant}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
    };
    format!("{sign}{body}")
}

/// True when Python 3.12's `str.lower()` and Rust's `to_lowercase` write
/// this character the same way: ASCII, below U+0530, a character with no
/// lowercase form, or a cased letter in a script whose case pairs were all
/// set by Unicode 14.0 (Armenian, Georgian, Cherokee, Latin and Greek
/// Extended, letterlike forms and Roman numerals, circled letters,
/// Glagolitic, Coptic, Cyrillic Extended-B, fullwidth Latin, Deseret,
/// Osage, Vithkuqi, Old Hungarian, Warang Citi, Medefaidrin and Adlam).
/// Blocks that gained case pairs after Unicode 15.0 (Cyrillic Extended-C,
/// Latin Extended-D, Garay) stay with Python.
pub(super) fn lower_same(c: char) -> bool {
    const STABLE: [(u32, u32); 17] = [
        (0x0530, 0x058F),
        (0x10A0, 0x10FF),
        (0x13A0, 0x13FF),
        (0x1C90, 0x1CBF),
        (0x1E00, 0x1EFF),
        (0x1F00, 0x1FFF),
        (0x2100, 0x218F),
        (0x24B6, 0x24E9),
        (0x2C00, 0x2CFF),
        (0xA640, 0xA69F),
        (0xFF21, 0xFF3A),
        (0x10400, 0x1044F),
        (0x104B0, 0x104FF),
        (0x10570, 0x105BF),
        (0x10C80, 0x10CFF),
        (0x118A0, 0x118FF),
        (0x16E40, 0x16E9F),
    ];
    let code = c as u32;
    c.is_ascii()
        || code < 0x530
        || c.to_lowercase().eq([c])
        || STABLE.iter().any(|(lo, hi)| (*lo..=*hi).contains(&code))
        || (0x1E900..=0x1E95F).contains(&code)
}

/// Python's universal newlines on a text read: `\r\n` and `\r` become `\n`.
pub(super) fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// `path.suffix.lower() == ".json"` for the file's name.
pub(super) fn json_suffix(name: &str) -> Option<bool> {
    let Some(at) = name.rfind('.') else {
        return Some(false);
    };
    if at == 0 || at + 1 >= name.len() {
        return Some(false);
    }
    let suffix = &name[at..];
    if !suffix.chars().all(lower_same) {
        return None;
    }
    Some(suffix.to_lowercase() == ".json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_print_as_python_repr() {
        for (value, want) in [
            (1.0, "1.0"),
            (1.5, "1.5"),
            (-0.0, "-0.0"),
            (1e16, "1e+16"),
            (1e15, "1000000000000000.0"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (123.456, "123.456"),
            (1.5e300, "1.5e+300"),
            (0.1 + 0.2, "0.30000000000000004"),
            (f64::INFINITY, "inf"),
        ] {
            assert_eq!(py_float(value), want);
        }
    }

    #[test]
    fn values_print_as_python_str() {
        let v = parse(r#"{"b": [1, 2.50, null, true], "a": "it's", "b": {"x": "q\"'"}}"#).unwrap();
        assert_eq!(py_str(&v).unwrap(), r#"{'b': {'x': 'q"\''}, 'a': "it's"}"#);
        assert_eq!(py_str(&Json::Num("-0".into())).unwrap(), "0");
        assert_eq!(py_str(&Json::Num("1E2".into())).unwrap(), "100.0");
    }
}
