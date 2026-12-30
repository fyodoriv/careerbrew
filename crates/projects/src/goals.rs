//! Choose the same study goal for the teacher and the day plan.
use crate::{field, text, truthy};
use chrono::NaiveDate;
use serde_json::Value;

pub fn date_of(goal: &Value) -> Option<String> {
    field(goal, "date")
        .filter(|value| truthy(Some(value)))
        .map(|value| text(Some(value)))
}

/// `_current(queue, today)`.
pub fn current(queue: &[Value], today: NaiveDate) -> Option<Value> {
    let t = today.format("%Y-%m-%d").to_string();
    let mut ahead = queue
        .iter()
        .filter(|goal| date_of(goal).is_some_and(|date| date >= t))
        .collect::<Vec<_>>();
    ahead.sort_by_key(|goal| date_of(goal));
    ahead
        .first()
        .map(|goal| (*goal).clone())
        .or_else(|| queue.iter().find(|goal| date_of(goal).is_none()).cloned())
}

pub(crate) fn first_growth(queue: &[Value]) -> Option<&Value> {
    queue
        .iter()
        .find(|goal| text(field(goal, "kind")) == "grow")
}

/// The goal that drives study: on a corporate machine a `grow` goal wins
/// over no goal, a promotion goal or a custom one.
pub fn pick_study_goal(queue: &[Value], on: NaiveDate) -> careerbrew_setup::Result<Option<Value>> {
    // `not goal`: Python counts an empty goal as none.
    let goal = current(queue, on).filter(|g| g.as_object().is_none_or(|g| !g.is_empty()));
    let weak = goal
        .as_ref()
        .is_none_or(|g| ["promotion", "custom"].contains(&text(field(g, "kind")).as_str()));
    if weak && careerbrew_setup::machine::role()? == "corporate" {
        return Ok(first_growth(queue).cloned().or(goal));
    }
    Ok(goal)
}
