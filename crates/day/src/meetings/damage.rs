//! Validate calendar structure before a planner or watcher can write.
use super::{configured, field, me_addresses, path, path_text, Canon, Path, Store, FILE};
use careerbrew_vault::damaged::message;

/// Only fixed schema words enter the diagnostic. An external file or
/// subscription is identified by its calendar number, never by its URL.
pub(super) fn component_problem(text: &str, label: &str) -> Option<String> {
    components(text, label, false)
}

fn components(text: &str, label: &str, web_subscription: bool) -> Option<String> {
    // A byte-order mark belongs to the export. Check its structure here
    // and let the calendar reader report its usual parsing note.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines = careerbrew_sources::calendar::numbered_lines(text).collect::<Vec<_>>();
    if !lines.iter().any(|(_, line)| {
        line.trim_end().eq_ignore_ascii_case("END:VCALENDAR")
            || line.trim_end().eq_ignore_ascii_case("BEGIN:VCARD")
    }) {
        return None;
    }
    let mut stack = Vec::<(String, usize)>::new();
    let mut closed = false;
    let mut trailing = None;
    let mut problem = None;
    let bad = |line: usize, key: &str| {
        message(
            label,
            &format!("line {line}"),
            &format!("invalid calendar component at key {key}"),
            "restore it from a backup",
        )
    };
    for (n, raw) in lines {
        let (head, value) = raw.split_once(':').unwrap_or((&raw, ""));
        let key = head.split(';').next()?.trim();
        let value = value.trim().to_ascii_uppercase();
        if key.eq_ignore_ascii_case("BEGIN") {
            // Python can read nested calendars. Only a web subscription
            // requires a repair before the reader saves a decision or plan.
            if web_subscription && value == "VCALENDAR" && !stack.is_empty() {
                return Some(bad(n, "BEGIN"));
            }
            if value == "VCARD" {
                return Some(bad(n, "BEGIN"));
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
                    return Some(bad(line, "BEGIN"));
                }
                if let Some((kind, line)) = open {
                    if kind != "VCALENDAR" {
                        return Some(bad(line, "BEGIN"));
                    }
                    // Closing an inner calendar leaves the outer one open.
                    if stack.is_empty() {
                        closed = true;
                        // Keep the reader's existing two-complete-calendar note.
                        trailing = None;
                    }
                } else {
                    return Some(bad(n, "END"));
                }
            } else if open.is_none_or(|(kind, _)| kind != value) {
                return Some(bad(n, "END"));
            }
        } else if closed && stack.is_empty() {
            return Some(bad(n, "END"));
        }
    }
    trailing.map(|line| bad(line, "BEGIN"))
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

pub(super) fn subscription(
    text: &str,
    index: usize,
    mode: super::CalendarRead,
    kept: bool,
) -> Option<()> {
    let web = mode == super::CalendarRead::Web;
    if kept && !web {
        return Some(());
    }
    check(components(
        text,
        &format!("{FILE}, item {}", index + 1),
        web,
    ))
}
