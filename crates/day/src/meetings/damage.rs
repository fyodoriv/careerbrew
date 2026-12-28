//! Validate calendar structure before a planner or watcher can write.
use super::{configured, field, me_addresses, path, path_text, Canon, Path, Store, FILE};
use careerbrew_vault::damaged::message;

/// Only fixed schema words enter the diagnostic. An external file or
/// subscription is identified by its calendar number, never by its URL.
pub(super) fn component_problem(text: &str, label: &str) -> Option<String> {
    let (line, key) = components(text, false)?;
    Some(message(
        label,
        &format!("line {line}"),
        &format!("invalid calendar component at key {key}"),
        "restore it from a backup",
    ))
}

fn components(text: &str, web_subscription: bool) -> Option<(usize, &'static str)> {
    // A byte-order mark belongs to the export. Check its structure here
    // and let the calendar reader report its usual parsing note.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines = careerbrew_sources::calendar::numbered_lines(text).collect::<Vec<_>>();
    if !web_subscription
        && !lines.iter().any(|(_, line)| {
            line.trim_end().eq_ignore_ascii_case("END:VCALENDAR")
                || line.trim_end().eq_ignore_ascii_case("BEGIN:VCARD")
        })
    {
        return None;
    }
    let mut stack = Vec::<(String, usize)>::new();
    let mut closed = false;
    let mut trailing = None;
    let mut problem = None;
    for (n, raw) in lines {
        let (head, value) = raw.split_once(':').unwrap_or((&raw, ""));
        let key = head.split(';').next()?.trim();
        let value = value.trim().to_ascii_uppercase();
        if key.eq_ignore_ascii_case("BEGIN") {
            if web_subscription && value == "VCALENDAR" && !stack.is_empty() {
                return Some((n, "BEGIN"));
            }
            if value == "VCARD" {
                return Some((n, "BEGIN"));
            }
            if closed {
                trailing.get_or_insert(n);
            }
            if value.is_empty()
                || (value == "VEVENT" && stack.last().is_some_and(|p| p.0 != "VCALENDAR"))
            {
                problem.get_or_insert(n);
            }
            stack.push((value, n));
        } else if key.eq_ignore_ascii_case("END") {
            let open = stack.pop();
            if value == "VCALENDAR" {
                if let Some(line) = problem {
                    return Some((line, "BEGIN"));
                }
                if let Some((kind, line)) = open {
                    if kind != "VCALENDAR" {
                        return Some((line, "BEGIN"));
                    }
                    // Closing an inner calendar leaves the outer one open.
                    if stack.is_empty() {
                        closed = true;
                        // Keep the reader's existing two-complete-calendar note.
                        trailing = None;
                    }
                } else {
                    return Some((n, "END"));
                }
            } else if open.is_none_or(|(kind, _)| kind != value) {
                return Some((n, "END"));
            }
        } else if closed && stack.is_empty() {
            return Some((n, "END"));
        }
    }
    if web_subscription {
        if let Some((_, line)) = stack.first() {
            return Some((*line, "BEGIN"));
        }
    }
    trailing.map(|line| (line, "BEGIN"))
}

pub fn local_problem(store: &Store, root: &Path, home: &Path) -> Option<String> {
    let rows = configured(store, root)?;
    for (i, row) in rows.iter().enumerate() {
        if !matches!(field(row,"kind"),Some(Canon::Str(kind)) if kind=="ics") {
            continue;
        }
        if careerbrew_projects::views::truthy(field(row, "path")) && path(row).is_none() {
            let record = crate::saved_inputs::Record::read(store, root, FILE)?;
            return Some(record.problem(
                "calendars",
                i,
                "path",
                "key path must be text",
                "write the path to an ICS file as text",
            ));
        }
        let me = field(row, "me");
        if me_addresses(me).is_none() {
            let record = crate::saved_inputs::Record::read(store, root, FILE)?;
            return Some(record.problem(
                "calendars",
                i,
                "me",
                "key me needs addresses",
                "write me as a list of email addresses",
            ));
        }
        let Some(file) = path(row) else { continue };
        let Some(Ok(text)) = path_text(file, home) else {
            continue;
        };
        let expanded = careerbrew_vault::keyfile::expand_user(file, home).ok()?;
        let label = format!("{FILE}, item {}", i + 1);
        let name = expanded
            .strip_prefix(root)
            .ok()
            .and_then(Path::to_str)
            .unwrap_or(&label);
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if let Some(error) = component_problem(&text, name) {
            return Some(error);
        }
    }
    None
}

thread_local! {
    // One command or HTTP request per thread. Cleared on entry and consumed
    // at the response boundary, including on a failed calendar fetch.
    static PROBLEM: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

pub fn take_problem() -> Option<String> {
    PROBLEM.with(|slot| slot.take())
}

pub(super) fn check(problem: Option<String>) -> Option<()> {
    if let Some(error) = problem {
        PROBLEM.with(|slot| {
            slot.borrow_mut().get_or_insert(error);
        });
        return None;
    }
    Some(())
}

pub(super) fn subscription(text: &str, index: usize, kept: bool) -> Option<()> {
    if kept {
        return Some(());
    }
    check(component_problem(
        text,
        &format!("{FILE}, item {}", index + 1),
    ))
}

/// Only the configuration position and fixed schema words reach the page.
/// A parser without a location cannot tell us which property failed.
fn web_note(index: usize, detail: &str) -> String {
    let item = index + 1;
    format!("item {item}{detail}. Subscribe again or remove item {item} from {FILE}.")
}

pub(super) fn unreadable(index: usize, class: &'static str) -> String {
    web_note(index, &format!(" could not be read ({class})"))
}

pub(super) fn web_problem(text: &str, index: usize) -> Option<String> {
    let (line, key) = components(text, true)?;
    Some(web_note(
        index,
        &format!(", line {line}: invalid calendar component at key {key}"),
    ))
}

pub fn is_subscription_note(note: &str) -> bool {
    note.starts_with("item ") && note.ends_with(" from day/calendars.yaml.")
}

/// Events carry a failure class, never the repair shown on the page.
pub fn event_fields(note: &str) -> Option<(&str, &str)> {
    if is_subscription_note(note) {
        let class = note
            .split_once(" could not be read (")
            .and_then(|(_, rest)| rest.split_once(')'))
            .map_or("ValueError", |(class, _)| class);
        Some(("ics", class))
    } else {
        note.split_once(": ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_events_keep_only_the_source_and_error_class() {
        let note = web_problem("BEGIN:VCALENDAR\nEND:VEVENT\nEND:VCALENDAR\n", 1).unwrap();
        assert_eq!(event_fields(&note), Some(("ics", "ValueError")));
        assert_eq!(
            event_fields(&unreadable(0, "URLError")),
            Some(("ics", "URLError"))
        );
        assert_eq!(event_fields("graph: OSError"), Some(("graph", "OSError")));
    }
}
