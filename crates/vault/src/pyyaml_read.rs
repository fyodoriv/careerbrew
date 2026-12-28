//! One reader for saved YAML with PyYAML's result: `yaml.load` with a safe
//! loader. It parses with `libyaml-safer`, a port of the `libyaml` parser that
//! `CSafeLoader` uses, and builds the value as PyYAML does. It applies merge keys, explicit tags, anchors, and Python's key
//! equality. It never guesses: it returns [`NoValue::Refused`] where PyYAML
//! might answer differently, or where `Canon` cannot hold the answer.
//! `crates/cbcli/tests/step_yaml_reader.rs` compares it with the pinned
//! PyYAML.
use crate::canon::Canon;
use crate::json_yaml::{float, int, is_float, is_int, resolve, timestamp};
use libyaml_safer::{
    EventData, MappingStyle, Parser, ScalarStyle, Scanner, SequenceStyle, TokenData,
};
use std::cell::Cell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::sync::Once;

/// Why a text gives no value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoValue {
    /// PyYAML raises on this text.
    Error,
    /// PyYAML may read this text, so the caller must not decide for it.
    Refused(&'static str),
}

const STANDARD: &str = "tag:yaml.org,2002:";
const MAX_DEPTH: usize = 100;
/// Stands for a tab while the text is parsed. PyYAML takes a tab as content
/// in quotes, comments and block text, and its two loaders differ or raise
/// elsewhere. The parser reads this character only as content, so where it
/// lands says where the tab was.
const TAB: char = '\u{e000}';
/// Aliases copy their value, so a small text can grow without bound. One
/// value may hold this many nodes and bytes of text together.
const MAX_SIZE: usize = 8_000_000;

/// The value [`read`] gives, when JSON holds all of it: no date, no number
/// that is not finite or over 64 bits, and no key that is not text.
pub fn read_json_like(text: &str) -> Option<Canon> {
    fn holds(value: &Canon) -> bool {
        match value {
            Canon::Null | Canon::Bool(_) | Canon::Str(_) => true,
            Canon::Int(number) => i64::try_from(number.clone()).is_ok(),
            Canon::Float(number) => number.is_finite(),
            Canon::List(items) => items.iter().all(holds),
            Canon::Map(pairs) => pairs
                .iter()
                .all(|(key, value)| matches!(key, Canon::Str(_)) && holds(value)),
            Canon::Date(_) | Canon::DateTime(_) => false,
        }
    }
    read(text).ok().filter(holds)
}

/// The exception class for a failed optional source. Never include parser
/// details, which may contain saved text. A valid token stream alone does
/// not prove that the safe loader can construct the value.
pub fn syntax_error_class(text: &str) -> Option<&'static str> {
    use libyaml_safer::ErrorKind;
    quietly(|| {
        let mut input = text.as_bytes();
        let mut parser = Parser::new();
        parser.set_input_string(&mut input);
        loop {
            match parser.parse() {
                Ok(event) if matches!(event.data, EventData::StreamEnd) => return None,
                Ok(_) => {}
                Err(error) => {
                    return match error.kind() {
                        ErrorKind::Reader => Some("ReaderError"),
                        ErrorKind::Scanner => Some("ScannerError"),
                        ErrorKind::Parser => Some("ParserError"),
                        ErrorKind::Composer => Some("ComposerError"),
                        _ => None,
                    }
                }
            }
        }
    })?
}

/// True when `text` holds a real anchor, alias or tag. A `*`, `&` or `!`
/// inside quotes, block text or a comment is content. A text that does not
/// parse gives false: [`read`] reports it.
pub fn uses_anchor_alias_or_tag(text: &str) -> bool {
    let mut marked = text.replace('\t', &TAB.to_string());
    // The port panics where a text ends inside a token.
    if !marked.ends_with('\n') {
        marked.push('\n');
    }
    quietly(|| {
        let mut input = marked.as_bytes();
        let mut parser = Parser::new();
        parser.set_input_string(&mut input);
        loop {
            let Ok(event) = parser.parse() else {
                return false;
            };
            match event.data {
                EventData::StreamEnd => return false,
                EventData::Alias { .. } => return true,
                EventData::Scalar {
                    ref anchor,
                    ref tag,
                    ..
                }
                | EventData::SequenceStart {
                    ref anchor,
                    ref tag,
                    ..
                }
                | EventData::MappingStart {
                    ref anchor,
                    ref tag,
                    ..
                } if anchor.is_some() || tag.is_some() => return true,
                _ => {}
            }
        }
    })
    .unwrap_or(false)
}

