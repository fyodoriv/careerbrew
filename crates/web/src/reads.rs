//! Native GET views of rust-28i: read-only views answered here instead of
//! by the Python handler. Each one answers exactly like its Python view, or
//! returns None, and the front forwards the request to the Python handler.
//!
//! Served now:
//! - `GET /api/actions` (rust-26): `{"actions": actions.catalog()}`, the rows
//!   of the generated action registry (`crates/cbcli/registry/registry.json`).
//! - `GET /api/reports` (rust-24): `report.all_summaries()[:50]`, every kept
//!   run page summary in `out/reports/`, newest first.
//! - `GET /api/reports/<ref>` (rust-24): `report.page_html(ref)`, one run
//!   page by id, `latest` or run name, and its summary; 404 when none.
//!
//! Python reads the stored JSON with `json.loads` and writes it back with
//! `json.dumps`, so the keys keep their file order. `parse` here keeps that
//! order too. It refuses (None) what it cannot read the same way: a
//! duplicate key, a lone surrogate, NaN or Infinity, a non-finite or very
//! long number, or nesting deeper than `MAX_DEPTH`.
use crate::json::J;
use careerbrew_vault::transfer::Context;
use std::path::{Path, PathBuf};

/// A view's answer: the body, or an API error (status and message).
pub type Answer = Result<J, (u16, String)>;

/// The generated action registry, as built into this binary from the same
/// checkout whose `actions.REGISTRY` Python reads.
const REGISTRY: &str = include_str!("../../cbcli/registry/registry.json");

/// `report.all_summaries()[:50]` in `server.reports_view`.
const REPORTS_SHOWN: usize = 50;
pub const BAD_PAGES: &str =
    "The run page cannot be built. Check access to out/reports or repair the damaged record, then retry.";

/// Deeper nesting is refused: Python's recursion limit would differ.
const MAX_DEPTH: usize = 200;

/// Python's `sys.int_info.str_digits_check_threshold` default limit.
const MAX_INT_DIGITS: usize = 4300;

// ---------- an order-keeping JSON reader ----------

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.text.get(self.at) {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn eat(&mut self, word: &[u8]) -> Option<()> {
        if self.text[self.at..].starts_with(word) {
            self.at += word.len();
            Some(())
        } else {
            None
        }
    }

    fn value(&mut self, depth: usize) -> Option<J> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.ws();
        match self.peek()? {
            b'{' => {
                self.at += 1;
                let mut items: Vec<(String, J)> = Vec::new();
                self.ws();
                if self.peek()? == b'}' {
                    self.at += 1;
                    return Some(J::Obj(items));
                }
                loop {
                    self.ws();
                    if self.peek()? != b'"' {
                        return None;
                    }
                    let key = self.string()?;
                    if items.iter().any(|(k, _)| *k == key) {
                        return None;
                    }
                    self.ws();
                    self.eat(b":")?;
                    let item = self.value(depth + 1)?;
                    items.push((key, item));
                    self.ws();
                    match self.peek()? {
                        b',' => self.at += 1,
                        b'}' => {
                            self.at += 1;
                            return Some(J::Obj(items));
                        }
                        _ => return None,
                    }
                }
            }
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                self.ws();
                if self.peek()? == b']' {
                    self.at += 1;
                    return Some(J::List(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    self.ws();
                    match self.peek()? {
                        b',' => self.at += 1,
                        b']' => {
                            self.at += 1;
                            return Some(J::List(items));
                        }
                        _ => return None,
                    }
                }
            }
            b'"' => Some(J::Str(self.string()?)),
            b't' => self.eat(b"true").map(|()| J::Bool(true)),
            b'f' => self.eat(b"false").map(|()| J::Bool(false)),
            b'n' => self.eat(b"null").map(|()| J::Null),
            b'-' | b'0'..=b'9' => self.number(),
            _ => None,
        }
    }

    fn hex4(&mut self) -> Option<u32> {
        let digits = self.text.get(self.at..self.at + 4)?;
        let text = std::str::from_utf8(digits).ok()?;
        if !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        self.at += 4;
        u32::from_str_radix(text, 16).ok()
    }

    fn string(&mut self) -> Option<String> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let start = self.at;
            while let Some(&b) = self.text.get(self.at) {
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.at += 1;
            }
            out.push_str(std::str::from_utf8(&self.text[start..self.at]).ok()?);
            match self.peek()? {
                b'"' => {
                    self.at += 1;
                    return Some(out);
                }
                b'\\' => {
                    self.at += 1;
                    let esc = self.peek()?;
                    self.at += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let unit = self.hex4()?;
                            let code = if (0xd800..0xdc00).contains(&unit) {
                                // A high surrogate needs its low half.
                                self.eat(b"\\u")?;
                                let low = self.hex4()?;
                                if !(0xdc00..0xe000).contains(&low) {
                                    return None;
                                }
                                0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00)
                            } else {
                                unit
                            };
                            out.push(char::from_u32(code)?);
                        }
                        _ => return None,
                    }
                }
                // A raw control character: json.loads refuses it.
                _ => return None,
            }
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while let Some(b'0'..=b'9') = self.peek() {
            self.at += 1;
        }
        self.at - start
    }

    fn number(&mut self) -> Option<J> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        let int_start = self.at;
        let n = self.digits();
        if n == 0 || (n > 1 && self.text[int_start] == b'0') {
            return None;
        }
        let mut float = false;
        if self.peek() == Some(b'.') {
            self.at += 1;
            if self.digits() == 0 {
                return None;
            }
            float = true;
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.at += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.at += 1;
            }
            if self.digits() == 0 {
                return None;
            }
            float = true;
        }
        let text = std::str::from_utf8(&self.text[start..self.at]).ok()?;
        if !float {
            if n > MAX_INT_DIGITS {
                return None;
            }
            // json.loads gives an int; json.dumps writes it back plainly.
            return Some(J::Num(if text == "-0" {
                "0".into()
            } else {
                text.into()
            }));
        }
        let value: f64 = text.parse().ok()?;
        Some(J::Num(float_repr(value)?))
    }
}

