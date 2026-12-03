//! The rest of `work project absorb` (rust-29n, #452): a ref with spaces
//! around it (`research.detect` strips it first), and the `ReadError` line
//! `detect` raises for a ref it cannot tell ("cannot tell what 'x' is").

use super::super::rust14::cli_error;
use super::Ctx;
use crate::Outcome;

/// Python's `str.strip()`: Unicode white space and `\x1c`-`\x1f`.
pub(super) fn py_strip(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c))
}

/// `cli.main` on the `ReadError` of `research.detect`: one `cli.error` row
/// (`error=readerror`), `error: cannot tell what <repr> is: ...`, exit 2.
/// None for a ref whose `repr` this port does not write (non-ASCII text).
pub(super) fn read_error(ctx: &Ctx, reference: &str) -> Option<Outcome> {
    let shown = repr(reference)?;
    Some(cli_error(
        ctx,
        "work.project",
        "readerror",
        &format!(
            "cannot tell what {shown} is: give a link, a file path, a task id (t001), a #channel, a ticket key, or owner/repo"
        ),
    ))
}

/// `repr(text)` for ASCII text.
fn repr(text: &str) -> Option<String> {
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

#[cfg(test)]
mod tests {
    #[test]
    fn refs_print_as_python_repr() {
        assert_eq!(super::repr("it's").unwrap(), "\"it's\"");
        assert_eq!(super::repr("a'\"b").unwrap(), "'a\\'\"b'");
        assert_eq!(super::repr("").unwrap(), "''");
    }
}
