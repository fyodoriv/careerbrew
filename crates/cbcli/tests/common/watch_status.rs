use super::common::{observe, Home, Side};
use super::oracle;

/// Intentional difference (#3429). A saved pause with no lock owner now
/// reports a stop. Compare every other byte with the recorded answer.
pub(super) fn stopped_status(h: &Home, label: &str) -> String {
    let args = ["day", "watch", "status"];
    let case = oracle::replay_case(h, &args, label);
    let mut direct = observe(h, &args, &Side::Native);
    let stdout = direct.stdout.clone();
    let reason = "No process holds the watcher lock. Run `careerbrew day watch on` to restart it. This also ends the pause.\n";
    let (status, rest) = stdout.split_once('\n').expect("watch status line");
    assert!(status.contains(": stopped  "), "{stdout}");
    let recorded = status.replacen(": stopped  ", ": paused  ", 1);
    let rest = rest
        .strip_prefix(reason)
        .expect("restart advice after status");
    direct.stdout = format!("{recorded}\n{rest}");
    oracle::compare(&case, &direct, true, label);
    stdout
}
