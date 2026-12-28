//! #101: native `work collect` counts what each source returned.
mod common;

use common::*;

const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");
const SOURCES: (&str, &str) = (
    "work/sources.yaml",
    "sources:\n- kind: gh\n  author: first\n- kind: gh\n  author: second\n",
);
/// `gh search prs --author <name>` answers from `<name>.json`, or fails.
const GH: &str = "cat \"$(dirname \"$0\")/$4.json\" 2>/dev/null || exit 1";

fn answer(home: &Home, author: &str, numbers: &[u32]) {
    let rows: Vec<String> = numbers
        .iter()
        .map(|n| {
            format!(
                r#"{{"number":{n},"title":"synthetic {n}","url":"https://example.test/o/r/pull/{n}","createdAt":"2026-11-10T00:00:00Z","closedAt":"","state":"open","repository":{{"nameWithOwner":"o/r"}},"isDraft":false}}"#
            )
        })
        .collect();
    let file = home._dir.path().join(format!("fake-bin/{author}.json"));
    std::fs::write(file, format!("[{}]", rows.join(","))).unwrap();
}

fn run(home: &Home, args: &[&str]) -> (Option<i32>, String) {
    let mut command = std::process::Command::new(BIN);
    command.args(args);
    base(&mut command, home);
    let output = command.output().unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

/// The lines that count sources, in order.
fn counted(stdout: &str) -> Vec<&str> {
    stdout
        .lines()
        .filter(|line| line.starts_with("source ") || line.starts_with("warning: "))
        .collect()
}

fn latest_sources(home: &Home) -> serde_json::Value {
    let (code, out) = run(home, &["report", "latest", "--json"]);
    assert_eq!(code, Some(0), "{out}");
    serde_json::from_str::<serde_json::Value>(&out).unwrap()["sources"].take()
}

#[test]
fn work_collect_counts_each_source_and_warns_on_a_smaller_total() {
    strict("2026-11-20T09:00:00");
    let mut h = prepare_setup(&Setup {
        id: "collect-101",
        cli: &[],
        files: &[ZONE, PLAIN, SOURCES],
    });
    fake_tools(&mut h, &[("gh", GH)]);

    // A repeated id is new only for the first source that returns it.
    answer(&h, "first", &[1, 2]);
    answer(&h, "second", &[2, 3]);
    let (code, out) = run(&h, &["work", "collect"]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(
        counted(&out),
        ["source gh: 2 new, 2 total", "source gh#2: 1 new, 2 total"]
    );
    assert_eq!(
        latest_sources(&h),
        serde_json::json!([
            {"id": "gh", "new": 2, "total": 2},
            {"id": "gh#2", "new": 1, "total": 2},
        ])
    );

    // A smaller total warns and keeps exit code 0, though the other grows.
    answer(&h, "first", &[1]);
    answer(&h, "second", &[2, 3, 4]);
    let (code, out) = run(&h, &["work", "collect"]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(
        counted(&out),
        [
            "source gh: 0 new, 1 total",
            "source gh#2: 1 new, 3 total",
            "warning: fewer items than at the last collect: gh (1, was 2)",
        ]
    );

    // A failed source has no counts and keeps its last total.
    std::fs::remove_file(h._dir.path().join("fake-bin/second.json")).unwrap();
    let (code, out) = run(&h, &["work", "collect"]);
    assert_eq!(code, Some(1), "{out}");
    assert_eq!(
        counted(&out),
        ["source gh: 0 new, 1 total", "source gh#2: failed"]
    );
    assert_eq!(
        latest_sources(&h)[1],
        serde_json::json!({"id": "gh#2", "failed": true})
    );

    answer(&h, "second", &[]);
    let (code, out) = run(&h, &["work", "collect"]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(
        counted(&out).last(),
        Some(&"warning: fewer items than at the last collect: gh#2 (0, was 3)")
    );
}

/// The replay comparison drops only what #101 added.
#[test]
fn the_replay_filter_keeps_every_other_byte() {
    let before = "{\n \"run\": \"work-collect\",\n \"seq\": 1,\n \"status\": \"ok\"\n}";
    for list in ["[]", "[\n  {\n   \"id\": \"gh\"\n  }\n ]"] {
        let after = before.replace("1,\n", &format!("1,\n \"sources\": {list},\n"));
        assert_eq!(without_source_counts(&after), before);
    }
    let kept = "evidence: 0 new, 0 total, 1 source error(s)\n  source error gh: x\n";
    let added = format!("{kept}source gh: failed\nsource git: 1 new, 1 total\n");
    assert_eq!(without_source_counts(&added), kept);
    // Another command keeps its lines and its `sources` key.
    for other in [
        "source gh: failed\nsource git: 1 new, 1 total\n",
        "{\n \"run\": \"day-start\",\n \"sources\": []\n}",
    ] {
        assert_eq!(without_source_counts(other), other);
    }
}
