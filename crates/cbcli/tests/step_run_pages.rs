//! A command with a run page refuses before its first write when the page
//! files cannot be written (issue #1279).
mod common;
use common::{observe, restore, Setup, Side};

#[test]
fn a_blocked_page_file_refuses_before_the_first_write() {
    let h = common::prepare_step(
        &Setup {
            id: "run-page-blocked",
            cli: &[],
            files: &[],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            let mut init = std::process::Command::new(common::BIN);
            common::base(&mut init, home);
            let output = init.arg("init").output().unwrap();
            assert!(output.status.success(), "{output:?}");
        },
    );
    let args = ["indie", "review"];
    let open = observe(&h, &args, &Side::Native);
    assert_eq!(open.code, Some(0), "{}", open.stdout);

    let blocked = h._dir.path().join("snap/data/out/reports/latest.html");
    std::fs::create_dir_all(&blocked).unwrap();
    restore(&h);
    let got = observe(&h, &args, &Side::Native);
    assert_eq!(got.code, Some(64), "{}", got.stdout);
    let wrote = got.events.iter().any(|row| row.contains("indie.review"));
    assert!(!wrote, "{:?}", got.events);
}
