//! Checkup prints one redacted line at a time, after it saves its results.
//! Match Python's stdout codec without changing the UTF-8 report on disk.
use encoding_rs::Encoding;
use std::borrow::Cow;

pub(crate) struct Output {
    codec: Codec,
    errors: String,
}

enum Codec {
    Utf8,
    Single(u32),
    Legacy(&'static Encoding),
}

fn escape(c: char) -> String {
    match u32::from(c) {
        n @ 0..=255 => format!("\\x{n:02x}"),
        n @ 256..=65535 => format!("\\u{n:04x}"),
        n => format!("\\U{n:08x}"),
    }
}

impl Output {
    pub(crate) fn current() -> Option<Self> {
        let get = |key| std::env::var(key).ok().filter(|s| !s.is_empty());
        let io = get("PYTHONIOENCODING").unwrap_or_default();
        let (name, errors) = io.split_once(':').unwrap_or((&io, "strict"));
        let locale = get("LC_ALL")
            .or_else(|| get("LC_CTYPE"))
            .or_else(|| get("LANG"));
        let name = if name.is_empty() {
            match (get("PYTHONUTF8").as_deref(), locale.as_deref()) {
                (Some("1"), _) => "utf8",
                (Some("0"), Some("C" | "POSIX")) => "ascii",
                (_, Some(locale)) => locale.split_once('.').map_or("utf8", |(_, s)| s),
                _ => "utf8",
            }
        } else {
            name
        };
        let codec = match name.to_ascii_lowercase().replace(['_', '-'], "").as_str() {
            "utf8" | "u8" | "cp65001" => Codec::Utf8,
            "ascii" | "usascii" | "646" | "ansix3.41968" => Codec::Single(128),
            "latin1" | "latin" | "iso88591" | "l1" | "8859" => Codec::Single(256),
            _ => Codec::Legacy(
                Encoding::for_label(name.as_bytes()).filter(|e| e.is_ascii_compatible())?,
            ),
        };
        Some(Self {
            codec,
            errors: errors.to_owned(),
        })
    }

    /// Transform one print call atomically. A strict error discards the
    /// entire line, but earlier calls have already reached stdout.
    pub(crate) fn line(&self, text: &str) -> Result<String, String> {
        if text.is_ascii() || matches!(self.codec, Codec::Utf8) {
            return Ok(text.to_owned());
        }
        let fits = |c: char| match self.codec {
            Codec::Single(limit) => u32::from(c) < limit,
            Codec::Legacy(e) => !e.encode(c.encode_utf8(&mut [0; 4])).2,
            Codec::Utf8 => true,
        };
        let mut result = String::new();
        let mut chars = text.chars().enumerate();
        while let Some((start, c)) = chars.next() {
            if fits(c) {
                result.push(c);
                continue;
            }
            match self.errors.as_str() {
                "ignore" => (),
                "replace" => result.push('?'),
                "backslashreplace" => result.push_str(&escape(c)),
                "xmlcharrefreplace" => result.push_str(&format!("&#{};", u32::from(c))),
                _ => {
                    let end = start + chars.take_while(|(_, c)| !fits(*c)).count();
                    let at = if end == start {
                        format!("character '{}' in position {start}", escape(c))
                    } else {
                        format!("characters in position {start}-{end}")
                    };
                    let (codec, reason) = match self.codec {
                        Codec::Single(128) => ("ascii", "ordinal not in range(128)"),
                        Codec::Single(_) => ("latin-1", "ordinal not in range(256)"),
                        _ => ("charmap", "character maps to <undefined>"),
                    };
                    return Err(format!("'{codec}' codec can't encode {at}: {reason}"));
                }
            }
        }
        Ok(result)
    }
}

/// The CLI outcome holds text. Encode it only at the binary's write boundary.
pub fn bytes(text: &str) -> Cow<'_, [u8]> {
    match Output::current().map(|output| output.codec) {
        Some(Codec::Single(256)) => Cow::Owned(text.chars().map(|c| c as u8).collect()),
        Some(Codec::Legacy(e)) => e.encode(text).0,
        _ => Cow::Borrowed(text.as_bytes()),
    }
}
