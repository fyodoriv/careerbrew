//! A web read names the one cause of its refusal (#2268).
use std::cell::Cell;

thread_local! {
    /// The ledger row of the current request, by a part of its sentence.
    /// Owner: this module. Scope: one server thread; `server::serve_one`
    /// clears it before each request and takes it when no handler answered.
    static ROW: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// A refusal site names its own ledger row, as in `return blame(part)`. Use
/// it only where the `None` reaches the server: no caller may recover.
pub(crate) fn blame<T>(part: &'static str) -> Option<T> {
    ROW.set(Some(part));
    None
}

/// The named row, which this call forgets.
pub(crate) fn take() -> Option<&'static str> {
    ROW.take()
}