/// The value `yaml.load(text, Loader=SafeLoader)` gives.
pub fn read(text: &str) -> Result<Canon, NoValue> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    check_characters(text)?;
    if text.contains(TAB) {
        return Err(NoValue::Refused("a private use character"));
    }
    let tabbed = text.contains('\t');
    let edge_tab = text.lines().any(|line| {
        let space = |c: char| c == ' ' || c == '\t';
        let body = line.trim_start_matches(space);
        let indent = &line[..line.len() - body.len()];
        indent.contains('\t') || body[body.trim_end_matches(space).len()..].contains('\t')
    });
    let mut marked = text.replace('\t', &TAB.to_string());
    if !marked.ends_with('\n') {
        // The port panics where a text ends inside a token, and block text
        // keeps or drops its last line break.
        if marked.contains(['|', '>']) {
            return Err(NoValue::Refused("block text with no final line break"));
        }
        marked.push('\n');
    }
    // A panic of the port must not end the program.
    let builder = quietly(|| {
        if explicit_flow_key(&marked) {
            return Err(FLOW_MARKER);
        }
        parse(&marked, tabbed, edge_tab)
    })
    .ok_or(NoValue::Refused("a form the parser cannot read"))??;
    if let Some(failed) = builder.failed {
        return Err(failed);
    }
    let mut docs = builder.docs;
    match docs.len() {
        0 => Ok(Canon::Null),
        1 => Ok(docs.remove(0)),
        _ => Err(NoValue::Error),
    }
}

/// Feeds the parser's events to the builder.
fn parse(text: &str, tabbed: bool, edge_tab: bool) -> Result<Builder, NoValue> {
    let mut builder = Builder {
        edge_tab,
        ..Builder::default()
    };
    let mut input = text.as_bytes();
    let mut parser = Parser::new();
    parser.set_input_string(&mut input);
    while builder.failed.is_none() {
        match parser.parse() {
            Ok(event) if matches!(event.data, EventData::StreamEnd) => break,
            Ok(event) => {
                if commented_header(&event.data, &text[event.start_mark.index as usize..]) {
                    return Err(NoValue::Refused("a comment against a block header"));
                }
                builder.event(event.data);
            }
            // Only a parser error at the end of an open flow collection
            // proves a missing closer. A literal bracket does not open a frame.
            Err(error)
                if error.kind() == libyaml_safer::ErrorKind::Parser
                    && matches!(
                        builder.stack.last(),
                        Some(Frame::Seq { flow: true, .. } | Frame::Map { flow: true, .. })
                    )
                    && error
                        .problem_mark()
                        .is_some_and(|mark| mark.index == text.chars().count() as u64) =>
            {
                return Err(NoValue::Error);
            }
            // The pure loader reads some text that this parser rejects: inside
            // brackets and after an unknown directive. The tab rule is not the
            // parser's. The parser limits a key to 1024 bytes and PyYAML to
            // 1024 characters.
            Err(_)
                if tabbed
                    || text.contains(['[', '{'])
                    // A surrogate escape has no character in Rust.
                    || text.contains("\\u")
                    || text.contains("\\U")
                    || !text.is_ascii()
                    || text.lines().any(|line| line.starts_with('%')) =>
            {
                return Err(NoValue::Refused("a form the parser cannot read"));
            }
            Err(_) => return Err(NoValue::Error),
        }
    }
    Ok(builder)
}

/// Runs `work` and gives `None` for a panic, with nothing printed. The panic
/// hook belongs to the process: this installs one hook once, over the earlier
/// one. It is quiet only on a thread that is inside this call.
/// Public for `tests/quiet_panic.rs` only.
#[doc(hidden)]
pub fn quietly<T>(work: impl FnOnce() -> T) -> Option<T> {
    thread_local!(static QUIET: Cell<bool> = const { Cell::new(false) });
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !QUIET.get() {
                before(info);
            }
        }));
    });
    QUIET.set(true);
    let done = std::panic::catch_unwind(AssertUnwindSafe(work));
    QUIET.set(false);
    done.ok()
}

