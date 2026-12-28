//! Record terminal comparisons on the pinned console. Replay only the native side.
use crate::common::{self, Home, Observed, Side};
use crate::oracle::{answer, next_case, observed, portable_args, result};
use serde_json::json;

// Each suite uses the helpers its commands need.
#[allow(dead_code)]
pub fn observe_tty(h: &Home, args: &[&str], side: &Side) -> Observed {
    if matches!(side, Side::Native) {
        return common::native_terminal(h, args);
    }
    let key = format!("tty/{}", next_case());
    let inputs = json!([portable_args(h, args), matches!(side, Side::Console)]);
    let saved = answer(&key, json!([crate::oracle::start(h, args), inputs]), || {
        let output = common::observe_tty(h, args, side);
        json!({"inputs":inputs,"result":result(&output)})
    });
    assert_eq!(saved["inputs"], inputs, "{key}: stale terminal case");
    observed(saved["result"].clone())
}

#[allow(dead_code)]
pub fn assert_same_tty(h: &Home, args: &[&str], label: &str) {
    let key = format!("terminal/{}", next_case());
    let inputs = json!([portable_args(h, args), label]);
    let saved = answer(&key, json!([crate::oracle::start(h, args), inputs]), || {
        let expected = common::observe_tty(h, args, &Side::Python);
        assert_eq!(
            common::observe_tty(h, args, &Side::Console),
            expected,
            "{label}: console"
        );
        json!({"inputs":inputs,"python":result(&expected)})
    });
    assert_eq!(saved["inputs"], inputs, "{key}: stale terminal comparison");
    let direct = observe_tty(h, args, &Side::Native);
    assert_ne!(direct.code, Some(64), "{label}: terminal regression");
    assert_eq!(result(&direct), saved["python"], "{label}: terminal");
}

/// `observe_tty` that answers each `Enter=…) ` prompt with the next reply of
/// the comma-separated list. The recording also holds the console script to
/// the same screen, so a hand-over must leave the terminal to the binary.
#[allow(dead_code)]
pub fn observe_typed(h: &Home, args: &[&str], side: &Side, replies: &str) -> Observed {
    if matches!(side, Side::Native) {
        return common::observe_typed(h, args, side, Some(replies));
    }
    let key = format!("typed/{}", next_case());
    let inputs = json!([portable_args(h, args), replies]);
    let saved = answer(&key, json!([crate::oracle::start(h, args), inputs]), || {
        let output = common::observe_typed(h, args, &Side::Python, Some(replies));
        assert_eq!(
            common::observe_typed(h, args, &Side::Console, Some(replies)),
            output,
            "console"
        );
        json!({"inputs":inputs,"result":result(&output)})
    });
    assert_eq!(saved["inputs"], inputs, "{key}: stale terminal case");
    observed(saved["result"].clone())
}
