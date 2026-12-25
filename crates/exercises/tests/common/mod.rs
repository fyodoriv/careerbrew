//! The interpreter that runs a learner's Python exercise in a test.

use std::path::PathBuf;

/// `python3` from the PATH. A run needs an interpreter, not careerbrew's own
/// environment, so these tests outlive the Python code (#2037).
pub fn interpreter() -> PathBuf {
    PathBuf::from("python3")
}
