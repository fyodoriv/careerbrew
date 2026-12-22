//! Did this thread start a data write?
//!
//! Lifecycle: thread scope. The owner is this module. A server that may hand a
//! request to another handler calls `reset` before it runs the request, and
//! reads `started` before it hands the request on: a second run of a request
//! that already wrote would record it twice. The flag goes away with its
//! thread. Event-log rows are not data and do not set it.

use std::cell::Cell;

thread_local! {
    static STARTED: Cell<bool> = const { Cell::new(false) };
}

/// Forget earlier writes on this thread.
pub fn reset() {
    STARTED.with(|flag| flag.set(false));
}

/// A data write starts now.
pub fn mark() {
    STARTED.with(|flag| flag.set(true));
}

/// Whether a data write started on this thread since `reset`.
pub fn started() -> bool {
    STARTED.with(Cell::get)
}