/// `json.loads(text)` keeping key order; None for what it cannot read the
/// same way (see the module note).
pub fn parse(text: &str) -> Option<J> {
    let mut reader = Reader {
        text: text.as_bytes(),
        at: 0,
    };
    let value = reader.value(0)?;
    reader.ws();
    (reader.at == reader.text.len()).then_some(value)
}

/// Python's `float.__repr__` (what `json.dumps` writes for a float): the
/// shortest digits that read back the same, fixed notation for exponents
/// from -4 to 15, else `d.ddde+XX`. None for a value that is not finite.
pub fn float_repr(value: f64) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    let sci = format!("{:e}", value.abs());
    let (mantissa, exp) = sci.split_once('e')?;
    let exp: i32 = exp.parse().ok()?;
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let sign = if value.is_sign_negative() { "-" } else { "" };
    let body = if (-4..16).contains(&exp) {
        if exp >= 0 {
            let whole = exp as usize + 1;
            if digits.len() <= whole {
                format!("{digits}{}.0", "0".repeat(whole - digits.len()))
            } else {
                format!("{}.{}", &digits[..whole], &digits[whole..])
            }
        } else {
            format!("0.{}{digits}", "0".repeat((-exp - 1) as usize))
        }
    } else {
        let head = if digits.len() > 1 {
            format!("{}.{}", &digits[..1], &digits[1..])
        } else {
            digits
        };
        let esign = if exp < 0 { '-' } else { '+' };
        format!("{head}e{esign}{:02}", exp.abs())
    };
    Some(format!("{sign}{body}"))
}

/// `Path.read_text(encoding="utf-8")`: strict UTF-8 with universal newlines.
fn read_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    Some(text.replace("\r\n", "\n").replace('\r', "\n"))
}

fn get<'a>(items: &'a [(String, J)], key: &str) -> Option<&'a J> {
    items.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

// ---------- GET /api/actions ----------

