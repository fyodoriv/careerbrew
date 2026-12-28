//! Focus explanation formatting shared by the priority component.

use crate::{field, python_float, python_g, text};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub fn blocks() -> Value {
    json!({
        "now": "minute", "today": "minute", "week": "minute", "month": "minute",
        "quarter": "day", "year": "day", "company": "day", "tomorrow": "minute", "stale": "day"
    })
}

pub fn due_text(days: i64) -> String {
    if days < 0 {
        format!(
            "overdue by {} day{}",
            -days,
            if days == -1 { "" } else { "s" }
        )
    } else if days == 0 {
        "due today".into()
    } else {
        format!("due in {days} day{}", if days == 1 { "" } else { "s" })
    }
}

pub fn task_why(task: &Value, positions: &BTreeMap<String, usize>, total: usize) -> String {
    let parts = &task["parts"];
    let mut dims = crate::strings(field(task, "competencies"));
    if dims.is_empty() {
        dims = crate::strings(field(parts, "ladder_dims"));
    }
    let project = text(field(parts, "project"));
    let area = text(field(parts, "growth_area"));
    let number = |key: &str| parts[key].as_f64().unwrap_or_default();
    let id = text(field(task, "id"));
    let due = field(parts, "due_days").and_then(Value::as_i64);
    Rank {
        score: task["score"].as_f64().unwrap_or_default(),
        impact: number("impact"),
        urgency: number("urgency")
            - if due.is_some_and(|d| d <= 2) {
                3.0
            } else {
                0.0
            },
        due,
        size: number("size_h"),
        promotion: number("bonus"),
        dimensions: &dims,
        project: &project,
        project_bonus: number("project_bonus"),
        project_rank: parts["project_rank"].as_u64().unwrap_or_default() as usize,
        projects: parts["projects"].as_u64().unwrap_or_default() as usize,
        growth: number("growth_bonus"),
        area: &area,
    }
    .explain(positions.get(&id).copied().unwrap_or_default(), total)
}

/// The scored inputs for both the Dashboard and the terminal.
pub struct Rank<'a> {
    pub score: f64,
    pub impact: f64,
    /// Before the near-deadline adjustment.
    pub urgency: f64,
    pub due: Option<i64>,
    pub size: f64,
    pub promotion: f64,
    pub dimensions: &'a [String],
    pub project: &'a str,
    pub project_bonus: f64,
    pub project_rank: usize,
    pub projects: usize,
    pub growth: f64,
    pub area: &'a str,
}

impl Rank<'_> {
    pub fn explain(&self, position: usize, total: usize) -> String {
        let mut terms = format!(
            "impact {} + urgency {}",
            python_g(self.impact),
            python_g(self.urgency)
        );
        if let Some(days) = self.due.filter(|&d| d <= 2) {
            terms.push_str(&format!(" + 3 because it is {}", due_text(days)));
        }
        if self.promotion != 0.0 {
            let names = self.dimensions.join(", ");
            let name = if names.trim().is_empty() {
                "ladder match"
            } else {
                &names
            };
            terms.push_str(&format!(
                " + promotion bonus {} for {name}",
                python_g(self.promotion)
            ));
        }
        if self.project_bonus != 0.0 {
            terms.push_str(&format!(
                " + project bonus {} for {} (priority {} of {})",
                python_g(self.project_bonus),
                self.project,
                self.project_rank,
                self.projects
            ));
        }
        if self.growth != 0.0 {
            let area = if self.area.is_empty() {
                "growth goal"
            } else {
                self.area
            };
            terms.push_str(&format!(
                " + growth bonus {} for {area}",
                python_g(self.growth)
            ));
        }
        format!(
            "score {} = ({terms}) / sqrt({}h); rank {position} of {total} open tasks by value per hour",
            python_float(self.score),python_g(self.size)
        )
    }
}
