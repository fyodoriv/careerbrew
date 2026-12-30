//! Native command contract for "work.teacher" (US-3161).
mod common;

#[test]
fn without_a_goal_only_the_setup_command_is_printed() {
    common::strict("2026-12-30T12:00:00");
    let home = common::prepare_setup(&common::Setup {
        id: "work-teacher-no-goal",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let output = common::native_command(&home, &["work", "teacher"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(
        text.contains("careerbrew goals set") && text.contains("--kind grow"),
        "{text}"
    );
    assert!(!home.data.join("teach/daily.json").exists());
}