/// `GET /api/actions`: `{"actions": json.loads(registry)["rows"]}`, with the
/// career gain tools of this data root (#3325). Damaged bets keep the built-in
/// names here; the command says what to fix.
pub fn actions_get(root: &std::path::Path) -> Option<J> {
    let J::Obj(items) = parse(REGISTRY)? else {
        return None;
    };
    let mut rows = get(&items, "rows")?.clone();
    if let Ok(names) = careerbrew_career::gain_tools::names(root) {
        gain_tool_choices(&mut rows, &names);
    }
    Some(J::Obj(vec![("actions".into(), rows)]))
}

fn gain_tool_choices(rows: &mut J, names: &[String]) {
    let is = |fields: &[(String, J)], wanted: &[&str]| matches!(get(fields, "name"), Some(J::Str(name)) if wanted.contains(&name.as_str()));
    let J::List(rows) = rows else { return };
    for row in rows {
        let J::Obj(fields) = row else { continue };
        if !is(fields, &["career.gain.add", "career.gains"]) {
            continue;
        }
        for (_, args) in fields.iter_mut().filter(|(key, _)| key == "args") {
            let J::List(args) = args else { continue };
            for arg in args {
                let J::Obj(arg) = arg else { continue };
                if !is(arg, &["tool"]) {
                    continue;
                }
                for (_, choices) in arg.iter_mut().filter(|(key, _)| key == "choices") {
                    *choices = J::List(names.iter().map(|n| J::Str(n.clone())).collect());
                }
            }
        }
    }
}

// ---------- GET /api/reports and /api/reports/<ref> ----------

fn lower_start(s: &[u8]) -> bool {
    s.first().is_some_and(u8::is_ascii_lowercase)
}

fn run_chars(s: &[u8]) -> bool {
    s.iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// `RUN_RE`: `^[a-z][a-z0-9-]{0,30}$` (ASCII only; callers refuse a newline).
fn run_re(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=31).contains(&b.len()) && lower_start(b) && run_chars(&b[1..])
}

fn all_digits(s: &[u8]) -> bool {
    !s.is_empty() && s.iter().all(u8::is_ascii_digit)
}

/// `ID_RE`: `^[a-z][a-z0-9-]{0,30}-\d{8}-\d{6}(?:-\d{1,9})?$` (ASCII only;
/// callers refuse non-ASCII text and a newline). Every way the anchored
/// pattern can split the text is tried, as the regex backtracks.
fn id_re(s: &str) -> bool {
    let b = s.as_bytes();
    let stamp = |tail: &[u8]| {
        tail.len() == 16
            && tail[0] == b'-'
            && all_digits(&tail[1..9])
            && tail[9] == b'-'
            && all_digits(&tail[10..16])
    };
    let head = |h: &[u8]| run_re(std::str::from_utf8(h).unwrap_or(""));
    for extra in 0..=10usize {
        // extra 0: no `-\d{1,9}` part; else that part is `extra` bytes long.
        if extra == 1 || b.len() <= 16 + extra {
            continue;
        }
        let split = b.len() - extra;
        if extra > 0 && !(b[split] == b'-' && all_digits(&b[split + 1..])) {
            continue;
        }
        let rest = &b[..split];
        if stamp(&rest[rest.len() - 16..]) && head(&rest[..rest.len() - 16]) {
            return true;
        }
    }
    false
}

