//! One reader for saved YAML with PyYAML's result: `yaml.load` with a safe
//! loader. It applies merge keys, explicit tags, anchors, and Python's key
//! equality. It never guesses: it returns [`NoValue::Refused`] where PyYAML
//! might answer differently, or where `Canon` cannot hold the answer.
//! `crates/cbcli/tests/step_yaml_reader.rs` compares it with the pinned
//! PyYAML.
use crate::canon::Canon;
use crate::json_yaml::{float, int, is_float, is_int, resolve, timestamp};
use std::collections::{HashMap, HashSet};
use yaml_rust2::parser::{Event, MarkedEventReceiver, Parser, Tag};
use yaml_rust2::scanner::{Marker, Scanner, TScalarStyle, Token, TokenType};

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
/// More spaces than any indentation in a real file.
const MARGIN: &str = "                                        ";
/// Stands for a tab while the text is parsed. PyYAML takes a tab as content
/// in quotes, comments and block text, and its two loaders differ or raise
/// elsewhere. The parser reads this character only as content, so where it
/// lands says where the tab was.
const TAB: char = '\u{e000}';
/// Aliases copy their value, so a small text can grow without bound.
const MAX_NODES: usize = 200_000;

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
    let builder = parse(&text.replace('\t', &TAB.to_string()), tabbed, edge_tab)?;
    if let Some(failed) = builder.failed {
        return Err(failed);
    }
    // The parser takes a `:` with nothing before it as a null key, and
    // PyYAML raises on that in a block mapping.
    let lone_colon = |line: &str| {
        let body = line.trim_start_matches([' ', '-']);
        body == ":" || body.starts_with(": ")
    };
    if builder.null_key && text.lines().any(lone_colon) {
        return Err(NoValue::Refused("a key with no text"));
    }
    let mut docs = builder.docs;
    match docs.len() {
        0 => Ok(Canon::Null),
        1 => Ok(docs.remove(0)),
        _ => Err(NoValue::Error),
    }
}

/// Parses the text. PyYAML ignores indentation inside `[...]` and `{...}`, and
/// the parser does not, so a closing bracket that it stops at gets more
/// spaces. Indentation before a closing bracket means nothing to PyYAML.
fn parse(text: &str, tabbed: bool, edge_tab: bool) -> Result<Builder, NoValue> {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
    for _ in 0..=MAX_DEPTH {
        let text = lines.concat();
        let mut builder = Builder {
            edge_tab,
            ..Builder::default()
        };
        let Err(error) = Parser::new_from_str(&text).load(&mut builder, true) else {
            check_tokens(&text)?;
            return Ok(builder);
        };
        // PyYAML lets quoted text go on with less indent.
        if error.info() == "invalid indentation in quoted scalar" {
            return Err(NoValue::Refused("quoted text with less indent"));
        }
        let line = error.marker().line().checked_sub(1);
        match line.and_then(|line| lines.get_mut(line)) {
            Some(line)
                if line.trim_start_matches(' ').starts_with([']', '}'])
                    && !line.starts_with(MARGIN) =>
            {
                line.insert_str(0, MARGIN);
            }
            _ => break,
        }
    }
    // The two parsers differ inside brackets, at tabs, at a comment against a
    // quote or a block header, at a directive, and at a surrogate escape, so
    // only elsewhere does a parse error mean that PyYAML raises too.
    let differs = [
        "[", "{", "'#", "\"#", "|#", ">#", "|-#", ">-#", "|+#", ">+#", "\\ud", "\\uD", "\\U0000d",
        "\\U0000D",
    ];
    let directive = text.lines().any(|line| line.starts_with('%'));
    if tabbed || directive || differs.iter().any(|form| text.contains(form)) {
        Err(NoValue::Refused("a form the parser cannot read"))
    } else {
        Err(NoValue::Error)
    }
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

/// The parser takes some forms that PyYAML reads another way or raises on.
/// Its events drop them, so read them from the tokens.
fn check_tokens(text: &str) -> Result<(), NoValue> {
    let mut names = HashSet::new();
    let mut flow = 0_usize;
    let mut unknown = 0;
    // The token before this one opens a flow entry.
    let mut opened = false;
    for Token(_, token) in Scanner::new(text.chars()) {
        let opens = matches!(
            token,
            TokenType::FlowSequenceStart | TokenType::FlowMappingStart | TokenType::FlowEntry
        );
        match &token {
            TokenType::FlowSequenceStart | TokenType::FlowMappingStart => flow += 1,
            TokenType::FlowSequenceEnd | TokenType::FlowMappingEnd => {
                flow = flow.saturating_sub(1);
            }
            TokenType::VersionDirective(major, _) if *major != 1 => {
                return Err(NoValue::Refused("another major YAML version"));
            }
            // The parser gives an unknown directive as an empty TAG one. The
            // C loader raises on a second one.
            TokenType::TagDirective(handle, _) if handle.is_empty() => {
                unknown += 1;
                if unknown > 1 {
                    return Err(NoValue::Refused("two unknown directives"));
                }
            }
            // Inside brackets PyYAML takes these as markers, not as text.
            TokenType::Scalar(TScalarStyle::Plain, value)
                if flow > 0 && (value.starts_with(':') || value.contains('?')) =>
            {
                return Err(FLOW_MARKER);
            }
            TokenType::Value if opened => return Err(FLOW_MARKER),
            TokenType::Anchor(name) | TokenType::Alias(name) => {
                if !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    return Err(NoValue::Refused("an unusual anchor name"));
                }
                // A second definition of an anchor raises in PyYAML.
                if matches!(token, TokenType::Anchor(_)) && !names.insert(name.clone()) {
                    return Err(NoValue::Error);
                }
            }
            _ => {}
        }
        // A key token stands between the bracket and a `:` with no key.
        if !matches!(token, TokenType::Key) {
            opened = opens;
        }
    }
    Ok(())
}