/// The pure loader raises on `|#`, and the C loader reads it.
fn commented_header(event: &EventData, from: &str) -> bool {
    let block = matches!(
        event,
        EventData::Scalar {
            style: ScalarStyle::Literal | ScalarStyle::Folded,
            ..
        }
    );
    block
        && from.find(['|', '>']).is_some_and(|at| {
            from[at + 1..]
                .trim_start_matches(|c: char| c == '+' || c == '-' || c.is_ascii_digit())
                .starts_with('#')
        })
}

const FLOW_MARKER: NoValue = NoValue::Refused("a `?` or `:` marker inside brackets");

/// Rewrite only double-quoted scalars when a surrogate prevents parsing.
/// Scan with valid escapes of the same width to keep byte offsets intact.
pub fn retry_quoted(text: &str, rewrite: impl Fn(&str) -> String) -> Option<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let masked = text.replace("\\ud", "\\ue").replace("\\uD", "\\uE");
    quietly(|| {
        let mut input = masked.as_bytes();
        let mut scanner = Scanner::new();
        scanner.set_input_string(&mut input);
        let mut out = String::new();
        let mut last = 0;
        for token in scanner {
            let token = token.ok()?;
            if matches!(
                token.data,
                TokenData::Scalar {
                    style: ScalarStyle::DoubleQuoted,
                    ..
                }
            ) {
                let start = token.start_mark.index as usize;
                let end = token.end_mark.index as usize;
                out.push_str(text.get(last..start)?);
                out.push_str(&rewrite(text.get(start..end)?));
                last = end;
            }
        }
        out.push_str(text.get(last..)?);
        Some(out)
    })?
}