/// `report.folder()`: `out/reports` under the data root, made when missing.
fn reports_folder(ctx: &Context) -> Option<PathBuf> {
    let dir = ctx.root.join("out").join("reports");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// The sort key `(int(s.get("seq", 0)), str(s.get("at", "")))`, for the
/// shapes this view reads the same way (an integer seq, a string at).
fn sort_key(items: &[(String, J)]) -> Option<(i64, String)> {
    let seq = match get(items, "seq") {
        None => 0,
        Some(J::Num(text)) if !text.contains(['.', 'e']) => text.parse().ok()?,
        Some(J::Int(n)) => *n,
        Some(_) => return None,
    };
    let at = match get(items, "at") {
        None => String::new(),
        Some(J::Str(s)) => s.clone(),
        Some(_) => return None,
    };
    Some((seq, at))
}

/// `report.all_summaries()`: every kept summary, newest first, each with
/// its file name as `id`. None refuses: a name Python's regex reads another
/// way (non-ASCII, a newline), a file this reader cannot read like
/// `json.loads`, a summary that is not an object, an odd `seq` or `at`, or
/// two summaries with the same sort key (their order is the directory's).
fn all_summaries(ctx: &Context) -> Option<(Vec<J>, i64)> {
    let mut unread = 0;
    let dir = reports_folder(ctx)?;
    let mut rows: Vec<((i64, String, String), J)> = Vec::new();
    for entry in std::fs::read_dir(&dir).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue; // not UTF-8: the stem never matches ID_RE
        };
        let Some(stem) = name.strip_suffix(".json") else {
            continue;
        };
        if !name.is_ascii() || name.contains('\n') {
            return None;
        }
        if !id_re(stem) {
            continue;
        }
        let path = dir.join(name);
        // An unreadable file (a folder, no permission) is skipped, as the
        // OSError in Python; text that is not UTF-8 is a ValueError there.
        let Ok(bytes) = std::fs::read(&path) else {
            unread += 1;
            continue;
        };
        if careerbrew_reports::python_skips_json(&bytes) {
            unread += 1;
            continue;
        }
        let text = String::from_utf8(bytes).ok()?;
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let J::Obj(mut items) = parse(&text)? else {
            return None;
        };
        match items.iter_mut().find(|(k, _)| k == "id") {
            Some((_, v)) => *v = J::Str(stem.to_owned()),
            None => items.push(("id".into(), J::Str(stem.to_owned()))),
        }
        // Python leaves a tie in folder order, so the name may settle it.
        let (seq, at) = sort_key(&items)?;
        rows.push(((seq, at, stem.to_owned()), J::Obj(items)));
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    Some((rows.into_iter().map(|(_, row)| row).collect(), unread))
}

/// `GET /api/reports`.
pub fn reports_get(ctx: &Context) -> Option<J> {
    let (mut rows, unread) = all_summaries(ctx)?;
    rows.truncate(REPORTS_SHOWN);
    let mut body = vec![("reports".into(), J::List(rows))];
    if unread > 0 {
        body.push(("unread".into(), J::Int(unread)));
    }
    Some(J::Obj(body))
}

fn latest(ctx: &Context, run: Option<&str>) -> Option<Option<J>> {
    let (rows, _) = all_summaries(ctx)?;
    Some(rows.into_iter().find(|row| match (run, row) {
        (None, _) => true,
        (Some(run), J::Obj(items)) => matches!(get(items, "run"), Some(J::Str(r)) if r == run),
        _ => false,
    }))
}

/// `report.resolve(ref)`: Some(None) is "no such page".
fn resolve(ctx: &Context, reference: &str) -> Option<Option<J>> {
    if reference == "latest" {
        return latest(ctx, None);
    }
    if id_re(reference) {
        let path = reports_folder(ctx)?.join(format!("{reference}.json"));
        if !path.exists() {
            return Some(None);
        }
        if !path.is_file() {
            return None;
        }
        return Some(Some(parse(&read_text(&path)?)?));
    }
    if run_re(reference) {
        return latest(ctx, Some(reference));
    }
    Some(None)
}