const FLOW_MARKER: NoValue = NoValue::Refused("a `?` or `:` marker inside brackets");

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
    Seq(usize, Vec<Canon>, usize),
    Map {
        anchor: usize,
        key: Option<Node>,
        merged: Vec<(Canon, Canon)>,
        own: Vec<(Canon, Canon)>,
        size: usize,
    },
}

#[derive(Default)]
struct Builder {
    stack: Vec<Frame>,
    anchors: HashMap<usize, Node>,
    docs: Vec<Canon>,
    nodes: usize,
    failed: Option<NoValue>,
    /// A line starts or ends with a tab, which folding may drop.
    edge_tab: bool,
    /// A mapping key read as null.
    null_key: bool,
}

/// Python's `==` for two dictionary keys: `1`, `1.0` and `true` are one key.
fn same_key(a: &Canon, b: &Canon) -> bool {
    let number = |value: &Canon| match value {
        Canon::Bool(v) => Some(f64::from(u8::from(*v))),
        Canon::Int(v) => v.to_string().parse::<f64>().ok(),
        Canon::Float(v) => Some(*v),
        _ => None,
    };
    match (a, b) {
        (Canon::Int(a), Canon::Int(b)) => a == b,
        _ => match (number(a), number(b)) {
            (Some(a), Some(b)) => a == b,
            _ => a == b,
        },
    }
}

fn put(pairs: &mut Vec<(Canon, Canon)>, key: Canon, value: Canon) {
    match pairs.iter_mut().find(|(k, _)| same_key(k, &key)) {
        Some(pair) => pair.1 = value,
        None => pairs.push((key, value)),
    }
}

impl Builder {
    fn fail(&mut self, failed: NoValue) {
        self.failed.get_or_insert(failed);
    }

