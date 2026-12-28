//! Locations in saved records. Only schema labels belong in diagnostics.
use yaml_rust2::parser::{Event, Parser};

/// Pass a data-relative file, a location such as "line 2" or "item 1, key due",
/// and fixed descriptions. Never interpolate record contents.
pub fn message(file: &str, place: &str, wrong: &str, fix: &str) -> String {
    file_message(&format!("{file}, {place}"), wrong, fix)
}

/// A read error affects the whole file, before any line or item is available.
pub fn file_message(file: &str, wrong: &str, fix: &str) -> String {
    format!("error: {file}: {wrong} (fix: {fix}). Nothing was changed.")
}

/// What a command that only shows says about a folder it cannot list. An
/// absent folder is an empty one.
pub fn unlisted(root: &std::path::Path, folder: &str) -> Option<String> {
    let error = std::fs::read_dir(root.join(folder)).err()?;
    if error.kind() == std::io::ErrorKind::NotFound {
        return None;
    }
    let message = file_message(
        folder,
        "this folder cannot be listed",
        "give yourself permission to list it",
    );
    Some(message.trim_start_matches("error: ").to_owned())
}

/// Find a one-based key line. Sequence indexes are zero-based decimal strings.
/// JSON Lines paths start with the index among nonblank records. Use an item
/// number instead for one-line JSON, sealed records or a missing key.
pub fn line_of(text: &str, format: &str, path: &[&str]) -> Option<usize> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match format.to_ascii_lowercase().as_str() {
        "jsonl" | "ndjson" | "json lines" => {
            let (index, keys) = path.split_first()?;
            let (line, record) = text
                .lines()
                .enumerate()
                .filter(|(_, row)| !row.trim().is_empty())
                .nth(index.parse().ok()?)?;
            if !keys.is_empty() {
                locate(record, keys)?;
            }
            Some(line + 1)
        }
        "json" if text.lines().count() <= 1 => None,
        "json" | "yaml" | "yml" => locate(text, path),
        _ => None,
    }
}

// JSON objects and arrays use YAML flow syntax. Walk parser marks rather
// than searching for key text, which may also occur in comments or values.
fn locate(text: &str, path: &[&str]) -> Option<usize> {
    let mut parser = Parser::new_from_str(text);
    for expected in [Event::StreamStart, Event::DocumentStart] {
        if parser.next_token().ok()?.0 != expected {
            return None;
        }
    }
    let mut found = None;
    visit(&mut parser, Some(path), 0, &mut found)?;
    found
}

fn visit(
    parser: &mut Parser<impl Iterator<Item = char>>,
    path: Option<&[&str]>,
    depth: usize,
    found: &mut Option<usize>,
) -> Option<()> {
    if depth > 128 {
        return None;
    }
    let (event, mark) = parser.next_token().ok()?;
    if path.is_some_and(|p| p.is_empty()) {
        *found = Some(mark.line());
    }
    let target = path.and_then(|p| p.split_first());
    match event {
        Event::MappingStart(..) => {
            while !matches!(parser.peek().ok()?.0, Event::MappingEnd) {
                let (Event::Scalar(key, ..), at) = parser.next_token().ok()? else {
                    return None;
                };
                let rest = target
                    .filter(|(name, _)| **name == key)
                    .map(|(_, rest)| rest);
                if rest.is_some() {
                    // Last occurrence wins, including a key whose value starts later.
                    *found = rest.filter(|p| p.is_empty()).map(|_| at.line());
                }
                visit(parser, rest.filter(|p| !p.is_empty()), depth + 1, found)?;
            }
            parser.next_token().ok()?;
        }
        Event::SequenceStart(..) => {
            let index = target.and_then(|(name, _)| name.parse::<usize>().ok());
            let mut i = 0;
            while !matches!(parser.peek().ok()?.0, Event::SequenceEnd) {
                let rest = target.filter(|_| index == Some(i)).map(|(_, rest)| rest);
                visit(parser, rest, depth + 1, found)?;
                i += 1;
            }
            parser.next_token().ok()?;
        }
        Event::Scalar(..) | Event::Alias(_) => {}
        _ => return None,
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_has_one_repair_and_no_record_contents() {
        assert_eq!(
            message("tasks.json", "item 3, key due", "due must be a date", "write the date as 2026-12-31"),
            "error: tasks.json, item 3, key due: due must be a date (fix: write the date as 2026-12-31). Nothing was changed."
        );
    }

    #[test]
    fn keys_follow_their_parent_and_item() {
        let yaml = "# due:\ntasks:\n  - due: null\n  - title: 'due:'\n    'due':\n      - bad\n";
        assert_eq!(line_of(yaml, "yaml", &["tasks", "1", "due"]), Some(5));
        assert_eq!(line_of(yaml, "yaml", &["tasks", "0", "title"]), None);
        assert_eq!(line_of("key: 1\nkey: 2", "yaml", &["key"]), Some(2));
        let json = "{\n\"tasks\": [{\"due\":0}, {\n\"due\": []}]}";
        assert_eq!(line_of(json, "json", &["tasks", "1", "due"]), Some(3));
        assert_eq!(line_of("{\"due\":1}\n", "json", &["due"]), None);
    }

    #[test]
    fn json_lines_count_physical_lines_and_skip_blank_records() {
        let rows = "{\"id\":1}\r\n\r\n{\"id\":2}\n{";
        assert_eq!(line_of(rows, "jsonl", &["1", "id"]), Some(3));
        assert_eq!(line_of(rows, "jsonl", &["2"]), Some(4));
        assert_eq!(line_of(rows, "jsonl", &["3"]), None);
    }
}
