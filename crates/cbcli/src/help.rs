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
