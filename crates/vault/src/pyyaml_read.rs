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
use std::collections::{HashMap, HashSet};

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
    let builder = std::panic::catch_unwind(|| {
        if explicit_flow_key(&marked) {
            return Err(FLOW_MARKER);
        }
        parse(&marked, tabbed, edge_tab)
    })
    .map_err(|_| NoValue::Refused("a form the parser cannot read"))??;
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
            // The pure loader reads some text that this parser rejects: inside
            // brackets and after an unknown directive. The tab rule is not the
            // parser's.
            Err(_)
                if tabbed
                    || text.contains(['[', '{'])
                    // A surrogate escape has no character in Rust.
                    || text.contains("\\u")
                    || text.contains("\\U")
                    || text.lines().any(|line| line.starts_with('%')) =>
            {
                return Err(NoValue::Refused("a form the parser cannot read"));
            }
            Err(_) => return Err(NoValue::Error),
        }
    }
    Ok(builder)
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
        merged: Vec<(Canon, Canon)>,
        own: Vec<(Canon, Canon)>,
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

    fn node(&mut self, anchor: Option<String>, node: Node) {
        self.nodes = self.nodes.saturating_add(node.size);
        if self.nodes > MAX_NODES * 4 || node.size > MAX_NODES {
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
                    None => *key = Some(node),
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
        // The two loaders differ on a tag with nothing after it.
        if tag.is_some() && text.is_empty() {
            return self.fail(NoValue::Refused("a tag with no value"));
        }
        // Inside brackets PyYAML takes these as markers, not as text.
        if style == ScalarStyle::Plain
            && self.in_flow()
            && (text.starts_with(':') || text.contains('?'))
        {
            return self.fail(FLOW_MARKER);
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
        let read = match tag.as_deref() {
            None | Some("!") if plain_implicit => plain(&text),
            None | Some("!") => Ok((Canon::Str(text), false)),
            Some(name) => tagged(name, text).map(|value| (value, false)),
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
                    merged: Vec::new(),
                    own: Vec::new(),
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
