//! Stored values as Python reads them, and the JSON it prints from them.
use crate::py::py_string;
use careerbrew_vault::canon::Canon;

/// Python truthiness of a stored value.
pub fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(b) => *b,
        Canon::Int(n) => n.to_string() != "0",
        Canon::Float(f) => *f != 0.0,
        Canon::Str(s) | Canon::Date(s) | Canon::DateTime(s) => !s.is_empty(),
        Canon::List(items) => !items.is_empty(),
        Canon::Map(items) => !items.is_empty(),
    }
}

/// True when `pathlib.Path` prints `path` unchanged (copied from
/// `crate::routed`, which keeps it private).
pub fn plain_path(path: &str) -> bool {
    !(path.contains("//")
        || path.contains("/./")
        || path.starts_with("./")
        || path.ends_with("/.")
        || (path.len() > 1 && path.ends_with('/'))
        || path == ".")
}

/// `value or {}` as mapping pairs, or None for a truthy non-mapping.
pub fn pairs(value: Canon) -> Option<Vec<(Canon, Canon)>> {
    match value {
        Canon::Map(items) => Some(items),
        other if !truthy(&other) => Some(Vec::new()),
        _ => None,
    }
}

/// A dict lookup by text key (the maps hold each key once, as a dict does).
pub fn get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
    pairs.iter().find_map(|(k, v)| match k {
        Canon::Str(name) if name == key => Some(v),
        _ => None,
    })
}

/// `repr(float)` for a finite value Python prints without an exponent;
/// None for any other value.
pub fn float_repr(value: f64) -> Option<String> {
    if value == 0.0 {
        return Some(
            if value.is_sign_negative() {
                "-0.0"
            } else {
                "0.0"
            }
            .into(),
        );
    }
    if !(1e-4..1e16).contains(&value.abs()) {
        return None;
    }
    let text = format!("{value}");
    Some(if text.contains('.') {
        text
    } else {
        text + ".0"
    })
}

/// `str(value)` in an f-string, for the scalars whose text is certain.
pub fn py_text(value: &Canon) -> Option<String> {
    Some(match value {
        Canon::Null => "None".into(),
        Canon::Bool(true) => "True".into(),
        Canon::Bool(false) => "False".into(),
        Canon::Int(n) => n.to_string(),
        Canon::Float(f) => float_repr(*f)?,
        Canon::Str(s) | Canon::Date(s) => s.clone(),
        _ => return None,
    })
}

/// `str(d.get(key, default))`.
pub fn text_or(pairs: &[(Canon, Canon)], key: &str, default: &str) -> Option<String> {
    match get(pairs, key) {
        None => Some(default.to_owned()),
        Some(value) => py_text(value),
    }
}

/// Text Python casefolds the same way as ASCII lowercase.
pub fn ascii_fold(text: &str) -> Option<String> {
    text.is_ascii().then(|| text.to_ascii_lowercase())
}

/// True when no key repeats (Python's dict holds each key once).
pub fn unique(pairs: &[(Canon, Canon)]) -> bool {
    pairs
        .iter()
        .enumerate()
        .all(|(i, (key, _))| !pairs[..i].iter().any(|(have, _)| have == key))
}

/// `format(x, ".0%")` for a finite value in `0..1e9`: `x * 100` in binary,
/// then rounded half to even on its exact value, as Python formats it.
pub fn pct(x: f64) -> Option<String> {
    if !x.is_finite() || !(0.0..1e9).contains(&x) {
        return None;
    }
    let p = x * 100.0;
    let floor = p.floor();
    let rest = p - floor;
    let n = if rest > 0.5 || (rest == 0.5 && floor % 2.0 != 0.0) {
        floor + 1.0
    } else {
        floor
    };
    Some(format!("{}%", n as u64))
}

/// A stored score as a number: an int Python formats as a float, or a float.
pub fn score_of(value: &Canon) -> Option<(f64, J)> {
    match value {
        Canon::Int(n) => {
            let n: i64 = n.to_string().parse().ok()?;
            if !(0..1_000_000).contains(&n) {
                return None;
            }
            Some((n as f64, J::Int(n.to_string())))
        }
        Canon::Float(f) => {
            pct(*f)?;
            float_repr(*f)?;
            Some((*f, J::Float(*f)))
        }
        _ => None,
    }
}

/// True for printable ASCII: Python's `strip` and `casefold` then act as
/// trimming spaces and ASCII lowercase.
pub fn printable(text: &str) -> bool {
    text.bytes().all(|b| (b' '..=b'~').contains(&b))
}

/// `json.dumps(value, indent=2)` (insertion order, `ensure_ascii`).
pub enum J {
    Int(String),
    Float(f64),
    Str(String),
    Bool(bool),
    Null,
    List(Vec<J>),
    Map(Vec<(String, J)>),
}

pub fn j_write(value: &J, level: usize, out: &mut String) -> Option<()> {
    let pad = |level: usize| "  ".repeat(level);
    match value {
        J::Null => out.push_str("null"),
        J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        J::Int(n) => out.push_str(n),
        J::Float(f) => out.push_str(&float_repr(*f)?),
        J::Str(s) => py_string(s, out),
        J::List(items) if items.is_empty() => out.push_str("[]"),
        J::Map(items) if items.is_empty() => out.push_str("{}"),
        J::List(items) => {
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&pad(level + 1));
                j_write(item, level + 1, out)?;
            }
            out.push('\n');
            out.push_str(&pad(level));
            out.push(']');
        }
        J::Map(items) => {
            out.push_str("{\n");
            for (i, (key, item)) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&pad(level + 1));
                py_string(key, out);
                out.push_str(": ");
                j_write(item, level + 1, out)?;
            }
            out.push('\n');
            out.push_str(&pad(level));
            out.push('}');
        }
    }
    Some(())
}

/// Python `round(x, n)` on a float: the exact binary value, ties to even.
pub fn py_round(x: f64, n: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let text = format!("{:.1100}", x.abs());
    let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
    let mut digits: Vec<u8> = int.bytes().chain(frac.bytes().take(n)).collect();
    let next = frac.as_bytes().get(n).copied().unwrap_or(b'0');
    let rest_nonzero = frac.bytes().skip(n + 1).any(|b| b != b'0');
    let last_odd = digits.last().is_some_and(|d| (d - b'0') % 2 == 1);
    let up = next > b'5' || (next == b'5' && (rest_nonzero || last_odd));
    if up {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let split = digits.len() - n;
    let mut s = String::from_utf8(digits[..split].to_vec()).unwrap_or_default();
    if n > 0 {
        s.push('.');
        s.push_str(std::str::from_utf8(&digits[split..]).unwrap_or("0"));
    }
    let value: f64 = s.parse().unwrap_or(0.0);
    if x.is_sign_negative() {
        -value
    } else {
        value
    }
}
