//! A ledger that an older native writer saved with bare dates is repaired once
//! and served without Python (#2109).
mod port_home;

use port_home::Home;

const NOW: &str = "2026-10-20T10:00:00";
const LEDGER: &str = "work/projects.yaml";

#[test]
fn a_bare_saved_due_date_is_repaired_and_served_natively() {
    let home = Home::new(&[("settings.yaml", "timezone: UTC\n")]);
    let add = "work promise add Send-the-synthetic-notes --to Kim --due 2026-10-30";
    home.ok(NOW, &add.split(' ').collect::<Vec<_>>());
    let saved = home.read(LEDGER);
    assert!(saved.contains("due: '2026-10-30'"), "{saved}");
    let quoted = regex::Regex::new(r"'(\d{4}-\d{2}-\d{2})'").unwrap();
    let bare = quoted.replace_all(&saved, "$1").into_owned();
    assert_ne!(bare, saved);

    for command in [
        "work promise list --json",
        "day handoff show --today --json",
    ] {
        home.write(LEDGER, &bare);
        let out = home.ok(NOW, &command.split(' ').collect::<Vec<_>>());
        assert!(out.contains("2026-10-30"), "{command}: {out}");
        assert_eq!(home.read(LEDGER), saved, "{command}");
    }
}
