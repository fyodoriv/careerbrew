//! Record terminal comparisons on the pinned console. Replay only the native side.
use crate::common::{self, Home, Observed, Side};
use crate::oracle::{answer, next_case, observed, portable_args, result};
use serde_json::json;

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
