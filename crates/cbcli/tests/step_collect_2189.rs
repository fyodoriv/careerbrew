//! Pinned Python comparisons for project note text and report order.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/seed.rs"]
mod seed;
#[path = "common/terminal.rs"]
mod terminal;

use common::*;
use oracle::assert_same;
use seed::prepare_setup;
use terminal::assert_same_tty;

const NOW: &str = "2026-11-20T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const COLLECT: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
const NOTES_PROJECT: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  synth:\n    memory: notes/synth.md\n    sources:\n    - kind: repo\n      ref: synth/repo\n",
);
const SYNTH_LOCK: (&str, &str) = (
    "plugins.lock.json",
    r#"{"plugins":{"synth":{"name":"synth","origin":"plugin:synth","exec_allowed":true,"tree_sha256":"0"}}}"#,
);
const SYNTH_MANIFEST: (&str, &str) = (
    "plugins/synth/careerbrew-plugin.yaml",
    "name: synth\nversion: 0.1.0\ndescription: Synthetic.\nprovides:\n  evidence_sources: evidence.yaml\n",
);

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

#[test]
fn work_collect_accepts_report_sequences_written_as_text_or_float() {
    strict(NOW);
    for seq in [r#""7""#, "7.0"] {
        let h = home(
            "rust28b2-collect-report-sequence",
            &[
                ZONE,
                PLAIN,
                SYNTH_LOCK,
                SYNTH_MANIFEST,
                (
                    "plugins/synth/evidence.yaml",
                    "sources:\n- kind: command\n  run: /bin/sh collect.sh\n",
                ),
            ],
        );
        std::fs::write(
            h.data.join("plugins/synth/collect.sh"),
            format!(
                "set -e\n/bin/mkdir -p \"$CAREERBREW_HOME/out/reports\"\n\
                 echo '{{\"run\":\"work-collect\",\"seq\":{seq}}}' > \"$CAREERBREW_HOME/out/reports/work-collect-20261120-090000.json\"\n\
                 echo '{{\"id\":\"a\",\"title\":\"Synthetic design review\"}}'\n"
            ),
        )
        .unwrap();
        let got = observe_current(&h, &["work", "collect"], &Side::Native);
        assert_eq!(got.code, Some(0), "{seq}: {got:?}");
        let latest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(h.data.join("out/reports/latest.json")).unwrap())
                .unwrap();
        assert_eq!(latest["seq"], 8, "{seq}");
        assert_eq!(latest["id"], "work-collect-20261120-090000-8");
    }
}

#[test]
fn work_collect_reads_command_note_fields_like_python() {
    strict(NOW);
    let h = home(
        "rust28b2-collect-note-text",
        &[
            COLLECT,
            PLAIN,
            NOTES_PROJECT,
            SYNTH_LOCK,
            SYNTH_MANIFEST,
            (
                "plugins/synth/evidence.yaml",
                "sources:\n- kind: command\n  run: /bin/cat rows.jsonl\n",
            ),
            (
                "plugins/synth/rows.jsonl",
                concat!(
                    "{\"id\":\"list\",\"title\":\"List link\",\"repo\":\"synth/repo\",\"at\":\"2026-11-19T10:00:00Z\",\"url\":[\"alpha\",true,null,1e-7]}\n",
                    "{\"id\":\"map\",\"title\":\"Map link\",\"repo\":\"synth/repo\",\"at\":20261119,\"url\":{\"z\":1e22,\"a\":false}}\n",
                    "{\"id\":\"true\",\"title\":\"True link\",\"repo\":\"synth/repo\",\"at\":\"2026-11-19\",\"url\":true}\n",
                    "{\"id\":\"zero\",\"title\":\"Zero link\",\"repo\":\"synth/repo\",\"at\":\"2026-11-19\",\"url\":-0.0}\n",
                    "{\"id\":\"cut\",\"title\":\"At the cutoff\",\"repo\":\"synth/repo\",\"at\":\"2026-11-13T09:00:00Z\",\"url\":null}\n",
                    "{\"id\":\"older\",\"title\":\"Before the cutoff\",\"repo\":\"synth/repo\",\"at\":\"2026-11-13T08:59:59Z\"}\n",
                    "{\"id\":\"personal\",\"title\":\"Personal item\",\"repo\":\"synth/repo\",\"at\":\"2026-11-19\",\"personal\":[1]}\n",
                ),
            ),
        ],
    );
    assert_same_tty(&h, &["work", "collect"], "command note text and cutoff");
    let notes = std::fs::read_to_string(h.data.join("notes/synth.md")).unwrap();
    for title in [
        "List link",
        "Map link",
        "True link",
        "Zero link",
        "At the cutoff",
    ] {
        assert!(notes.contains(title), "{notes}");
    }
    for title in ["Before the cutoff", "Personal item"] {
        assert!(!notes.contains(title), "{notes}");
    }
}

#[test]
fn work_collect_reads_reports_created_by_a_source() {
    strict(NOW);
    let h = home(
        "rust28b2-collect-report-created-by-source",
        &[
            ZONE,
            PLAIN,
            SYNTH_LOCK,
            SYNTH_MANIFEST,
            (
                "plugins/synth/evidence.yaml",
                "sources:\n- kind: command\n  run: /bin/sh collect.sh\n",
            ),
            (
                "plugins/synth/collect.sh",
                concat!(
                    "set -e\n",
                    "/bin/mkdir -p \"$CAREERBREW_HOME/out/reports\"\n",
                    "echo '{\"run\":\"work-collect\",\"seq\":7}' > \"$CAREERBREW_HOME/out/reports/work-collect-20261120-090000.json\"\n",
                    "echo '{\"id\":\"a\",\"title\":\"Synthetic design review\"}'\n",
                ),
            ),
        ],
    );
    assert_same(
        &h,
        &["work", "collect"],
        true,
        "report created while collecting",
    );
    let folder = h.data.join("out/reports");
    let latest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(folder.join("latest.json")).unwrap()).unwrap();
    assert_eq!(latest["seq"], 8);
    assert_eq!(latest["id"], "work-collect-20261120-090000-8");

    // Give the source a full second to distinguish the invocation clock
    // from the time the run page receives after the source finishes.
    std::fs::write(
        h.data.join("plugins/synth/collect.sh"),
        concat!(
            "/bin/sleep 1\n",
            "/bin/date -u +%s > \"$CAREERBREW_HOME/source-finished-at\"\n",
            "echo '{\"id\":\"a\",\"title\":\"Synthetic design review\"}'\n",
        ),
    )
    .unwrap();
    let got = observe_configured(&h, &["work", "collect"], &Side::Native, |cmd| {
        cmd.env_remove("CAREERBREW_NOW");
    });
    assert_eq!(got.code, Some(0), "{got:?}");
    let source_at: i64 = std::fs::read_to_string(h.data.join("source-finished-at"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let latest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(folder.join("latest.json")).unwrap()).unwrap();
    let report_at = chrono::DateTime::parse_from_rfc3339(latest["at"].as_str().unwrap()).unwrap();
    assert!(report_at.timestamp() >= source_at, "{latest}");
}
