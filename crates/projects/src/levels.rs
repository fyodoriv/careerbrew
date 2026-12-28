//! Which projects matter now (#20). A project with no saved level stays as it
//! was before levels.

/// The order every list shows: focus, no level, background.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Focus,
    #[default]
    Unset,
    Background,
}

impl Level {
    /// The saved `focus` text of a project record.
    pub fn saved(text: Option<&str>) -> Self {
        match text {
            Some("focus") => Self::Focus,
            Some("background") => Self::Background,
            _ => Self::Unset,
        }
    }

    pub fn of(record: &serde_json::Value) -> Self {
        Self::saved(record.get("focus").and_then(serde_json::Value::as_str))
    }
}
