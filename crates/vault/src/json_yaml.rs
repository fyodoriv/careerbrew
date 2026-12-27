//! Vector set `json-yaml`: what `store.py` does with JSON and YAML text.
//!
//! Ops (each vector names one):
//! - `json-read`: text to value, as `json.loads` (`store.read_json`);
//! - `json-write`: value to the exact text `store._json_text` writes
//!   (`indent=2`, sorted keys, `ensure_ascii`, `default=str`);
//! - `yaml-read`: old data text to value, as `yaml.load` with the safe
//!   loader (`store.read_yaml`): YAML 1.1 plain scalars, so `yes` is a bool
//!   and `2026-11-18` is a date;
//! - `yaml-roundtrip`: value to YAML text and back to a value, each side with
//!   its own writer and reader (`store.write_yaml`, then `store.read_yaml`).
//!
//! The parser and the emitter are `yaml-rust2`. This file only maps their
//! events to values with the YAML 1.1 rules PyYAML's safe loader uses.
use crate::canon::{insert, Canon};
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use yaml_rust2::parser::{Event, MarkedEventReceiver, Parser};
use yaml_rust2::scanner::{Marker, TScalarStyle};
use yaml_rust2::yaml::{Hash, Yaml};
use yaml_rust2::YamlEmitter;

pub fn run(op: &str, input: &Value) -> Result<Value, String> {
    match op {
        "json-read" => Ok(json_read(text(input)?)?.to_json()),
        "json-write" => Ok(Value::String(json_write(&Canon::from_json(input)?)?)),
        "yaml-read" => Ok(yaml_read(text(input)?)?.to_json()),
        "yaml-roundtrip" => {
            let written = yaml_write(&Canon::from_json(input)?)?;
            Ok(yaml_read(&written)?.to_json())
        }
        _ => Err("unknown op".into()),
    }
}

fn text(input: &Value) -> Result<&str, String> {
    input.as_str().ok_or_else(|| "input is not text".to_owned())
}

// ---- JSON ----

struct JsonCanon(Canon);

impl<'de> Deserialize<'de> for JsonCanon {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(JsonVisitor).map(JsonCanon)
    }
}

struct JsonVisitor;

impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Canon;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON value")
    }
    fn visit_unit<E>(self) -> Result<Canon, E> {
        Ok(Canon::Null)
    }
    fn visit_bool<E>(self, v: bool) -> Result<Canon, E> {
        Ok(Canon::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Canon, E> {
        Ok(Canon::Int(v.into()))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Canon, E> {
        Ok(Canon::Int(v.into()))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Canon, E> {
        Ok(Canon::Float(v))
    }
    fn visit_str<E>(self, v: &str) -> Result<Canon, E> {
        Ok(Canon::Str(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<Canon, E> {
        Ok(Canon::Str(v))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Canon, A::Error> {
        let mut items = Vec::new();
        while let Some(JsonCanon(item)) = seq.next_element()? {
            items.push(item);
        }
        Ok(Canon::List(items))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Canon, A::Error> {
        let mut pairs = Vec::new();
        while let Some(key) = map.next_key::<String>()? {
            // Keep every map as user data here. Serde's private arbitrary
            // precision number map is indistinguishable from a one-field
            // ordinary object at this layer, so json_read resolves it with
            // contextual evidence from a second typed parse.
            let JsonCanon(value) = map.next_value()?;
            insert(&mut pairs, Canon::Str(key), value);
        }
        Ok(Canon::Map(pairs))
    }
}

fn is_private_number_marker(value: &Canon) -> bool {
    match value {
        Canon::Map(pairs) if pairs.len() == 1 => matches!(
            &pairs[0],
            (Canon::Str(key), Canon::Str(_)) if key == "$serde_json::private::Number"
        ),
        _ => false,
    }
}

/// Syntax-only JSON context used to distinguish a number token from an
/// ordinary object. It carries no strings except object keys and number text;
/// Serde remains the value parser and validator.
enum JsonContext {
    Number(String),
    Array(Vec<JsonContext>),
    Object(Vec<(String, JsonContext)>),
    Scalar,
}

struct JsonContextParser<'a> {
    bytes: &'a [u8],
    at: usize,
}

/// Replace only Python's three nonfinite number tokens outside strings.
/// Serde still validates every other token and the complete sanitized JSON.
fn sanitize_nonfinite(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    let mut quoted = false;
    let mut escaped = false;
    while at < bytes.len() {
        let byte = bytes[at];
        if quoted {
            out.push(byte);
            at += 1;
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
            continue;
        }
        if byte == b'"' {
            quoted = true;
            out.push(byte);
            at += 1;
            continue;
        }
        let rest = &bytes[at..];
        if rest.starts_with(b"NaN") {
            out.extend_from_slice(b"null");
            at += 3;
        } else if rest.starts_with(b"-Infinity") {
            out.extend_from_slice(b"null");
            at += 9;
        } else if rest.starts_with(b"Infinity") {
            out.extend_from_slice(b"null");
            at += 8;
        } else {
            out.push(byte);
            at += 1;
        }
    }
    String::from_utf8(out).expect("UTF-8 input and ASCII replacements stay UTF-8")
}

impl<'a> JsonContextParser<'a> {
    fn parse(text: &'a str) -> Result<JsonContext, String> {
        let mut parser = Self {
            bytes: text.as_bytes(),
            at: 0,
        };
        let value = parser.value()?;
        parser.space();
        if parser.at != parser.bytes.len() {
            return Err("invalid JSON context".into());
        }
        Ok(value)
    }

    fn space(&mut self) {
        while self
            .bytes
            .get(self.at)
            .is_some_and(|byte| matches!(byte, b' ' | b'\n' | b'\r' | b'\t'))
        {
            self.at += 1;
        }
    }

    fn value(&mut self) -> Result<JsonContext, String> {
        self.space();
        if let Some(value) = self.nonfinite() {
            return Ok(value);
        }
        match self.bytes.get(self.at).copied() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => {
                self.string()?;
                Ok(JsonContext::Scalar)
            }
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b't' | b'f' | b'n') => {
                self.at += 1;
                while self.bytes.get(self.at).is_some_and(u8::is_ascii_alphabetic) {
                    self.at += 1;
                }
                Ok(JsonContext::Scalar)
            }
            _ => Err("invalid JSON context value".into()),
        }
    }

    fn nonfinite(&mut self) -> Option<JsonContext> {
        for token in ["NaN", "-Infinity", "Infinity"] {
            if self.bytes[self.at..].starts_with(token.as_bytes()) {
                self.at += token.len();
                return Some(JsonContext::Number(token.into()));
            }
        }
        None
    }

    fn string(&mut self) -> Result<String, String> {
        let start = self.at;
        if self.bytes.get(self.at) != Some(&b'"') {
            return Err("JSON context key is not a string".into());
        }
        self.at += 1;
        let mut escaped = false;
        loop {
            let Some(byte) = self.bytes.get(self.at).copied() else {
                return Err("unclosed JSON context string".into());
            };
            self.at += 1;
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                break;
            }
        }
        serde_json::from_str(&String::from_utf8_lossy(&self.bytes[start..self.at]))
            .map_err(|_| "invalid JSON context string".to_owned())
    }

    fn number(&mut self) -> Result<JsonContext, String> {
        let start = self.at;
        self.at += 1;
        while self.bytes.get(self.at).is_some_and(|byte| {
            byte.is_ascii_digit() || matches!(byte, b'.' | b'e' | b'E' | b'+' | b'-')
        }) {
            self.at += 1;
        }
        let number = String::from_utf8_lossy(&self.bytes[start..self.at]).into_owned();
        Ok(JsonContext::Number(number))
    }

    fn array(&mut self) -> Result<JsonContext, String> {
        self.at += 1;
        self.space();
        let mut items = Vec::new();
        if self.bytes.get(self.at) == Some(&b']') {
            self.at += 1;
            return Ok(JsonContext::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.space();
            match self.bytes.get(self.at) {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(JsonContext::Array(items));
                }
                _ => return Err("invalid JSON context array".into()),
            }
        }
    }

    fn object(&mut self) -> Result<JsonContext, String> {
        self.at += 1;
        self.space();
        let mut items = Vec::new();
        if self.bytes.get(self.at) == Some(&b'}') {
            self.at += 1;
            return Ok(JsonContext::Object(items));
        }
        loop {
            self.space();
            let key = self.string()?;
            self.space();
            if self.bytes.get(self.at) != Some(&b':') {
                return Err("invalid JSON context object".into());
            }
            self.at += 1;
            let value = self.value()?;
            items.push((key, value));
            self.space();
            match self.bytes.get(self.at) {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(JsonContext::Object(items));
                }
                _ => return Err("invalid JSON context object".into()),
            }
        }
    }
}

/// Resolve Serde's private number map only where the original syntax has a
/// number token. A valid object with that user key always stays a map.
fn reconcile_json_numbers(value: &mut Canon, actual: &JsonContext) -> Result<(), String> {
    if let JsonContext::Number(number) = actual {
        match number.as_str() {
            "NaN" => {
                *value = Canon::Float(f64::NAN);
                return Ok(());
            }
            "Infinity" => {
                *value = Canon::Float(f64::INFINITY);
                return Ok(());
            }
            "-Infinity" => {
                *value = Canon::Float(f64::NEG_INFINITY);
                return Ok(());
            }
            _ => {}
        }
        if is_private_number_marker(value) {
            *value = if number.contains(['.', 'e', 'E']) {
                Canon::Float(number.parse().map_err(|_| "invalid JSON number")?)
            } else {
                Canon::Int(number.parse().map_err(|_| "invalid JSON integer")?)
            };
        }
        return Ok(());
    }
    match (value, actual) {
        (Canon::List(items), JsonContext::Array(actual)) => {
            for (item, actual) in items.iter_mut().zip(actual) {
                reconcile_json_numbers(item, actual)?;
            }
        }
        (Canon::Map(items), JsonContext::Object(actual)) => {
            for (key, value) in items {
                let Canon::Str(key) = key else {
                    return Err("JSON map key is not text".into());
                };
                // Python's repeated-key rule is last value, first position.
                let actual = actual
                    .iter()
                    .rev()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| value)
                    .ok_or("JSON map value is missing")?;
                reconcile_json_numbers(value, actual)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn json_read(text: &str) -> Result<Canon, String> {
    let sanitized = sanitize_nonfinite(text);
    let JsonCanon(mut value) =
        serde_json::from_str::<JsonCanon>(&sanitized).map_err(|_| "invalid JSON".to_owned())?;
    let actual = JsonContextParser::parse(text)?;
    reconcile_json_numbers(&mut value, &actual)?;
    Ok(value)
}

/// Read only the plugin map when unrelated fields exceed the JSON depth limit.
/// Never use this projection to rewrite the lock.
pub fn plugin_map(text: &str) -> Option<serde_json::Value> {
    #[derive(serde::Deserialize)]
    struct Lock {
        plugins: serde_json::Map<String, serde_json::Value>,
    }
    if !text.trim_start().starts_with('{') {
        return None;
    }
    let lock: Lock = serde_json::from_str(text).ok()?;
    Some(serde_json::json!({"plugins": lock.plugins}))
}

/// Read the two lists used by notify.load without descending into unrelated
/// extension fields that can exceed the general JSON reader's nesting limit.
pub fn notification_lists(text: &str) -> Option<serde_json::Value> {
    #[derive(serde::Deserialize)]
    struct Lists {
        #[serde(default)]
        items: Vec<serde_json::Value>,
        #[serde(default)]
        popups: Vec<serde_json::Value>,
    }
    let lists: Lists = serde_json::from_str(text).ok()?;
    Some(serde_json::json!({"items":lists.items,"popups":lists.popups}))
}

/// True when `text` has the grammar `json.loads` reads, whatever its values
/// are. `json_read` can still refuse it: a lone surrogate or a huge number.
pub fn is_python_json(text: &str) -> bool {
    // A skipped value is checked for its grammar only.
    serde_json::from_str::<serde::de::IgnoredAny>(&sanitize_nonfinite(text)).is_ok()
}

/// Python's `ensure_ascii` over one already quoted JSON string.
fn json_string(text: &str) -> Result<String, String> {
    let quoted = serde_json::to_string(text).map_err(|_| "cannot write JSON".to_owned())?;
    let mut out = String::with_capacity(quoted.len());
    for ch in quoted.chars() {
        if ch == '\x7f' || !ch.is_ascii() {
            let mut units = [0u16; 2];
            for unit in ch.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

pub(crate) type FloatWriter = fn(f64) -> Result<String, String>;

/// Python `json.dumps`'s float spelling, shared by event JSON and digest keys.
/// A finite float has the same spelling as Python's `repr`.
pub fn python_json_float(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value == f64::INFINITY {
        return "Infinity".into();
    }
    if value == f64::NEG_INFINITY {
        return "-Infinity".into();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value == 0.0 {
        return format!("{sign}0.0");
    }

    // Serde/Ryu supplies the shortest round-tripping digits. Re-layout those
    // digits with Python repr's fixed/scientific thresholds and exponent pad.
    let text = serde_json::Number::from_f64(value)
        .expect("finite floats have a JSON number")
        .to_string();
    let unsigned = text.strip_prefix('-').unwrap_or(&text);
    let exponent_at = unsigned.find(['e', 'E']);
    let (mantissa, exponent) = match exponent_at {
        Some(index) => (
            &unsigned[..index],
            unsigned[index + 1..]
                .parse::<i32>()
                .expect("Serde float exponents are integers"),
        ),
        None => (unsigned, 0),
    };
    let point = mantissa.find('.').unwrap_or(mantissa.len());
    let raw = mantissa.replace('.', "");
    let leading = raw.bytes().take_while(|byte| *byte == b'0').count();
    let digits = raw[leading..].trim_end_matches('0');
    let decimal_exponent = point as i32 + exponent - leading as i32 - 1;

    if !(-4..16).contains(&decimal_exponent) {
        let mut out = String::from(sign);
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        let exponent_sign = if decimal_exponent < 0 { '-' } else { '+' };
        out.push_str(&format!("e{exponent_sign}{:02}", decimal_exponent.abs()));
        return out;
    }

    let mut out = String::from(sign);
    if decimal_exponent < 0 {
        out.push_str("0.");
        out.push_str(&"0".repeat((-decimal_exponent - 1) as usize));
        out.push_str(digits);
        return out;
    }
    let integer_digits = (decimal_exponent + 1) as usize;
    if digits.len() <= integer_digits {
        out.push_str(digits);
        out.push_str(&"0".repeat(integer_digits - digits.len()));
        out.push_str(".0");
    } else {
        out.push_str(&digits[..integer_digits]);
        out.push('.');
        out.push_str(&digits[integer_digits..]);
    }
    out
}

fn python_json_float_result(value: f64) -> Result<String, String> {
    Ok(python_json_float(value))
}

fn storage_json_float(value: f64) -> Result<String, String> {
    Ok(python_json_float(value))
}

#[derive(Clone, Copy)]
enum JsonLayout {
    Indented,
    SingleLine,
    Packed,
}

fn write_json_value(
    value: &Canon,
    out: &mut String,
    level: usize,
    layout: JsonLayout,
    float: FloatWriter,
) -> Result<(), String> {
    let pretty = matches!(layout, JsonLayout::Indented);
    let packed = matches!(layout, JsonLayout::Packed);
    match value {
        Canon::Null => out.push_str("null"),
        Canon::Bool(v) => out.push_str(if *v { "true" } else { "false" }),
        Canon::Int(v) => out.push_str(&v.to_string()),
        Canon::Float(v) => out.push_str(&float(*v)?),
        Canon::Str(v) | Canon::Date(v) => out.push_str(&json_string(v)?),
        // `default=str` writes a datetime with a space, not a `T`.
        Canon::DateTime(v) => out.push_str(&json_string(&v.replacen('T', " ", 1))?),
        Canon::List(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return Ok(());
            }
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    out.push_str(&" ".repeat(level + 2));
                } else if !packed && index > 0 {
                    out.push(' ');
                }
                write_json_value(item, out, level + 2, layout, float)?;
            }
            if pretty {
                out.push('\n');
                out.push_str(&" ".repeat(level));
            }
            out.push(']');
        }
        Canon::Map(pairs) => {
            let mut sorted = std::collections::BTreeMap::<&str, &Canon>::new();
            for (key, value) in pairs {
                let Canon::Str(key) = key else {
                    return Err("only text keys are supported".into());
                };
                sorted.insert(key, value);
            }
            if sorted.is_empty() {
                out.push_str("{}");
                return Ok(());
            }
            out.push('{');
            for (index, (key, value)) in sorted.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    out.push_str(&" ".repeat(level + 2));
                } else if !packed && index > 0 {
                    out.push(' ');
                }
                out.push_str(&json_string(key)?);
                out.push_str(if packed { ":" } else { ": " });
                write_json_value(value, out, level + 2, layout, float)?;
            }
            if pretty {
                out.push('\n');
                out.push_str(&" ".repeat(level));
            }
            out.push('}');
        }
    }
    Ok(())
}

/// `json.dumps(data, indent=2, sort_keys=True, default=str)` with arbitrary
/// size integers. Map order is sorted without Serde's `preserve_order`.
pub fn json_write(value: &Canon) -> Result<String, String> {
    let mut out = String::new();
    write_json_value(value, &mut out, 0, JsonLayout::Indented, storage_json_float)?;
    Ok(out)
}

/// One compact value with Python's `json.dumps(..., sort_keys=True,
/// default=str)` spelling, including nonfinite floats. Storage JSON, event
/// JSON and digest keys share this Python float contract.
pub fn json_compact_python(value: &Canon) -> Result<String, String> {
    let mut out = String::new();
    write_json_value(
        value,
        &mut out,
        0,
        JsonLayout::SingleLine,
        python_json_float_result,
    )?;
    Ok(out)
}

/// Python's sorted JSON with separators=(",", ":") for live source identities.
pub fn json_packed_python(value: &Canon) -> Result<String, String> {
    let mut out = String::new();
    write_json_value(
        value,
        &mut out,
        0,
        JsonLayout::Packed,
        python_json_float_result,
    )?;
    Ok(out)
}

/// Source line for the public structure-only parse diagnostic.
pub fn json_error_line(text: &str) -> Option<usize> {
    serde_json::from_str::<Value>(&sanitize_nonfinite(text))
        .err()
        .map(|error| error.line())
}

/// One JSONL row: `json.dumps(row, sort_keys=True, default=str)`.
pub fn json_line(value: &Canon) -> Result<String, String> {
    json_line_with_float(value, storage_json_float)
}

/// Event IO supplies Python's float spelling without changing storage JSON.
pub(crate) fn json_line_with_float(value: &Canon, float: FloatWriter) -> Result<String, String> {
    let mut out = String::new();
    write_json_value(value, &mut out, 0, JsonLayout::SingleLine, float)?;
    out.push('\n');
    Ok(out)
}

// ---- YAML read ----

enum Frame {
    Seq(usize, Vec<Canon>),
    Map(usize, Vec<(Canon, Canon)>, Option<Canon>),
}

type SetDisplay = fn(&[(Canon, Canon)]) -> Option<String>;

/// Only the planner's read-only projection of tasks[].due may turn a
/// tagged value into text. A normal read (especially before a save) must
/// never lose its YAML type.
fn in_due(stack: &[Frame]) -> bool {
    matches!(stack, [Frame::Map(_, _, Some(Canon::Str(tasks))), Frame::Seq(..),
        Frame::Map(_, _, Some(Canon::Str(due))), ..] if tasks == "tasks" && due == "due")
}

fn binary_due(text: &str) -> Result<Canon, String> {
    // PyYAML calls decodebytes on ASCII input. Like the token decoder it
    // ignores stray characters and unused padding bits. Its alphabet
    // excludes the URL-safe alternatives.
    if !text.is_ascii() {
        return Err("non-ASCII binary due date".into());
    }
    let bytes = crate::python_token_bytes(text.replace(['-', '_'], "").as_bytes())
        .map_err(|_| "invalid binary due date".to_owned())?;
    if bytes.is_empty() {
        return Ok(Canon::Null);
    }
    let quote = if bytes.contains(&b'\'') && !bytes.contains(&b'"') {
        '"'
    } else {
        '\''
    };
    let mut out = format!("b{quote}");
    for byte in bytes {
        match byte {
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b' '..=b'~' => {
                let ch = char::from(byte);
                if ch == quote || ch == '\\' {
                    out.push('\\');
                }
                out.push(ch);
            }
            _ => out.push_str(&format!("\\x{byte:02x}")),
        }
    }
    out.push(quote);
    Ok(Canon::Str(out))
}

/// A Python dict keeps the first key and the last value. Compare an
/// integral float exactly, without rounding a large integer to f64.
fn same_key(a: &Canon, b: &Canon) -> bool {
    let integer = |key: &Canon| match key {
        Canon::Bool(v) => Some(u8::from(*v).to_string()),
        Canon::Int(v) => Some(v.to_string()),
        Canon::Float(v) if *v == 0.0 => Some("0".into()),
        Canon::Float(v) if v.fract() == 0.0 => Some(format!("{v:.0}")),
        _ => None,
    };
    a == b
        || match (a, b) {
            (Canon::DateTime(a), Canon::DateTime(b)) => crate::clock::aware_at(a)
                .zip(crate::clock::aware_at(b))
                .is_some_and(|(x, y)| x == y),
            (Canon::Float(x), Canon::Float(y)) => x.is_nan() && y.is_nan(),
            _ => integer(a).is_some_and(|n| integer(b) == Some(n)),
        }
}

#[derive(Default)]
struct Builder {
    display_set: Option<SetDisplay>,
    due_set: bool,
    diagnostic: bool,
    stack: Vec<Frame>,
    anchors: HashMap<usize, Canon>,
    docs: Vec<Canon>,
    error: Option<String>,
    strict_documents: bool,
    editing_settings: bool,
    settings_allow_float: bool,
    line: usize,
}

impl Builder {
    fn fail(&mut self, reason: &str) {
        self.error.get_or_insert_with(|| {
            if self.strict_documents {
                format!("line {}: {reason}", self.line)
            } else {
                reason.to_owned()
            }
        });
    }

    fn node(&mut self, anchor: usize, value: Canon) {
        if self.strict_documents || self.editing_settings {
            if let Some(Frame::Map(_, pairs, None)) = self.stack.last() {
                if !matches!(value, Canon::Str(_)) {
                    self.fail("expected a text key");
                    return;
                }
                if pairs.iter().any(|(k, _)| k == &value) {
                    self.fail("found duplicate key");
                    return;
                }
            }
        }
        if anchor > 0 {
            self.anchors.insert(anchor, value.clone());
        }
        let collection = matches!(value, Canon::List(_) | Canon::Map(_));
        let mut bad_key = false;
        let due = self.display_set.is_some() && in_due(&self.stack);
        match self.stack.last_mut() {
            None => self.docs.push(value),
            Some(Frame::Seq(_, items)) => items.push(value),
            Some(Frame::Map(_, pairs, key)) => match key.take() {
                None => {
                    bad_key = collection;
                    *key = Some(value);
                }
                Some(k) if due => {
                    if let Some(pair) = pairs.iter_mut().find(|(key, _)| same_key(key, &k)) {
                        pair.1 = value;
                    } else {
                        pairs.push((k, value));
                    }
                }
                Some(k) => insert(pairs, k, value),
            },
        }
        if bad_key {
            self.fail("a list or a map as a key is not supported");
        }
    }
}

impl MarkedEventReceiver for Builder {
    fn on_event(&mut self, event: Event, mark: Marker) {
        self.line = mark.line();
        if self.error.is_some() {
            return;
        }
        // A settings rewrite cannot preserve object identity or explicit tags.
        if self.editing_settings {
            match &event {
                Event::Scalar(_, _, anchor, tag)
                | Event::SequenceStart(anchor, tag)
                | Event::MappingStart(anchor, tag)
                    if *anchor != 0 || tag.is_some() =>
                {
                    self.fail("anchored or tagged setting");
                    return;
                }
                Event::Alias(_) => {
                    self.fail("aliased setting");
                    return;
                }
                _ => {}
            }
        }
        match event {
            Event::DocumentStart if self.strict_documents => self.anchors.clear(),
            Event::Scalar(text, TScalarStyle::Plain, _, None)
                if self.strict_documents && text == "<<" =>
            {
                // Strict documents allow only text keys. Reserve Null for an
                // unquoted merge, keeping a quoted "<<" a normal text key.
                if let Some(Frame::Map(_, pairs, key @ None)) = self.stack.last_mut() {
                    if pairs.iter().any(|(k, _)| *k == Canon::Null) {
                        self.fail("found duplicate key");
                    } else {
                        *key = Some(Canon::Null);
                    }
                } else {
                    self.fail("invalid merge key");
                }
            }
            Event::Scalar(text, style, anchor, tag) => {
                let value = match (tag, style) {
                    (Some(tag), _)
                        if matches!(tag.handle.as_str(), "!!" | "tag:yaml.org,2002:")
                            && tag.suffix == "str" =>
                    {
                        Ok(Canon::Str(text))
                    }
                    (Some(tag), _)
                        if self.display_set.is_some()
                            && self.stack.len() == 3
                            && in_due(&self.stack)
                            && matches!(tag.handle.as_str(), "!!" | "tag:yaml.org,2002:")
                            && tag.suffix == "binary" =>
                    {
                        binary_due(&text)
                    }
                    (Some(tag), _) if self.diagnostic && tag.suffix == "binary" => {
                        Ok(Canon::List(vec![Canon::Null]))
                    }
                    (Some(_), _) => Err("tags other than !!str are not supported".to_owned()),
                    (None, TScalarStyle::Plain) if self.editing_settings => {
                        resolve_setting(&text, self.settings_allow_float)
                    }
                    (None, TScalarStyle::Plain) if self.diagnostic => {
                        Ok(resolve(&text).unwrap_or(Canon::Str(text)))
                    }
                    (None, TScalarStyle::Plain) => resolve(&text),
                    (None, _) => Ok(Canon::Str(text)),
                };
                match value {
                    Ok(value) => self.node(anchor, value),
                    Err(reason) => self.fail(&reason),
                }
            }
            Event::SequenceStart(anchor, None) => self.stack.push(Frame::Seq(anchor, Vec::new())),
            Event::MappingStart(anchor, None) => {
                self.stack.push(Frame::Map(anchor, Vec::new(), None))
            }
            Event::MappingStart(anchor, Some(tag))
                if self.display_set.is_some()
                    && self.stack.len() == 3
                    && in_due(&self.stack)
                    && matches!(tag.handle.as_str(), "!!" | "tag:yaml.org,2002:")
                    && tag.suffix == "set" =>
            {
                self.due_set = true;
                self.stack.push(Frame::Map(anchor, Vec::new(), None))
            }
            Event::MappingStart(anchor, Some(tag)) if self.diagnostic && tag.suffix == "set" => {
                self.stack
                    .push(Frame::Map(anchor, vec![(Canon::Null, Canon::Null)], None))
            }
            Event::SequenceStart(_, Some(_)) | Event::MappingStart(_, Some(_)) => {
                self.fail("tagged collections are not supported")
            }
            Event::SequenceEnd => match self.stack.pop() {
                Some(Frame::Seq(anchor, items)) => self.node(anchor, Canon::List(items)),
                _ => self.fail("unbalanced sequence"),
            },
            Event::MappingEnd => match self.stack.pop() {
                Some(Frame::Map(anchor, pairs, None)) if self.due_set && self.stack.len() == 3 => {
                    self.due_set = false;
                    if pairs.is_empty() {
                        self.node(anchor, Canon::Null);
                    } else if let Some(text) = self.display_set.and_then(|show| show(&pairs)) {
                        self.node(anchor, Canon::Str(text));
                    } else {
                        self.fail("invalid due set");
                    }
                }
                Some(Frame::Map(anchor, pairs, None)) if self.strict_documents => {
                    match merge_fields(pairs) {
                        Some(fields) => self.node(anchor, Canon::Map(fields)),
                        None => self.fail("invalid merge source"),
                    }
                }
                Some(Frame::Map(anchor, pairs, None)) => self.node(anchor, Canon::Map(pairs)),
                _ => self.fail("unbalanced mapping"),
            },
            Event::Alias(id) => match self.anchors.get(&id).cloned() {
                Some(value) => self.node(0, value),
                None => self.fail("unknown alias"),
            },
            _ => {}
        }
    }
}

// Explicit keys override merged defaults, and earlier maps in a merge
// sequence take precedence over later maps.
fn merge_fields(mut pairs: Vec<(Canon, Canon)>) -> Option<Vec<(Canon, Canon)>> {
    let Some(i) = pairs.iter().position(|(key, _)| *key == Canon::Null) else {
        return Some(pairs);
    };
    let sources = match pairs.remove(i).1 {
        m @ Canon::Map(_) => vec![m],
        Canon::List(items) => items,
        _ => return None,
    };
    let mut out = vec![];
    for source in sources.into_iter().rev().chain([Canon::Map(pairs)]) {
        let Canon::Map(entries) = source else {
            return None;
        };
        for (k, v) in entries {
            insert(&mut out, k, v);
        }
    }
    Some(out)
}

/// PyYAML drops one byte-order mark at the start of a text; `yaml-rust2`
/// would keep it as part of the first key.
fn unmarked(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// A byte-order mark after the first one. PyYAML skips a mark at the start of
/// any line and then mostly fails on the indentation. `yaml-rust2` keeps it as
/// part of the key, so that key is lost.
pub fn stray_mark(text: &str) -> bool {
    unmarked(text).contains('\u{feff}')
}

/// Multi-document eval input with unique text keys. The single-document
/// store reader below retains its existing duplicate and merge rules.
pub fn strict_documents(text: &str) -> Result<Vec<Canon>, String> {
    let mut builder = Builder {
        strict_documents: true,
        ..Default::default()
    };
    Parser::new_from_str(unmarked(text))
        .load(&mut builder, true)
        .map_err(|e| format!("line {}: invalid YAML", e.marker().line()))?;
    match builder.error {
        Some(e) => Err(e),
        None => Ok(builder.docs),
    }
}

/// How many keys of the top mapping are the scalar `name`, before any merge.
pub fn top_key_count(text: &str, name: &str) -> usize {
    struct Count<'a> {
        name: &'a str,
        depth: usize,
        key_next: bool,
        found: usize,
    }
    impl MarkedEventReceiver for Count<'_> {
        fn on_event(&mut self, event: Event, _: Marker) {
            match event {
                Event::MappingStart(..) | Event::SequenceStart(..) => self.depth += 1,
                Event::MappingEnd | Event::SequenceEnd => {
                    self.depth = self.depth.saturating_sub(1);
                    if self.depth == 1 {
                        self.key_next = !self.key_next;
                    }
                }
                Event::Scalar(text, ..) if self.depth == 1 => {
                    self.found += usize::from(self.key_next && text == self.name);
                    self.key_next = !self.key_next;
                }
                Event::Alias(_) if self.depth == 1 => self.key_next = !self.key_next,
                _ => {}
            }
        }
    }
    let mut count = Count {
        name,
        depth: 0,
        key_next: true,
        found: 0,
    };
    let parsed = Parser::new_from_str(unmarked(text)).load(&mut count, true);
    parsed.map_or(0, |()| count.found)
}

/// `yaml.load(text, Loader=SafeLoader)`: no document is None, more than one
/// is an error.
pub fn yaml_read(text: &str) -> Result<Canon, String> {
    single_document(text, false, false, None)
}

/// Read-only task view. Never write this projection back to storage.
pub fn planner_yaml(text: &str, display_set: SetDisplay) -> Result<Canon, String> {
    single_document(text, false, false, Some(display_set))
}

/// For schema diagnostics only. Keep invalid dates as text and represent
/// binary and set tags as nonempty collections so even empty tags stay
/// distinct from JSON [] and {}. Never plan from or save this tree.
pub fn diagnostic_yaml(text: &str) -> Option<Canon> {
    let mut builder = Builder {
        diagnostic: true,
        ..Builder::default()
    };
    Parser::new_from_str(unmarked(text))
        .load(&mut builder, true)
        .ok()?;
    if builder.error.is_some() || builder.docs.len() != 1 {
        return None;
    }
    builder.docs.pop()
}

/// True when a hand-written `text` means `value` to PyYAML too: the strict
/// edit parser reads it to the same value. Flow style and comments pass.
/// Duplicate keys, anchors, tags and doubtful scalars do not. PyYAML's reader
/// refuses raw control characters and its two loaders differ on a tab, so a
/// text with either is not plain.
pub fn plain_document(text: &str, value: &Canon) -> bool {
    !text.chars().any(unreadable)
        && settings_for_edit_with_decimals(text).is_ok_and(|strict| strict == *value)
}

/// Check the text before a settings rewrite. Reads keep the regular YAML rules.
/// The PyYAML reader decides. Its C loader, which reads settings, takes a tab
/// after a value as a space, so those tabs are cut before it looks.
pub(crate) fn settings_rewrite_format(text: &str) -> Result<(), String> {
    let cut: String = text
        .split_inclusive('\n')
        .map(|part| {
            let line = part
                .strip_suffix("\r\n")
                .or_else(|| part.strip_suffix('\n'))
                .unwrap_or(part);
            match line.trim_end_matches([' ', '\t']) {
                "" => part.to_owned(),
                body => format!("{body}{}", &part[line.len()..]),
            }
        })
        .collect();
    if crate::pyyaml_read::read(&cut).is_ok() {
        return Ok(());
    }
    // Name the line and the repair. Any other broken text is for the parser
    // that reads the file next.
    for (index, part) in unmarked(text).split_inclusive('\n').enumerate() {
        let line = part
            .strip_suffix("\r\n")
            .or_else(|| part.strip_suffix('\n'))
            .unwrap_or(part);
        let body =
            line.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '?' | ':'));
        let repair = if line.contains('\r') {
            "has a carriage return without a line feed, so use LF or CRLF line endings."
        } else if line[..line.len() - body.len()].contains('\t') {
            "has a tab in its indentation, so replace the tab with spaces."
        } else if line.chars().any(|c| c != '\t' && unreadable(c)) {
            "has a raw control character, so remove it or use a YAML escape."
        } else {
            continue;
        };
        return Err(format!("settings.yaml line {} {repair}", index + 1));
    }
    Ok(())
}

/// Restrict edits to values that round-trip through PyYAML. Inspect the
/// parser events so quotes and comments may contain YAML punctuation.
pub fn settings_for_edit(text: &str) -> Result<Canon, String> {
    settings_document(text, false)
}

/// Settings rewrites that can preserve finite decimal values.
pub fn settings_for_edit_with_decimals(text: &str) -> Result<Canon, String> {
    settings_document(text, true)
}

fn settings_document(text: &str, allow_float: bool) -> Result<Canon, String> {
    // PyYAML skips an initial BOM and treats the extra separators as
    // line breaks. The event parser can instead swallow a key in a comment.
    if text.contains(['\r', '\u{85}', '\u{2028}', '\u{2029}', '\u{feff}']) {
        return Err("ambiguous separator or byte order mark in settings".into());
    }
    single_document(text, true, allow_float, None)
}

/// A tab, or a character outside what PyYAML's reader takes. The line breaks
/// `\n` and `\r` pass here; the separator check below looks at them.
fn unreadable(c: char) -> bool {
    !matches!(c, '\n' | '\r' | ' '..='~' | '\u{85}' | '\u{a0}'..='\u{fffd}' | '\u{10000}'..)
}

fn single_document(
    text: &str,
    editing_settings: bool,
    settings_allow_float: bool,
    display_set: Option<SetDisplay>,
) -> Result<Canon, String> {
    // With two marks, what PyYAML does depends on its loader and on the shape
    // of the text: it can stop, read the mark into the first key, or read the
    // file well. So no answer is safe to give here.
    if unmarked(text).starts_with('\u{feff}') {
        return Err("two byte order marks at the start".into());
    }
    let mut builder = Builder {
        editing_settings,
        settings_allow_float,
        display_set,
        ..Builder::default()
    };
    Parser::new_from_str(unmarked(text))
        .load(&mut builder, true)
        .map_err(|_| "invalid YAML".to_owned())?;
    if let Some(reason) = builder.error {
        return Err(reason);
    }
    match builder.docs.len() {
        0 => Ok(Canon::Null),
        1 => Ok(builder.docs.remove(0)),
        _ => Err("more than one document".into()),
    }
}

/// PyYAML-style line-only parse information; parser details never reach the
/// structure-only output.
pub fn yaml_error_line(text: &str) -> Option<usize> {
    let mut builder = Builder::default();
    Parser::new_from_str(unmarked(text))
        .load(&mut builder, true)
        .err()
        .map(|error| error.marker().line())
}

fn resolve_setting(text: &str, allow_float: bool) -> Result<Canon, String> {
    match resolve(text)? {
        Canon::Float(value) if allow_float && value.is_finite() => Ok(Canon::Float(value)),
        Canon::Float(_) | Canon::Date(_) | Canon::DateTime(_) => {
            Err("ambiguous settings scalar".into())
        }
        Canon::Int(n) if n.to_string() != text => Err("nondecimal settings integer".into()),
        value => Ok(value),
    }
}

/// PyYAML's implicit resolvers for a plain scalar, in its order: bool,
/// float, int, merge, null, timestamp, value; anything else is text.
pub(crate) fn resolve(s: &str) -> Result<Canon, String> {
    const BOOLS: &[&str] = &[
        "yes", "Yes", "YES", "no", "No", "NO", "true", "True", "TRUE", "false", "False", "FALSE",
        "on", "On", "ON", "off", "Off", "OFF",
    ];
    if BOOLS.contains(&s) {
        let lower = s.to_ascii_lowercase();
        return Ok(Canon::Bool(matches!(lower.as_str(), "yes" | "true" | "on")));
    }
    let b = s.as_bytes();
    if is_float(b) {
        return float(s).map(Canon::Float);
    }
    if is_int(b) {
        return int(s).map(Canon::Int);
    }
    if s == "<<" {
        return Err("merge keys are not supported".into());
    }
    if matches!(s, "~" | "null" | "Null" | "NULL" | "") {
        return Ok(Canon::Null);
    }
    if let Some(stamp) = timestamp(b) {
        return stamp;
    }
    if s == "=" {
        return Err("the value tag has no safe constructor".into());
    }
    Ok(Canon::Str(s.to_owned()))
}

fn sign(b: &[u8], i: usize) -> usize {
    if matches!(b.get(i), Some(b'-' | b'+')) {
        i + 1
    } else {
        i
    }
}

fn digit(b: &[u8], i: usize) -> bool {
    b.get(i).is_some_and(u8::is_ascii_digit)
}

/// `[0-9_]*` and friends: the end of a run of bytes that pass `ok`.
fn run_of(b: &[u8], mut i: usize, ok: impl Fn(u8) -> bool) -> usize {
    while b.get(i).is_some_and(|c| ok(*c)) {
        i += 1;
    }
    i
}

fn digits_us(b: &[u8], i: usize) -> usize {
    run_of(b, i, |c| c.is_ascii_digit() || c == b'_')
}

/// An optional `[eE][-+][0-9]+`.
fn exponent(b: &[u8], i: usize) -> usize {
    if matches!(b.get(i), Some(b'e' | b'E'))
        && matches!(b.get(i + 1), Some(b'-' | b'+'))
        && digit(b, i + 2)
    {
        run_of(b, i + 2, |c| c.is_ascii_digit())
    } else {
        i
    }
}

/// One or more `:[0-5]?[0-9]`; None when there is none.
fn sexagesimal(b: &[u8], mut i: usize) -> Option<usize> {
    let start = i;
    while b.get(i) == Some(&b':') {
        if matches!(b.get(i + 1), Some(b'0'..=b'5')) && digit(b, i + 2) {
            i += 3;
        } else if digit(b, i + 1) {
            i += 2;
        } else {
            return None;
        }
    }
    (i > start).then_some(i)
}

pub(crate) fn is_float(b: &[u8]) -> bool {
    let n = b.len();
    // [-+]?[0-9][0-9_]*\.[0-9_]*(?:[eE][-+][0-9]+)?
    let i = sign(b, 0);
    if digit(b, i) {
        let j = digits_us(b, i + 1);
        if b.get(j) == Some(&b'.') && exponent(b, digits_us(b, j + 1)) == n {
            return true;
        }
        // [-+]?[0-9][0-9_]*(?::[0-5]?[0-9])+\.[0-9_]*
        if let Some(k) = sexagesimal(b, j) {
            if b.get(k) == Some(&b'.') && digits_us(b, k + 1) == n {
                return true;
            }
        }
    }
    // \.[0-9][0-9_]*(?:[eE][-+][0-9]+)?
    if b.first() == Some(&b'.') && digit(b, 1) && exponent(b, digits_us(b, 2)) == n {
        return true;
    }
    // [-+]?\.(?:inf|Inf|INF) and \.(?:nan|NaN|NAN)
    matches!(&b[sign(b, 0)..], b".inf" | b".Inf" | b".INF")
        || matches!(b, b".nan" | b".NaN" | b".NAN")
}

/// `construct_yaml_float`.
pub(crate) fn float(s: &str) -> Result<f64, String> {
    let mut value = s.replace('_', "").to_ascii_lowercase();
    let mut sign = 1.0;
    if value.starts_with('-') {
        sign = -1.0;
    }
    if value.starts_with(['-', '+']) {
        value.remove(0);
    }
    if value == ".inf" {
        return Ok(sign * f64::INFINITY);
    }
    if value == ".nan" {
        return Ok(f64::NAN);
    }
    let parse = |part: &str| part.parse::<f64>().map_err(|_| "bad float".to_owned());
    if value.contains(':') {
        let (mut base, mut total) = (1.0, 0.0);
        for part in value.split(':').rev() {
            total += parse(part)? * base;
            base *= 60.0;
        }
        return Ok(sign * total);
    }
    Ok(sign * parse(&value)?)
}

pub(crate) fn is_int(b: &[u8]) -> bool {
    let n = b.len();
    let i = sign(b, 0);
    let rest = &b[i..];
    // [-+]?0b[0-1_]+ and [-+]?0x[0-9a-fA-F_]+
    if let Some(bits) = rest.strip_prefix(b"0b") {
        return !bits.is_empty() && bits.iter().all(|c| matches!(c, b'0' | b'1' | b'_'));
    }
    if let Some(hex) = rest.strip_prefix(b"0x") {
        return !hex.is_empty() && hex.iter().all(|c| c.is_ascii_hexdigit() || *c == b'_');
    }
    // [-+]?0[0-7_]+ and [-+]?0
    if rest.first() == Some(&b'0') {
        return rest.len() == 1 || rest[1..].iter().all(|c| matches!(c, b'0'..=b'7' | b'_'));
    }
    // [-+]?[1-9][0-9_]* and [-+]?[1-9][0-9_]*(?::[0-5]?[0-9])+
    if matches!(rest.first(), Some(b'1'..=b'9')) {
        let j = digits_us(b, i + 1);
        return j == n || sexagesimal(b, j) == Some(n);
    }
    false
}

/// `construct_yaml_int`, including Python's arbitrary-size integers.
pub(crate) fn int(s: &str) -> Result<num_bigint::BigInt, String> {
    use num_bigint::BigInt;
    let mut value = s.replace('_', "");
    let negative = value.starts_with('-');
    if value.starts_with(['-', '+']) {
        value.remove(0);
    }
    let parse = |digits: &str, radix: u32| {
        BigInt::parse_bytes(digits.as_bytes(), radix).ok_or_else(|| "bad int".to_owned())
    };
    let mut magnitude = if value == "0" {
        BigInt::from(0)
    } else if let Some(bits) = value.strip_prefix("0b") {
        parse(bits, 2)?
    } else if let Some(hex) = value.strip_prefix("0x") {
        parse(hex, 16)?
    } else if value.starts_with('0') {
        parse(&value, 8)?
    } else if value.contains(':') {
        let (mut base, mut total) = (BigInt::from(1), BigInt::from(0));
        for part in value.split(':').rev() {
            total += parse(part, 10)? * &base;
            base *= 60;
        }
        total
    } else {
        parse(&value, 10)?
    };
    if negative {
        magnitude = -magnitude;
    }
    Ok(magnitude)
}

/// PyYAML's timestamp resolver and `construct_yaml_timestamp`. None when the
/// text is not a timestamp; an invalid date or time is an error, as Python's
/// `datetime` raises.
pub(crate) fn timestamp(b: &[u8]) -> Option<Result<Canon, String>> {
    let number = |from: usize, to: usize| -> u32 {
        b[from..to]
            .iter()
            .fold(0, |n, c| n * 10 + u32::from(c - b'0'))
    };
    if b.len() < 8 || !(0..4).all(|i| digit(b, i)) || b[4] != b'-' {
        return None;
    }
    let year = number(0, 4);
    let mut i = 5;
    let field = |i: &mut usize| -> Option<u32> {
        let start = *i;
        if !digit(b, *i) {
            return None;
        }
        *i += 1;
        if digit(b, *i) {
            *i += 1;
        }
        Some(number(start, *i))
    };
    let month_start = i;
    let month = field(&mut i)?;
    let month_len = i - month_start;
    if b.get(i) != Some(&b'-') {
        return None;
    }
    i += 1;
    let day_start = i;
    let day = field(&mut i)?;
    let day_len = i - day_start;
    if i == b.len() {
        // The date-only form needs two digits each.
        if month_len != 2 || day_len != 2 {
            return None;
        }
        return Some(date(year, month, day).map(Canon::Date));
    }
    // (?:[Tt]|[ \t]+)
    if matches!(b[i], b'T' | b't') {
        i += 1;
    } else if matches!(b[i], b' ' | b'\t') {
        i = run_of(b, i, |c| c == b' ' || c == b'\t');
    } else {
        return None;
    }
    let hour = field(&mut i)?;
    let two = |i: &mut usize| -> Option<u32> {
        if b.get(*i) == Some(&b':') && digit(b, *i + 1) && digit(b, *i + 2) {
            *i += 3;
            Some(number(*i - 2, *i))
        } else {
            None
        }
    };
    let minute = two(&mut i)?;
    let second = two(&mut i)?;
    let mut fraction = 0u32;
    if b.get(i) == Some(&b'.') {
        let start = i + 1;
        i = run_of(b, start, |c| c.is_ascii_digit());
        let digits: String = b[start..i].iter().take(6).map(|c| char::from(*c)).collect();
        if !digits.is_empty() {
            fraction = format!("{digits:0<6}").parse().unwrap_or(0);
        }
    }
    let after_fraction = i;
    i = run_of(b, i, |c| c == b' ' || c == b'\t');
    let mut offset: Option<i64> = None;
    if i < b.len() {
        if b[i] == b'Z' {
            offset = Some(0);
            i += 1;
        } else if matches!(b[i], b'-' | b'+') {
            let negative = b[i] == b'-';
            i += 1;
            let tz_hour = field(&mut i)?;
            let tz_minute = if b.get(i) == Some(&b':') {
                two(&mut i)?
            } else {
                0
            };
            let minutes = i64::from(tz_hour) * 60 + i64::from(tz_minute);
            offset = Some(if negative { -minutes } else { minutes });
        } else {
            return None;
        }
    } else {
        i = after_fraction;
    }
    if i != b.len() {
        return None;
    }
    Some(datetime(
        year, month, day, hour, minute, second, fraction, offset,
    ))
}

fn date(year: u32, month: u32, day: u32) -> Result<String, String> {
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Err("month out of range".into()),
    };
    if year == 0 || day == 0 || day > days {
        return Err("day out of range".into());
    }
    Ok(format!("{year:04}-{month:02}-{day:02}"))
}

/// `datetime(...).isoformat()`, with `timezone(timedelta(minutes=offset))`.
#[allow(clippy::too_many_arguments)]
fn datetime(
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    fraction: u32,
    offset: Option<i64>,
) -> Result<Canon, String> {
    let date = date(year, month, day)?;
    if hour > 23 || minute > 59 || second > 59 {
        return Err("time out of range".into());
    }
    let mut text = format!("{date}T{hour:02}:{minute:02}:{second:02}");
    if fraction > 0 {
        text.push_str(&format!(".{fraction:06}"));
    }
    if let Some(minutes) = offset {
        if minutes.abs() >= 24 * 60 {
            return Err("offset out of range".into());
        }
        let sign = if minutes < 0 { '-' } else { '+' };
        let minutes = minutes.abs();
        text.push_str(&format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60));
    }
    Ok(Canon::DateTime(text))
}

