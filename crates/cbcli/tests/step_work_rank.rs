//! Native command contract for "work.rank" (US-3163).
mod common;

#[test]
fn failed_reads_take_priority_over_first_time_setup() {
    common::strict("2026-12-30T12:00:00");
    let home = common::prepare_setup(&common::Setup {
        id: "work-rank-first-read",
        cli: &[],
        files: &[("settings.yaml", "project_priority: [alpha]\n")],
    });
    let input = home.home.join("tasks.json");
    std::fs::write(&input, r#"[{"project":"alpha","error":true}]"#).unwrap();
    let output = common::native_command(&home, &["work", "rank", "--json", "--tasks"])
        .arg(input)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["failed_projects"], serde_json::json!(["alpha"]));
    assert_eq!(report["notice"], "Check warnings before retrying the plan.");
}