/// Inside brackets PyYAML takes a `?` with no space or no key after it another
/// way than the parser. The events drop it, so read it from the tokens.
fn explicit_flow_key(text: &str) -> bool {
    if !text.contains('?') || !text.contains(['[', '{']) {
        return false;
    }
    let mut input = text.as_bytes();
    let mut scanner = Scanner::new();
    scanner.set_input_string(&mut input);
    let mut flow = 0_usize;
    for token in scanner.map_while(Result::ok) {
        match token.data {
            TokenData::FlowSequenceStart | TokenData::FlowMappingStart => flow += 1,
            TokenData::FlowSequenceEnd | TokenData::FlowMappingEnd => {
                flow = flow.saturating_sub(1);
            }
            TokenData::Key if flow > 0 => {
                let rest = &text[token.start_mark.index as usize..];
                // Also a `?` with no key: only the C loader reads past it.
                if rest.starts_with('?')
                    && (!rest[1..].starts_with([' ', '\n', '\r'])
                        || rest[1..].trim_start().starts_with([']', '}', ',', ':']))
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// PyYAML's reader raises on unprintable characters. The two parsers break
/// lines differently on the other characters named here.
fn check_characters(text: &str) -> Result<(), NoValue> {
    let printable = |c: char| matches!(c, '\t' | '\n' | '\r' | ' '..='~' | '\u{85}' | '\u{a0}'..='\u{fffd}' | '\u{10000}'..);
    if !text.chars().all(printable) {
        return Err(NoValue::Error);
    }
    if text.contains(['\u{85}', '\u{2028}', '\u{2029}', '\u{feff}']) {
        return Err(NoValue::Refused("an unusual line break or byte order mark"));
    }
    if text.replace("\r\n", "\n").contains('\r') {
        return Err(NoValue::Refused("a carriage return without a line feed"));
    }
    Ok(())
}

const TAB_OUTSIDE: NoValue = NoValue::Refused("a tab outside quotes, comments and block text");

/// A finished node. `size` counts it and everything inside it.
#[derive(Clone)]
struct Node {
    value: Canon,
    size: usize,
    /// A plain `<<`, which is a merge only as a mapping key.
    merge: bool,
}

enum Frame {
    Seq {
        anchor: Option<String>,
        flow: bool,
        items: Vec<Canon>,
        size: usize,
    },
    Map {
        anchor: Option<String>,
        flow: bool,
        key: Option<Node>,
        merged: Pairs,
        own: Pairs,
        size: usize,
    },
}

#[derive(Default)]
struct Builder {
    stack: Vec<Frame>,
    anchors: HashMap<String, Node>,
    /// Every anchor name so far, finished or not.
    names: HashSet<String>,
    docs: Vec<Canon>,
    nodes: usize,
    failed: Option<NoValue>,
    /// A line starts or ends with a tab, which folding may drop.
    edge_tab: bool,
}

/// The entries of a mapping, in the order their keys first appear. `at` finds
/// a key in one step.
#[derive(Default)]
struct Pairs {
    list: Vec<(Canon, Canon)>,
    at: HashMap<String, usize>,
}

impl Pairs {
    fn put(&mut self, key: Canon, value: Canon) {
        match self.at.entry(identity(&key)) {
            Entry::Occupied(at) => self.list[*at.get()].1 = value,
            Entry::Vacant(at) => {
                at.insert(self.list.len());
                self.list.push((key, value));
            }
        }
    }
}

/// Two keys have one text when Python holds them as one key: `1`, `1.0` and
/// `true` are one. [`unsure_key`] keeps out the keys this cannot decide.
fn identity(key: &Canon) -> String {
    let number = |value: f64| format!("n{}", if value == 0.0 { 0.0 } else { value });
    match key {
        Canon::Bool(v) => number(f64::from(u8::from(*v))),
        Canon::Int(v) => format!("n{v}"),
        Canon::Float(v) => number(*v),
        Canon::Str(v) => format!("s{v}"),
        other => format!("{other:?}"),
    }
}

/// A key that Python may compare another way than [`identity`].
fn unsure_key(key: &Canon) -> Option<NoValue> {
    // From here on a float does not hold each whole number.
    const EXACT: f64 = 9_007_199_254_740_992.0;
    let large = |value: f64| value.is_nan() || value.abs() >= EXACT;
    match key {
        Canon::Int(v) if v.to_string().parse().map_or(true, large) => {
            Some(NoValue::Refused("a very large number as a key"))
        }
        Canon::Float(v) if large(*v) => Some(NoValue::Refused(
            "a very large number or not a number as a key",
        )),
        // Python holds one moment in two time zones as one key.
        Canon::DateTime(_) => Some(NoValue::Refused("a time as a key")),
        _ => None,
    }
}

impl Builder {
    fn fail(&mut self, failed: NoValue) {
        self.failed.get_or_insert(failed);
    }

    fn node(&mut self, anchor: Option<String>, node: Node) {
        self.nodes = self.nodes.saturating_add(node.size);
        if self.nodes > MAX_SIZE * 4 || node.size > MAX_SIZE {
            return self.fail(NoValue::Refused("aliases make the value too large"));
        }
        if let Some(anchor) = anchor {
            self.anchors.insert(anchor, node.clone());
        }
        let is_key = matches!(self.stack.last(), Some(Frame::Map { key: None, .. }));
        if node.merge && !is_key {
            return self.fail(NoValue::Error);
        }
        let collection = matches!(node.value, Canon::List(_) | Canon::Map(_));
        let mut failed = None;
        match self.stack.last_mut() {
            None => self.docs.push(node.value),
            Some(Frame::Seq { items, size, .. }) => {
                *size += node.size;
                items.push(node.value);
            }
            Some(Frame::Map {
                key,
                merged,
                own,
                size,
                ..
            }) => {
                *size += node.size;
                match key.take() {
                    None if collection => failed = Some(NoValue::Error),
                    None => {
                        failed = unsure_key(&node.value);
                        *key = Some(node);
                    }
                    Some(k) if k.merge => {
                        failed = merge(merged, node.value).err();
                    }
                    Some(k) => own.put(k.value, node.value),
                }
            }
        }
        if let Some(failed) = failed {
            self.fail(failed);
        }
    }

    /// PyYAML raises on a second definition of one anchor.
    fn declare(&mut self, anchor: Option<&String>) {
        if anchor.is_some_and(|name| !self.names.insert(name.clone())) {
            self.fail(NoValue::Error);
        }
    }

    fn in_flow(&self) -> bool {
        self.stack.iter().any(|frame| match frame {
            Frame::Seq { flow, .. } | Frame::Map { flow, .. } => *flow,
        })
    }

    fn scalar(
        &mut self,
        text: String,
        style: ScalarStyle,
        anchor: Option<String>,
        tag: Option<String>,
        plain_implicit: bool,
    ) {
        let is_key = matches!(self.stack.last(), Some(Frame::Map { key: None, .. }));
        let plain = |text: &str| -> Result<(Canon, bool), NoValue> {
            match text {
                "<<" => Ok((Canon::Null, true)),
                // PyYAML turns the `=` key into text, and has no value for it.
                "=" if is_key => Ok((Canon::Str(text.to_owned()), false)),
                _ => resolve(text)
                    .map(|value| (value, false))
                    .map_err(|_| NoValue::Error),
            }
        };
        self.declare(anchor.as_ref());
        // The loaders differ on a tag with no value. Empty quotes supply
        // a scalar, so let its tag constructor decide what it means.
        if tag.is_some() && text.is_empty() && style == ScalarStyle::Plain {
            return self.fail(NoValue::Refused("a tag with no value"));
        }
        // Inside brackets PyYAML takes these as markers, not as text.
        if style == ScalarStyle::Plain
            && self.in_flow()
            && (text.starts_with(':') || text.contains('?'))
        {
            return self.fail(FLOW_MARKER);
        }
        // The two libraries differ on `!` before quoted or block text.
        if tag.as_deref() == Some("!") && style != ScalarStyle::Plain {
            return self.fail(NoValue::Refused("a `!` tag on text that is not plain"));
        }
        let text = if text.contains(TAB) {
            let kept = match style {
                ScalarStyle::Plain => false,
                // The C loader raises on a tab that opens the block.
                ScalarStyle::Literal => !text.trim_start_matches([' ', '\n']).starts_with(TAB),
                _ => !self.edge_tab,
            };
            if !kept {
                return self.fail(TAB_OUTSIDE);
            }
            text.replace(TAB, "\t")
        } else {
            text
        };
        let size = 1 + text.len();
        let read = match tag.as_deref() {
            None | Some("!") if plain_implicit => plain(&text),
            None | Some("!") => Ok((Canon::Str(text), false)),
            Some(name) => tagged(name, text).map(|value| (value, false)),
        };
        match read {
            Ok((value, merge)) => self.node(anchor, Node { value, size, merge }),
            Err(failed) => self.fail(failed),
        }
    }

    fn open(&mut self, frame: Frame, tag: Option<String>, wanted: &str) {
        let (Frame::Seq { anchor, .. } | Frame::Map { anchor, .. }) = &frame;
        self.declare(anchor.as_ref());
        if let Some(name) = tag {
            if name != "!" && name != format!("{STANDARD}{wanted}") {
                return self.fail(collection_tag(&name));
            }
        }
        if self.stack.len() >= MAX_DEPTH {
            return self.fail(NoValue::Refused("the value nests too deeply"));
        }
        self.stack.push(frame);
    }

    fn event(&mut self, event: EventData) {
        match event {
            EventData::Scalar {
                anchor,
                tag,
                value,
                plain_implicit,
                style,
                ..
            } => self.scalar(value, style, anchor, tag, plain_implicit),
            EventData::SequenceStart {
                anchor, tag, style, ..
            } => self.open(
                Frame::Seq {
                    anchor,
                    flow: style == SequenceStyle::Flow,
                    items: Vec::new(),
                    size: 1,
                },
                tag,
                "seq",
            ),
            EventData::MappingStart {
                anchor, tag, style, ..
            } => self.open(
                Frame::Map {
                    anchor,
                    flow: style == MappingStyle::Flow,
                    key: None,
                    merged: Pairs::default(),
                    own: Pairs::default(),
                    size: 1,
                },
                tag,
                "map",
            ),
            EventData::SequenceEnd => {
                if let Some(Frame::Seq {
                    anchor,
                    items,
                    size,
                    ..
                }) = self.stack.pop()
                {
                    let value = Canon::List(items);
                    self.node(
                        anchor,
                        Node {
                            value,
                            size,
                            merge: false,
                        },
                    );
                }
            }
            EventData::MappingEnd => {
                if let Some(Frame::Map {
                    anchor,
                    merged: mut pairs,
                    own,
                    size,
                    ..
                }) = self.stack.pop()
                {
                    // Merged pairs come first; the map's own keys override.
                    for (key, value) in own.list {
                        pairs.put(key, value);
                    }
                    self.node(
                        anchor,
                        Node {
                            value: Canon::Map(pairs.list),
                            size,
                            merge: false,
                        },
                    );
                }
            }
            EventData::Alias { anchor } => match self.anchors.get(&anchor).cloned() {
                Some(node) => self.node(None, node),
                // A name with no finished node holds this alias itself.
                None if self.names.contains(&anchor) => {
                    self.fail(NoValue::Refused("a value that holds itself"));
                }
                None => self.fail(NoValue::Error),
            },
            _ => {}
        }
    }
}

fn collection_tag(name: &str) -> NoValue {
    match name.strip_prefix(STANDARD) {
        Some("set" | "omap" | "pairs") => NoValue::Refused("a set or an ordered map"),
        _ => NoValue::Error,
    }
}

/// A scalar with an explicit tag, as PyYAML's safe constructor reads it.
fn tagged(name: &str, text: String) -> Result<Canon, NoValue> {
    const UNSURE: NoValue = NoValue::Refused("a tagged value in an unusual form");
    let no_digit = !text.chars().any(|c| c.is_numeric());
    match name.strip_prefix(STANDARD) {
        Some("str") => Ok(Canon::Str(text)),
        Some("null") => Ok(Canon::Null),
        Some("bool") => match text.to_lowercase().as_str() {
            "yes" | "true" | "on" => Ok(Canon::Bool(true)),
            "no" | "false" | "off" => Ok(Canon::Bool(false)),
            _ => Err(NoValue::Error),
        },
        Some("int") if is_int(text.as_bytes()) => int(&text).map(Canon::Int).map_err(|_| UNSURE),
        Some("int") if no_digit => Err(NoValue::Error),
        Some("float") if is_float(text.as_bytes()) || is_int(text.as_bytes()) => {
            // `float("0x1A")` and `float("010")` differ from the int forms.
            let digits = text.trim_start_matches(['-', '+']);
            if digits.len() > 1 && digits.starts_with('0') && !digits.starts_with("0.") {
                return Err(UNSURE);
            }
            float(&text).map(Canon::Float).map_err(|_| UNSURE)
        }
        Some("timestamp") => match timestamp(text.as_bytes()) {
            Some(stamp) => stamp.map_err(|_| NoValue::Error),
            None if text.starts_with(|c: char| c.is_ascii_digit()) => Err(UNSURE),
            None => Err(NoValue::Error),
        },
        Some("int" | "float" | "merge" | "value") => Err(UNSURE),
        Some("binary" | "set" | "omap" | "pairs") => {
            Err(NoValue::Refused("a type the value cannot hold"))
        }
        // `map` and `seq` on a scalar, and every other tag.
        _ => Err(NoValue::Error),
    }
}

/// PyYAML's `flatten_mapping` for one `<<` key. A later merge key wins over an
/// earlier one, and in a list the first map wins.
fn merge(into: &mut Pairs, source: Canon) -> Result<(), NoValue> {
    let sources = match source {
        map @ Canon::Map(_) => vec![map],
        Canon::List(items) => items,
        _ => return Err(NoValue::Error),
    };
    for source in sources.into_iter().rev() {
        let Canon::Map(pairs) = source else {
            return Err(NoValue::Error);
        };
        for (key, value) in pairs {
            into.put(key, value);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(text: &str) -> bool {
        matches!(read(text), Err(NoValue::Refused(_)))
    }

    #[test]
    fn a_bang_tag_reads_plain_text_only() {
        assert!(refused("! \"5\\n\"\n"));
        assert!(refused("a: ! |\n  5\n"));
        let five = Canon::Map(vec![(Canon::Str("a".into()), Canon::Int(5.into()))]);
        assert_eq!(read("a: ! 5\n"), Ok(five));
    }

    #[test]
    fn keys_that_python_may_compare_another_way_are_refused() {
        assert!(refused(
            "2026-01-01 00:00:00Z: a\n2026-01-01 01:00:00+01:00: b\n"
        ));
        assert!(refused("9007199254740993: a\n9007199254740992.0: b\n"));
    }

    #[test]
    fn one_key_in_several_spellings_keeps_the_first_key_and_the_last_value() {
        let text = "a: 1\n1: x\na: 2\n1.0: y\ntrue: z\n";
        let want = Canon::Map(vec![
            (Canon::Str("a".into()), Canon::Int(2.into())),
            (Canon::Int(1.into()), Canon::Str("z".into())),
        ]);
        assert_eq!(read(text), Ok(want));
    }

    #[test]
    fn a_large_map_is_read() {
        let text: String = (0..100_000).map(|at| format!("k{at}: 1\n")).collect();
        assert!(matches!(read(&text), Ok(Canon::Map(pairs)) if pairs.len() == 100_000));
    }

    #[test]
    fn aliases_of_a_long_text_are_refused() {
        let long = "x".repeat(1_000_000);
        let aliases = "- *a\n".repeat(100);
        assert!(refused(&format!("- &a {long}\n{aliases}")));
    }

    #[test]
    fn a_parse_error_on_other_characters_is_refused() {
        assert!(refused(&format!("{}: 1\n", "\u{e9}".repeat(600))));
    }
}
