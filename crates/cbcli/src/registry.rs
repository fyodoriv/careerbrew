//! The generated action registry (`cargo xtask gen-registry`), compiled in.
//!
//! A small JSON reader keeps two things serde_json would lose without
//! workspace-wide feature changes: object key order, and each number's
//! source text. Python wrote the file with `json.dumps`, so a number's text
//! is already Python's `repr`, and re-emitting it keeps `--json` byte-equal.

/// The registry file, as committed.
pub const REGISTRY: &str = include_str!("../registry/registry.json");

/// A JSON value. Objects keep their key order; numbers keep their text.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(String),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    /// The value of `key` in an object.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Python truthiness for the values the registry holds.
    pub fn truthy(&self) -> bool {
        match self {
            Json::Null => false,
            Json::Bool(value) => *value,
            Json::Number(text) => text
                .trim_start_matches('-')
                .bytes()
                .any(|b| b.is_ascii_digit() && b != b'0'),
            Json::Str(text) => !text.is_empty(),
            Json::Array(items) => !items.is_empty(),
            Json::Object(pairs) => !pairs.is_empty(),
        }
    }
}

/// Parses one JSON document.
pub fn parse(text: &str) -> Result<Json, String> {
    let mut reader = Reader {
        bytes: text.as_bytes(),
        at: 0,
    };
    let value = reader.value()?;
    reader.space();
    if reader.at != reader.bytes.len() {
        return Err(format!("trailing data at byte {}", reader.at));
    }
    Ok(value)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while self
            .bytes
            .get(self.at)
            .is_some_and(|b| matches!(b, b' ' | b'\n' | b'\r' | b'\t'))
        {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.peek() == Some(byte) {
            self.at += 1;
            Ok(())
        } else {
            Err(format!("expected {:?} at byte {}", byte as char, self.at))
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(format!("bad literal at byte {}", self.at))
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.space();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => self.string().map(Json::Str),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'n') => self.literal("null", Json::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(format!("unexpected input at byte {}", self.at)),
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|b| matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
        {
            self.at += 1;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).map_err(|_| "bad number")?;
        Ok(Json::Number(text.to_owned()))
    }

    fn array(&mut self) -> Result<Json, String> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.space();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(format!("bad array at byte {}", self.at)),
            }
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        self.expect(b'{')?;
        let mut pairs = Vec::new();
        self.space();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(Json::Object(pairs));
        }
        loop {
            self.space();
            let key = self.string()?;
            self.space();
            self.expect(b':')?;
            pairs.push((key, self.value()?));
            self.space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Json::Object(pairs));
                }
                _ => return Err(format!("bad object at byte {}", self.at)),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let digits = self
            .bytes
            .get(self.at..self.at + 4)
            .and_then(|d| std::str::from_utf8(d).ok())
            .ok_or("short \\u escape")?;
        let code = u32::from_str_radix(digits, 16).map_err(|_| "bad \\u escape")?;
        self.at += 4;
        Ok(code)
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let start = self.at;
            while self.peek().is_some_and(|b| b != b'"' && b != b'\\') {
                self.at += 1;
            }
            out.push_str(
                std::str::from_utf8(&self.bytes[start..self.at]).map_err(|_| "bad UTF-8")?,
            );
            match self.peek() {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.at += 1;
                    let escape = self.peek().ok_or("unterminated escape")?;
                    self.at += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let high = self.hex4()?;
                            let code = if (0xD800..0xDC00).contains(&high)
                                && self.bytes[self.at..].starts_with(b"\\u")
                            {
                                self.at += 2;
                                let low = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&low) {
                                    return Err("unpaired surrogate".into());
                                }
                                0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00)
                            } else {
                                high
                            };
                            out.push(char::from_u32(code).ok_or("lone surrogate")?);
                        }
                        _ => return Err(format!("bad escape at byte {}", self.at)),
                    }
                }
                _ => return Err("unterminated string".into()),
            }
        }
    }
}

/// The parsed registry: public rows, CLI constraints and help pages.
pub struct Registry {
    pub(crate) exclusive: Json,
    pub rows: Vec<Json>,
    pub help: Vec<(String, String)>,
    list_options: Json,
}

/// Options that only the native program has, in one block below the recorded
/// help page (#3053). The recorded text above it stays as it is.
const NATIVE_OPTIONS: &[(&str, &str)] = &[
    (
        "day start",
        "\nnative options:\n  --gate  run alone: update clean checkouts and recall the last work day\n",
    ),
    (
        "teach next",
        "\nnative options:\n  --daily  show the one lesson of your local day\n",
    ),
    (
        "work proofs list",
        "\nnative options:\n  --check DRAFT  give each claim of a draft file a status and a rating\n  --one-to-one   show the manager-review predictions and their misses\n  --week-page    put the last sent update on the week page\n  --prep         write the one-screen page for the next one-to-one\n",
    ),
    (
        "work proofs view",
        "\nnative options:\n  --fill  monthly with --month YYYY-MM: draft the row of that month\n",
    ),
];

impl Registry {
    pub fn load() -> Result<Registry, String> {
        let root = parse(REGISTRY)?;
        let rows = root
            .get("rows")
            .and_then(Json::as_array)
            .ok_or("registry has no rows")?
            .to_vec();
        let mut help = match root.get("help") {
            Some(Json::Object(pairs)) => pairs
                .iter()
                .map(|(k, v)| {
                    v.as_str()
                        .map(|t| (k.clone(), t.to_owned()))
                        .ok_or("help page is not text")
                })
                .collect::<Result<Vec<_>, _>>()?,
            _ => return Err("registry has no help".into()),
        };
        // Native-only reveal. Keep the generated Python registry unchanged.
        if let Some((_, page)) = help.iter_mut().find(|(path, _)| path == "cards next") {
            page.push_str("  --answer ID    show the answer and any explanation after recall\n");
        }
        if let Some((_, page)) = help.iter_mut().find(|(path, _)| path == "exercises list") {
            page.push_str("  --number N    open one exercise without its solution\n");
        }
        for (path, page) in &mut help {
            if let Some((_, block)) = NATIVE_OPTIONS.iter().find(|(name, _)| name == path) {
                page.push_str(block);
            }
        }
        let exclusive = root
            .get("exclusive")
            .ok_or("missing CLI option groups")?
            .clone();
        let list_options = root
            .get("meta")
            .and_then(|m| m.get("list_options"))
            .cloned()
            .unwrap_or(Json::Null);
        Ok(Registry {
            exclusive,
            rows,
            help,
            list_options,
        })
    }

    /// The public "many" field also covers positional lists and does not
    /// distinguish a single value per occurrence from a group of values.
    pub(crate) fn list_mode(&self, command: &str, dest: &str) -> Option<&str> {
        self.list_options.get(command)?.get(dest)?.as_str()
    }

    /// The help text of one parser path ("" for the root).
    pub fn help(&self, path: &str) -> Option<&str> {
        self.help
            .iter()
            .find(|(k, _)| k == path)
            .map(|(_, v)| v.as_str())
    }

    /// The root parser's usage block, as argparse prints it before an error.
    pub fn root_usage(&self) -> Option<String> {
        let page = self.help("")?;
        let end = page.find("\n\n")?;
        Some(format!("{}\n", &page[..end]))
    }
}
