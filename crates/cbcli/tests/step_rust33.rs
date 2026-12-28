//! The `rust-33` native handler (`day budget`, US-139, #170). It lives only in
//! Rust, so these cases check the native output, not a Python twin.
//! Route keys: "day.budget".
mod common;
use common::{observe_current, prepare_setup, restore, strict, Home, Observed, Setup, Side};

const NOW: &str = "2026-11-20T09:00:00";

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    restore(&home);
    home
}

/// Runs on what the call before left, so a save is seen by the next call.
fn run(home: &Home, args: &[&str], code: i32) -> Observed {
    let got = observe_current(home, args, &Side::Native);
    assert_eq!(got.code, Some(code), "{args:?}: {}", got.stdout);
    got
}

fn save<'a>(spent: &'a str, at: &'a str) -> [&'a str; 10] {
    [
        "day",
        "budget",
        "--spent",
        spent,
        "--limit",
        "2000.25",
        "--currency",
        "usd",
        "--at",
        at,
    ]
}

fn stored(got: &Observed) -> bool {
    got.files
        .iter()
        .any(|f| f.starts_with("work/ai-budget.json"))
}

#[test]
fn two_saved_points_show_the_projection_and_one_warning() {
    let home = home("budget-save", &[]);
    let empty = run(&home, &["day", "budget"], 0);
    assert!(
        empty.stdout.contains("no usage saved yet"),
        "{}",
        empty.stdout
    );
    let first = run(&home, &save("0", "2026-11-01"), 0);
    assert!(first.stdout.contains("not enough data"), "{}", first.stdout);
    let second = run(&home, &save("1800", "2026-11-19"), 0);
    assert!(
        second
            .stdout
            .contains("1800.00 of 2000.25 USD spent; projected 2950.00 USD by the end of November"),
        "{}",
        second.stdout
    );
    assert_eq!(second.stdout.matches("cheaper model").count(), 1);
    assert!(stored(&second));
    let shown = run(&home, &["day", "budget", "--json"], 0);
    assert!(shown.stdout.contains("\"over\":true"), "{}", shown.stdout);
    // The amounts stay in the sealed store and on the screen.
    for event in &second.events {
        assert!(!event.contains("2000.25"), "{event}");
        assert!(!event.contains("1800"), "{event}");
    }
    let sealed = std::fs::read(home.data.join("work/ai-budget.json")).unwrap();
    assert!(!String::from_utf8_lossy(&sealed).contains("2000.25"));
}

#[test]
fn a_part_or_a_bad_value_writes_nothing_and_is_not_repeated() {
    let home = home("budget-refused", &[]);
    let part = run(&home, &["day", "budget", "--spent", "77.77"], 2);
    let bad = run(&home, &save("CANARY", "2026-11-19"), 2);
    let later = run(&home, &save("5", "2026-11-25"), 2);
    for got in [&part, &bad, &later] {
        assert!(!stored(got), "{:?}", got.files);
        assert!(got.stdout.contains("US-139"), "{}", got.stdout);
    }
    assert!(!part.stdout.contains("77.77"), "{}", part.stdout);
    assert!(!bad.stdout.contains("CANARY"), "{}", bad.stdout);
}

#[test]
fn a_damaged_file_is_named_and_left_as_it_is() {
    const DAMAGED: (&str, &str) = ("work/ai-budget.json", "{\"points\": 3}\n");
    let home = home("budget-damaged", &[(".plaintext", ""), DAMAGED]);
    let shown = run(&home, &["day", "budget"], 2);
    assert!(
        shown.stdout.contains("careerbrew data edit"),
        "{}",
        shown.stdout
    );
    run(&home, &save("5", "2026-11-19"), 2);
    assert_eq!(
        std::fs::read_to_string(home.data.join(DAMAGED.0)).unwrap(),
        DAMAGED.1
    );
}

/// A save waits for the file lock that `day start` holds while it notes a
/// warning, so neither write drops the other.
#[test]
fn a_save_waits_for_the_budget_lock() {
    let home = home("budget-lock", &[(".plaintext", "")]);
    run(&home, &save("10", "2026-11-18"), 0);
    let file = home.data.join("work/ai-budget.json");
    let before = std::fs::read_to_string(&file).unwrap();
    let lock =
        careerbrew_vault::lock::acquire_exact(&careerbrew_vault::lock::lock_path(&file)).unwrap();
    let mut child = common::native_command(&home, &save("20", "2026-11-19"))
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_secs(3));
    assert!(child.try_wait().unwrap().is_none(), "the save did not wait");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    drop(lock);
    assert!(child.wait().unwrap().success());
    let after = std::fs::read_to_string(&file).unwrap();
    assert_eq!(after.matches("\"at\"").count(), 2, "{after}");
}
