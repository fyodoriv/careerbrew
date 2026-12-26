//! A host with a `%xx` code or a letter outside ASCII, as `urllib` sends it
//! (#2327): it decodes the codes, `http.client` puts the decoded text in the
//! `Host` line as Latin-1, and the socket takes the IDNA 2003 name. These are
//! the answers for Latin-1 text; `http.client` refuses any other letter.

use crate::{Result, SourceError};

/// The longest label `encodings.idna` takes.
const LABEL: usize = 63;

fn unencodable(why: &str) -> SourceError {
    SourceError::new("UnicodeEncodeError", why)
}

/// The IDNA name and the port of a decoded `host:port`. `controls` is what
/// `http.client` raises for a space or a control character in it: it differs
/// for a tunnel.
pub(crate) fn peer(netloc: &str, controls: &'static str, default: u16) -> Result<(String, String)> {
    let (host, port) = match netloc.rfind(':') {
        Some(at) if Some(at) > netloc.rfind(']') => (&netloc[..at], &netloc[at + 1..]),
        _ => (netloc, ""),
    };
    let port = match port {
        "" => default.to_string(),
        text => text
            .parse::<u16>()
            .map_err(|_| SourceError::new("InvalidURL", "the port is no number"))?
            .to_string(),
    };
    if host.chars().any(|c| c <= ' ' || c == '\u{7f}') {
        return Err(SourceError::new(controls, "the host holds a control"));
    }
    Ok((host.to_owned(), port))
}

/// The bytes of the `Host` line.
pub(crate) fn line(netloc: &str) -> Result<Vec<u8>> {
    let bytes = netloc
        .chars()
        .map(|c| u8::try_from(c).map_err(|_| unencodable("the host is not Latin-1")))
        .collect::<Result<Vec<_>>>()?;
    if bytes.iter().any(|byte| matches!(byte, b'\r' | b'\n')) {
        return Err(SourceError::new("ValueError", "invalid header value"));
    }
    Ok(bytes)
}

/// What the `idna` codec of Python 3.12 raises.
fn uncodable(why: &str) -> SourceError {
    SourceError::new("UnicodeError", why)
}

/// `host.encode("idna")`.
pub(crate) fn idna(host: &str) -> Result<String> {
    let count = host.split('.').count();
    let mut labels = Vec::with_capacity(count);
    for (at, label) in host.split('.').enumerate() {
        let name = if label.is_ascii() {
            label.to_owned()
        } else {
            let prepared = nameprep(label)?;
            let name = if prepared.is_ascii() {
                prepared
            } else if prepared.starts_with("xn--") {
                return Err(uncodable("the label starts with the ACE prefix"));
            } else {
                let coded = idna::punycode::encode_str(&prepared)
                    .ok_or_else(|| uncodable("the label cannot be coded"))?;
                format!("xn--{coded}")
            };
            if name.is_empty() {
                return Err(uncodable("label empty"));
            }
            name
        };
        // Only the last label may be empty: the name ends with a dot.
        if name.is_empty() && at + 1 < count {
            return Err(uncodable("label empty"));
        }
        if name.len() > LABEL {
            return Err(uncodable("label too long"));
        }
        labels.push(name);
    }
    Ok(labels.join("."))
}

/// `encodings.idna.nameprep` of a Latin-1 label.
fn nameprep(label: &str) -> Result<String> {
    let mut out = String::new();
    for c in label.chars() {
        match c {
            // U+FFFD stands for bytes that are not UTF-8; `nameprep` refuses it.
            '\u{80}'..='\u{9f}' | '\u{fffd}' => return Err(uncodable("invalid character")),
            '\u{a0}' => out.push(' '),
            '\u{a8}' => out.push_str(" \u{308}"),
            '\u{aa}' => out.push('a'),
            '\u{ad}' => {}
            '\u{af}' => out.push_str(" \u{304}"),
            '\u{b2}' => out.push('2'),
            '\u{b3}' => out.push('3'),
            '\u{b4}' => out.push_str(" \u{301}"),
            '\u{b5}' => out.push('\u{3bc}'),
            '\u{b8}' => out.push_str(" \u{327}"),
            '\u{b9}' => out.push('1'),
            '\u{ba}' => out.push('o'),
            '\u{bc}' => out.push_str("1\u{2044}4"),
            '\u{bd}' => out.push_str("1\u{2044}2"),
            '\u{be}' => out.push_str("3\u{2044}4"),
            '\u{df}' => out.push_str("ss"),
            c => out.extend(c.to_lowercase()),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `str.encode("idna")` of Python 3.13.
    #[test]
    fn a_host_gets_the_name_python_gives_it() {
        for (host, name) in [
            ("b\u{fc}cher.example", "xn--bcher-kva.example"),
            ("B\u{dc}CHER.example", "xn--bcher-kva.example"),
            ("fa\u{df}.example", "fass.example"),
            ("\u{e9}", "xn--9ca"),
            ("a\u{ad}.example", "a.example"),
            ("\u{a0}.example", " .example"),
            ("\u{fc}.", "xn--tda."),
            ("Example.COM.", "Example.COM."),
            ("a/b.example", "a/b.example"),
        ] {
            assert_eq!(idna(host).unwrap(), name, "{host}");
        }
        let long = format!("{}.example", "\u{fc}".repeat(60));
        for host in ["\u{fc}..example", "a..b", "\u{80}.example", "\u{ad}", &long] {
            assert_eq!(idna(host).unwrap_err().class, "UnicodeError", "{host}");
        }
    }
}
