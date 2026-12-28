//! #3146: a command keeps the whole text and both items, or refuses with the
//! limit before it saves. Synthetic data only.
mod port_home;

use port_home::Home;
use serde_json::{json, Value};

const NOW: &str = "2026-10-20T09:00:00";
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");

fn home(files: &[(&str, &str)]) -> Home {
    let mut all = vec![SETTINGS];
    all.extend_from_slice(files);
    Home::new(&all)
}

/// `length` characters that end with `tail`.
fn long(length: usize, tail: &str) -> String {
    format!("{} {tail}", "a".repeat(length - tail.len() - 1))
}

#[test]
fn an_approval_is_never_saved_with_a_part_of_its_note() {
    let home = home(&[]);
    let detail = long(4100, "Never on production.");
    let ask = ["approvals", "request", "Ship it", "--detail", &detail];
    home.ok(NOW, &ask);
    let pending = home.read("approvals.json");
    assert!(pending.contains("Never on production."), "{pending}");
    let saved: Value = serde_json::from_str(&pending).unwrap();
    let id = saved[0]["id"].as_str().unwrap();

    let note = long(1018, "Only on staging.");
    let decide = |note: &str| {
        let args = ["approvals", "decide", id, "approved", "--note", note];
        home.tty(NOW, &[], &args)
    };
    let (code, said) = decide(&note);
    assert_eq!(code, 2, "{said}");
    assert!(
        said.contains("1018 characters; the limit is 1000"),
        "{said}"
    );
    assert_eq!(home.read("approvals.json"), pending);

    let fits = long(1000, "Only on staging.");
    let (code, said) = decide(&fits);
    assert_eq!(code, 0, "{said}");
    let after = home.read("approvals.json");
    let after: Value = serde_json::from_str(&after).unwrap();
    assert_eq!(after[0]["note"], json!(fits));
}