/// `urllib.parse.unquote`: `%XX` bytes read as UTF-8, bad ones replaced.
fn unquote(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).filter(|_| bytes[i] == b'%');
        let value = hex
            .filter(|pair| pair.iter().all(u8::is_ascii_hexdigit))
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match value {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `GET /api/reports/<ref>`: the summary and the page, or 404.
pub fn report_page_get(ctx: &Context, reference: &str) -> Option<Answer> {
    let reference = &unquote(reference);
    let missing = || {
        Err((
            404,
            format!("no run page {reference} (run scripts/checkup.sh, careerbrew, or careerbrew review to make one)"),
        ))
    };
    let Some(summary) = resolve(ctx, reference)? else {
        return Some(missing());
    };
    let id = match &summary {
        // `if not s`: an empty object is no page.
        J::Obj(items) if items.is_empty() => return Some(missing()),
        J::Obj(items) => match get(items, "id") {
            Some(J::Str(id)) if !id.contains(['/', '\0']) => id.clone(),
            _ => return None,
        },
        _ => return None,
    };
    let page = reports_folder(ctx)?.join(format!("{id}.html"));
    if !page.exists() {
        return Some(missing());
    }
    if !page.is_file() {
        return None;
    }
    let html = read_text(&page)?;
    Some(Ok(J::Obj(vec![
        ("summary".into(), summary),
        ("html".into(), J::Str(html)),
    ])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::dumps;

    #[test]
    fn parse_keeps_order_and_writes_back_like_python() {
        let text = "{\"b\": 1, \"a\": [true, null, \"caf\\u00e9 \\ud83d\\ude00\"], \"-z\": -0, \"f\": 1.50, \"e\": 1E2}";
        assert_eq!(
            dumps(&parse(text).unwrap()),
            "{\"b\": 1, \"a\": [true, null, \"caf\\u00e9 \\ud83d\\ude00\"], \"-z\": 0, \"f\": 1.5, \"e\": 100.0}"
        );
        assert_eq!(dumps(&parse(" [ ] ").unwrap()), "[]");
    }

    #[test]
    fn parse_refuses_what_python_reads_another_way() {
        for bad in [
            "{\"a\": 1, \"a\": 2}",
            "\"\\ud800\"",
            "NaN",
            "[1,]",
            "01",
            "\"a\tb\"",
            "{} x",
            "1e400",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn float_repr_follows_python() {
        for (value, want) in [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.5, "1.5"),
            (0.1, "0.1"),
            (100.0, "100.0"),
            (1e-5, "1e-05"),
            (0.0001, "0.0001"),
            (1e16, "1e+16"),
            (1.5e16, "1.5e+16"),
            (123456789012345.6, "123456789012345.6"),
            (2.5e-300, "2.5e-300"),
        ] {
            assert_eq!(float_repr(value).unwrap(), want);
        }
    }

    #[test]
    fn report_ids_and_runs_match_the_python_patterns() {
        assert!(id_re("checkup-20261120-090000"));
        assert!(id_re("checkup-20261120-090000-2"));
        assert!(id_re("a-b-20261120-090000-123456789"));
        assert!(!id_re("checkup-20261120-090000-1234567890"));
        assert!(!id_re("Checkup-20261120-090000"));
        assert!(!id_re("-20261120-090000"));
        assert!(!id_re("latest"));
        assert!(run_re("checkup"));
        assert!(run_re("latest"));
        assert!(!run_re("a/b"));
        assert!(!run_re(&"a".repeat(32)));
    }

    #[test]
    fn gain_tool_choices_reach_both_gain_actions_with_labels() {
        let mut body = actions_get(std::path::Path::new("/nonexistent")).unwrap();
        let J::Obj(fields) = &mut body else { panic!() };
        let names = ["tasks-md".to_owned(), "synth-tool".to_owned()];
        gain_tool_choices(&mut fields[0].1, &names);
        crate::labels::add(&mut body);
        let text = crate::json::dumps(&body);
        let labels = r#""choices": ["tasks-md", "synth-tool"], "choices_labels": {"tasks-md": "TASKS.md", "synth-tool": "Synth tool"}"#;
        assert_eq!(text.matches(labels).count(), 2);
    }

    #[test]
    fn the_registry_rows_are_the_actions() {
        let body: serde_json::Value = serde_json::from_str(&crate::json::dumps(
            &actions_get(std::path::Path::new("/nonexistent")).unwrap(),
        ))
        .unwrap();
        let rows = body["actions"].as_array().unwrap();
        // The web catalog and the CLI's route list name the same actions, and
        // each one runs from the web or says why it cannot.
        let mut web = std::collections::BTreeSet::new();
        for row in rows {
            let name = row["name"].as_str().unwrap();
            assert!(web.insert(name), "{name} is listed twice");
            assert!(
                row["ui"] == true || row["terminal_only"].is_string(),
                "{name}"
            );
        }
        let cli: std::collections::BTreeSet<_> = include_str!("../../../config/native-routes.txt")
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .filter_map(|line| line.split(' ').next())
            .collect();
        assert_eq!(web, cli);
    }
}
