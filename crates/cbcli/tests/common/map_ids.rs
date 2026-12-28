//! Keep the same ID order in flow output, saved files and later $ID arguments.

fn hex_id(before: &str, word: &str) -> bool {
    if word.len() < 8 || !word.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return false;
    }
    let machine = word.len() == 16
        && before
            .strip_suffix('"')
            .and_then(|s| s.trim_end().strip_suffix(':'))
            .is_some_and(|s| s.trim_end().ends_with("\"machine_id\""));
    let item = word.len() == 8
        && [
            "agent-task-",
            "feed-task-",
            "grp-",
            "goal-",
            "memory-",
            "plugin-",
            "notion-",
            "q-",
            "b-",
            "h-",
        ]
        .iter()
        .any(|prefix| {
            before
                .strip_suffix(*prefix)
                .is_some_and(|s| !s.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
        });
    machine
        || item
        || (word.bytes().any(|b| b.is_ascii_digit())
            && word.bytes().any(|b| b.is_ascii_alphabetic()))
}

fn ids(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut offset = 0;
    text.split_inclusive(|ch: char| !ch.is_ascii_alphanumeric())
        .filter_map(move |part| {
            let start = offset;
            offset += part.len();
            let word = part.trim_end_matches(|ch: char| !ch.is_ascii_alphanumeric());
            hex_id(&text[..start], word).then_some((start, word))
        })
}

pub fn first(text: &str) -> Option<&str> {
    ids(text).next().map(|(_, word)| word)
}

#[derive(Default)]
pub struct Ids {
    seen: Vec<String>,
    literals: std::collections::HashSet<String>,
}

impl Ids {
    /// Older answers compare some deterministic item hashes literally.
    /// Keep checking those bytes without taking a numbered slot from later IDs.
    pub fn recorded(answer: &serde_json::Value) -> Self {
        let literals = ids(&answer.to_string())
            .filter(|(_, word)| word.len() == 8 && word.bytes().all(|b| b.is_ascii_digit()))
            .map(|(_, word)| word.to_owned())
            .collect();
        Self {
            literals,
            ..Self::default()
        }
    }

    pub fn mask(&mut self, text: &str) -> String {
        let mut out = String::new();
        let mut from = 0;
        for (start, word) in ids(text) {
            if self.literals.contains(word) {
                continue;
            }
            out.push_str(&text[from..start]);
            let found = self
                .seen
                .iter()
                .position(|id| id == word)
                .unwrap_or_else(|| {
                    self.seen.push(word.into());
                    self.seen.len() - 1
                });
            out += &format!("<id{found}>");
            from = start + word.len();
        }
        out.push_str(&text[from..]);
        out
    }
}