    fn node(&mut self, anchor: usize, node: Node) {
        self.nodes = self.nodes.saturating_add(node.size);
        if self.nodes > MAX_NODES * 4 || node.size > MAX_NODES {
            return self.fail(NoValue::Refused("aliases make the value too large"));
        }
        if anchor > 0 {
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
            Some(Frame::Seq(_, items, size)) => {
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
                        self.null_key |= node.value == Canon::Null;
                        *key = Some(node);
                    }
                    Some(k) if k.merge => {
                        failed = merge(merged, node.value).err();
                    }
                    Some(k) => match k.value {
                        Canon::Float(v) if v.is_nan() => {
                            failed = Some(NoValue::Refused("a key that is not a number"));
                        }
                        k => put(own, k, node.value),
                    },
                }
            }
        }
        if let Some(failed) = failed {
            self.fail(failed);
        }
    }

    fn scalar(&mut self, text: String, style: TScalarStyle, anchor: usize, tag: Option<Tag>) {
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
        let marked = |part: &str| part.contains(TAB);
        if tag
            .as_ref()
            .is_some_and(|tag| marked(&tag.suffix) || marked(&tag.handle))
        {
            return self.fail(TAB_OUTSIDE);
        }
        let text = if marked(&text) {
            let kept = match style {
                TScalarStyle::Plain => false,
                // The C loader raises on a tab that opens the block.
                TScalarStyle::Literal => !text.trim_start_matches([' ', '\n']).starts_with(TAB),
                _ => !self.edge_tab,
            };
            if !kept {
                return self.fail(TAB_OUTSIDE);
            }
            text.replace(TAB, "\t")
        } else {
            text
        };
        let read = match tag {
            None if style == TScalarStyle::Plain => plain(&text),
            None => Ok((Canon::Str(text), false)),
            Some(tag) => match full_name(&tag).as_str() {
                "!" => plain(&text),
                name => tagged(name, text).map(|value| (value, false)),
            },
        };
        match read {
            Ok((value, merge)) => self.node(
                anchor,
                Node {
                    value,
                    size: 1,
                    merge,
                },
            ),
            Err(failed) => self.fail(failed),
        }
    }

    fn open(&mut self, frame: Frame, tag: Option<Tag>, wanted: &str) {
        if let Some(tag) = tag {
            let name = full_name(&tag);
            if name != "!" && name != format!("{STANDARD}{wanted}") {
                return self.fail(collection_tag(&name));
            }
        }
        if self.stack.len() >= MAX_DEPTH {
            return self.fail(NoValue::Refused("the value nests too deeply"));
        }
        self.stack.push(frame);
    }
}

fn full_name(tag: &Tag) -> String {
    match tag.handle.as_str() {
        "!!" => format!("{STANDARD}{}", tag.suffix),
        handle => format!("{handle}{}", tag.suffix),
    }
}

/// A tag on a list or a map that is not its own.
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
fn merge(into: &mut Vec<(Canon, Canon)>, source: Canon) -> Result<(), NoValue> {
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
            put(into, key, value);
        }
    }
    Ok(())
}

impl MarkedEventReceiver for Builder {
    fn on_event(&mut self, event: Event, _: Marker) {
        if self.failed.is_some() {
            return;
        }
        match event {
            Event::Scalar(text, style, anchor, tag) => self.scalar(text, style, anchor, tag),
            Event::SequenceStart(anchor, tag) => {
                self.open(Frame::Seq(anchor, Vec::new(), 1), tag, "seq")
            }
            Event::MappingStart(anchor, tag) => self.open(
                Frame::Map {
                    anchor,
                    key: None,
                    merged: Vec::new(),
                    own: Vec::new(),
                    size: 1,
                },
                tag,
                "map",
            ),
            Event::SequenceEnd => {
                if let Some(Frame::Seq(anchor, items, size)) = self.stack.pop() {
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
            Event::MappingEnd => {
                if let Some(Frame::Map {
                    anchor,
                    merged: mut pairs,
                    own,
                    size,
                    ..
                }) = self.stack.pop()
                {
                    // Merged pairs come first; the map's own keys override.
                    for (key, value) in own {
                        put(&mut pairs, key, value);
                    }
                    self.node(
                        anchor,
                        Node {
                            value: Canon::Map(pairs),
                            size,
                            merge: false,
                        },
                    );
                }
            }
            // The parser refuses an unknown name itself, so a missing node
            // is one that holds this alias.
            Event::Alias(id) => match self.anchors.get(&id).cloned() {
                Some(node) => self.node(0, node),
                None => self.fail(NoValue::Refused("a value that holds itself")),
            },
            _ => {}
        }
    }
}