// ---- YAML write ----

/// A float in the form PyYAML reads back as a float: a dot in the mantissa
/// and a signed exponent.
fn yaml_float(v: f64) -> String {
    if v.is_nan() {
        return ".nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { ".inf" } else { "-.inf" }.into();
    }
    let text = format!("{v:?}");
    match text.split_once('e') {
        None => text,
        Some((mantissa, exp)) => {
            let mantissa = if mantissa.contains('.') {
                mantissa.to_owned()
            } else {
                format!("{mantissa}.0")
            };
            let exp = if exp.starts_with('-') {
                exp.to_owned()
            } else {
                format!("+{exp}")
            };
            format!("{mantissa}e{exp}")
        }
    }
}

fn to_yaml(value: &Canon) -> Result<Yaml, String> {
    Ok(match value {
        // PyYAML safe_dump spells a null value `null`; yaml-rust2's Null emits `~`.
        // Real keeps the spelling unquoted and reads back as the same null.
        Canon::Null => Yaml::Real("null".into()),
        Canon::Bool(v) => Yaml::Boolean(*v),
        // A larger integer keeps its digits, as in Python. `Real` is unquoted.
        Canon::Int(v) => i64::try_from(v).map_or_else(|_| Yaml::Real(v.to_string()), Yaml::Integer),
        // `Real` is written as is, unquoted.
        Canon::Float(v) => Yaml::Real(yaml_float(*v)),
        Canon::Date(v) => Yaml::Real(v.clone()),
        // PyYAML writes a datetime as an unquoted timestamp with a space.
        Canon::DateTime(v) => Yaml::Real(v.replacen('T', " ", 1)),
        // PyYAML cannot read these four raw, so they are written as escapes.
        Canon::Str(v) if v.contains(['\u{7f}', '\u{85}', '\u{2028}', '\u{2029}']) => Yaml::Real(
            serde_json::to_string(v)
                .map_err(|_| "cannot write YAML".to_owned())?
                .replace('\u{7f}', "\\x7F")
                .replace('\u{85}', "\\N")
                .replace('\u{2028}', "\\L")
                .replace('\u{2029}', "\\P"),
        ),
        // yaml-rust2 leaves some strings bare that PyYAML reads as a date or a
        // number (`2026-11-03`, `0b101`, `1_000`). PyYAML quotes them.
        Canon::Str(v) if !v.contains('\'') && !matches!(resolve(v), Ok(Canon::Str(_))) => {
            Yaml::Real(format!("'{v}'"))
        }
        Canon::Str(v) => Yaml::String(v.clone()),
        Canon::List(items) => Yaml::Array(items.iter().map(to_yaml).collect::<Result<_, _>>()?),
        Canon::Map(pairs) => {
            let mut hash = Hash::new();
            for (k, v) in pairs {
                hash.insert(to_yaml(k)?, to_yaml(v)?);
            }
            Yaml::Hash(hash)
        }
    })
}

