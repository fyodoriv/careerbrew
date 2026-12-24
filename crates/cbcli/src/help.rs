//! Static `--help` from the registry's pre-rendered pages (80 columns).

/// True when argparse would format at 80 columns, the width the registry
/// pages were rendered at: `COLUMNS=80`, or no `COLUMNS` and stdout is not a
/// terminal (argparse then falls back to 80). Any other case goes to Python.
pub fn width_is_80(columns: Option<&str>, stdout_is_terminal: bool) -> bool {
    match columns {
        Some(value) => value == "80",
        None => !stdout_is_terminal,
    }
}

/// `shutil.get_terminal_size().columns`: `COLUMNS`, else the terminal that
/// stdout is, else 80.
pub fn columns(columns: Option<&str>) -> usize {
    if let Some(n) = columns.and_then(|v| v.trim().parse::<usize>().ok()) {
        if n > 0 {
            return n;
        }
    }
    // SAFETY: `TIOCGWINSZ` only fills the zeroed `winsize` it is given.
    let size = unsafe {
        let mut size: libc::winsize = std::mem::zeroed();
        let ok = libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) == 0;
        ok.then_some(size.ws_col)
    };
    size.filter(|n| *n > 0).map_or(80, usize::from)
}

/// The tokens argparse 3.12 may break a usage line between: a bracketed
/// group up to a closer that a space follows, else a word.
fn usage_parts(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let ends = |i: usize| bytes.get(i).is_none_or(u8::is_ascii_whitespace);
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let closer = match bytes[i] {
            b'[' => Some(b']'),
            b'(' => Some(b')'),
            _ => None,
        };
        let group =
            closer.and_then(|c| (i + 1..bytes.len()).find(|&j| bytes[j] == c && ends(j + 1)));
        let end = match group {
            Some(j) => j + 1,
            None => (i..bytes.len()).find(|&j| ends(j)).unwrap_or(bytes.len()),
        };
        out.push(&text[i..end]);
        i = end;
    }
    out
}

fn fill(parts: &[&str], indent: usize, first: Option<usize>, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line: Vec<&str> = Vec::new();
    let start = first.unwrap_or(indent);
    let mut length = start;
    for part in parts {
        // `length` counts the line with its trailing space, so it is one
        // more than argparse's `line_len`.
        if length + part.len() > width && !line.is_empty() {
            lines.push(format!("{}{}", " ".repeat(indent), line.join(" ")));
            line.clear();
            length = indent;
        }
        line.push(part);
        length += part.len() + 1;
    }
    if !line.is_empty() {
        lines.push(format!("{}{}", " ".repeat(indent), line.join(" ")));
    }
    if first.is_some() {
        if let Some(head) = lines.first_mut() {
            head.drain(..indent);
        }
    }
    lines
}

/// `HelpFormatter._format_usage` at `columns`, from the parts of the page
/// rendered at 80. `takes_value` says which flags have a value word.
pub fn usage_at(
    usage: &str,
    prog: &str,
    columns: usize,
    takes_value: impl Fn(&str) -> bool,
) -> Option<String> {
    let body = usage.strip_prefix("usage: ")?.strip_prefix(prog)?;
    let width = columns.saturating_sub(2);
    let parts = usage_parts(body);
    let mut split = 0;
    while let Some(part) = parts.get(split) {
        if part.starts_with("[-") || part.starts_with('(') {
            split += 1;
        } else if part.starts_with('-') {
            split += if takes_value(part) { 2 } else { 1 };
        } else {
            break;
        }
    }
    let (options, words) = parts.split_at(split.min(parts.len()));
    let whole = format!("{prog} {}", parts.join(" "));
    if 7 + whole.trim_end().len() <= width {
        return Some(format!("usage: {}", whole.trim_end()));
    }
    let lines = if 4 * (7 + prog.len()) <= 3 * width {
        let indent = 7 + prog.len() + 1;
        let head = |rest: &[&str]| {
            let mut all = vec![prog];
            all.extend_from_slice(rest);
            fill(&all, indent, Some(7), width)
        };
        if !options.is_empty() {
            let mut lines = head(options);
            lines.extend(fill(words, indent, None, width));
            lines
        } else if !words.is_empty() {
            head(words)
        } else {
            vec![prog.to_owned()]
        }
    } else {
        let mut lines = fill(&parts, 7, None, width);
        if lines.len() > 1 {
            lines = fill(options, 7, None, width);
            lines.extend(fill(words, 7, None, width));
        }
        lines.insert(0, prog.to_owned());
        lines
    };
    Some(format!("usage: {}", lines.join("\n")))
}

/// A help request outside `actions`: the parser path before a lone trailing
/// help flag, or None when the arguments are anything else. A token
/// with whitespace is one argparse choice that no command has, so it goes to
/// Python; joining it would alias a multi-token path.
pub fn path_of(args: &[String]) -> Option<String> {
    let (last, path) = args.split_last()?;
    if !matches!(last.as_str(), "-h" | "--help" | "--he" | "--hel") {
        return None;
    }
    if path.iter().any(|token| {
        token.is_empty() || token.starts_with('-') || token.chars().any(char::is_whitespace)
    }) {
        return None;
    }
    Some(path.join(" "))
}

/// A shortened long flag must have exactly one meaning. The live parser
/// comparison covers the root and group pages, which have no action row.
pub fn page_for<'a>(args: &[String], reg: &'a crate::registry::Registry) -> Option<&'a str> {
    let path = path_of(args)?;
    let page = reg.help(&path)?;
    let flag = args.last()?.as_str();
    if matches!(flag, "--he" | "--hel") {
        let key = path.replace(' ', ".");
        if let Some(row) = reg
            .rows
            .iter()
            .find(|r| r.get("name").and_then(|n| n.as_str()) == Some(&key))
        {
            let args = row.get("args")?.as_array()?;
            if args
                .iter()
                .filter_map(|arg| arg.get("flag")?.as_str())
                .any(|other| other.starts_with(flag))
            {
                return None;
            }
        }
    }
    Some(page)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{parse, Registry};

    #[test]
    fn a_new_option_can_make_a_help_prefix_ambiguous() {
        let mut reg = Registry::load().unwrap();
        reg.rows = vec![parse(r#"{"name":"demo","args":[{"flag":"--height"}]}"#).unwrap()];
        reg.help = vec![("demo".into(), "page".into())];
        let page = |flag: &str| page_for(&["demo".into(), flag.into()], &reg);
        assert_eq!(page("--he"), None);
        assert_eq!(page("--hel"), Some("page"));
        assert_eq!(page("--help"), Some("page"));
    }
}
