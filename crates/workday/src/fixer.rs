//! Decide which stopped restarts need a repair chat.
use crate::restart::State;
pub fn outcome(_state: &State) -> Option<&'static str> {
    None
}