/// PyYAML prefers single quotes for quote-required scalars when no escape or
/// embedded single quote forces another style. yaml-rust2 always uses double.
fn pyyaml_scalar_quotes(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'"' {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let mut end = i + 1;
        while end < bytes.len() {
            match bytes[end] {
                b'\\' => end += 2,
                b'"' => break,
                _ => end += 1,
            }
        }
        if end >= bytes.len() {
            out.extend_from_slice(&bytes[i..]);
            break;
        }
        let content = &bytes[i + 1..end];
        if !content
            .iter()
            .any(|byte| matches!(byte, b'\\' | b'\'') || *byte < 0x20)
        {
            out.push(b'\'');
            out.extend_from_slice(content);
            out.push(b'\'');
        } else {
            out.extend_from_slice(&bytes[i..=end]);
        }
        i = end + 1;
    }
    String::from_utf8(out).expect("quote style changes preserve UTF-8")
}

pub fn yaml_write(value: &Canon) -> Result<String, String> {
    let mut out = String::new();
    YamlEmitter::new(&mut out)
        .dump(&to_yaml(value)?)
        .map_err(|_| "cannot write YAML".to_owned())?;
    // yaml-rust2 always emits a document start; PyYAML safe_dump does not.
    if out.starts_with("---\n") {
        out.drain(..4);
    }
    let mut out = pyyaml_scalar_quotes(&out);
    out.push('\n');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unprintable_character_is_escaped_and_reads_back() {
        for (text, escape) in [("\u{7f}", "\\x7F"), ("\u{85}", "\\N"), ("\u{2028}", "\\L")] {
            let value = Canon::Str(format!("a \"{text}\" b"));
            let written = yaml_write(&value).unwrap();
            assert!(
                written.contains(escape) && !written.contains(text),
                "{written}"
            );
            assert_eq!(yaml_read(&written).unwrap(), value);
        }
    }

    #[test]
    fn a_string_that_looks_like_a_date_or_number_stays_a_string() {
        for text in [
            "2026-11-03",
            "2026-13-45",
            "2026-11-03 10:00:00",
            "0b101",
            "1_000",
        ] {
            let value = Canon::Map(vec![(Canon::Str("due".into()), Canon::Str(text.into()))]);
            let written = yaml_write(&value).unwrap();
            assert_eq!(written, format!("due: '{text}'\n"));
            assert_eq!(yaml_read(&written).unwrap(), value);
        }
    }

    #[test]
    fn yaml_keeps_the_digits_of_a_large_integer() {
        for digits in [
            "9223372036854775807",
            "9223372036854775808",
            "-9223372036854775809",
            "12345678901234567890123456789012",
        ] {
            let value = Canon::Map(vec![(
                Canon::Str("id".into()),
                Canon::Int(digits.parse().unwrap()),
            )]);
            let written = yaml_write(&value).unwrap();
            assert_eq!(written, format!("id: {digits}\n"));
            assert_eq!(yaml_read(&written).unwrap(), value);
        }
    }

    /// Answers recorded from Python 3.12: `yaml.load` with `CSafeLoader` and
    /// `json.loads`. UTF-16 files stop both sides at the UTF-8 decode.
    #[test]
    fn a_byte_order_mark_is_read_as_python_reads_it() {
        for (yaml, python) in [
            ("\u{feff}a: 1\nb: 2\n", r#"{"a": 1, "b": 2}"#),
            ("\u{feff}a: 1\r\nb: 2\r\n", r#"{"a": 1, "b": 2}"#),
            ("\u{feff}# note\na: 1\n", r#"{"a": 1}"#),
            ("\u{feff}---\na: 1\n", r#"{"a": 1}"#),
            ("\u{feff}  a: 1\n  b: 2\n", r#"{"a": 1, "b": 2}"#),
            ("\u{feff}- a\n", r#"["a"]"#),
            ("\u{feff}{a: 1}\n", r#"{"a": 1}"#),
            ("a: \u{feff}x\n", "{\"a\": \"\u{feff}x\"}"),
            ("\u{feff}", "null"),
            ("\u{feff}\n", "null"),
        ] {
            let want = json_read(python).unwrap();
            assert_eq!(yaml_read(yaml).unwrap(), want, "{yaml:?}");
        }
        assert_eq!(
            strict_documents("\u{feff}a: 1\n").unwrap(),
            vec![json_read(r#"{"a": 1}"#).unwrap()]
        );
        assert_eq!(yaml_error_line("\u{feff}a: 1\n"), None);
        // `json.loads` refuses the mark, also on the first line of JSON lines.
        for json in ["\u{feff}{}", "\u{feff}1", "\u{feff}"] {
            assert!(json_read(json).is_err(), "{json:?}");
        }
    }

    #[test]
    fn a_settings_rewrite_takes_a_trailing_tab() {
        assert!(settings_for_edit("run_pages: false\t\n").is_ok());
    }

    #[test]
    fn a_text_that_pyyaml_cannot_read_is_never_plain() {
        let value = yaml_read("tasks:\n- id: t1\n").unwrap();
        assert!(plain_document("tasks:\n\n- id: t1\n", &value));
        for text in [
            "tasks:\n\t\n- id: t1\n",
            "tasks:\n- id: t1 # \x07\n",
            "tasks:\n- id: t1 # \x7f\n",
            "tasks:\n- id: t1 # \x1b\n",
        ] {
            assert!(!plain_document(text, &value), "{text:?}");
        }
    }
}
