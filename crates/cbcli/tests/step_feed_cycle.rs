//! Completed batches against recorded Python answers in isolated homes.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;
use oracle::{compare_live, prepare_setup};
const NOW: &str = "2026-11-20T09:00:00+00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const BATCH: (&str, &str) = (
    "work/feed/feed-cycle.json",
    r#"{"stored":["mail"],"ids":["m1","m2"]}"#,
);
const ROWS: (&str, &str) = ("work/feed/events.jsonl", concat!(
    "{\"id\":\"m1\",\"source\":\"mail\",\"at\":\"2026-11-19T18:00:00Z\",\"title\":\"Report\",\"evidence\":true}\n",
    "{\"id\":\"m2\",\"source\":\"mail\",\"at\":\"2026-11-19T18:00:00Z\",\"title\":\"Private\",\"personal\":true,\"evidence\":true}\n",
    "{\"id\":\"prior\",\"source\":\"mail\",\"at\":\"2026-11-19T17:00:00Z\",\"title\":\"Earlier\",\"evidence\":true}\n",
));
fn home(files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id: "stored-cycle",
        cli: &[],
        files,
    })
}

#[test]
fn cycle_counts_gaps_and_promotes_only_completed_work() {
    let h = home(&[PLAIN, BATCH, ROWS]);
    for (require, code) in [("mail", 0), ("Mail,mail,chat", 1)] {
        for json in [false, true] {
            let mut args = vec!["work", "feed", "cycle", "--require", require];
            if json {
                args.push("--json");
            }
            let (out, _) = compare_live(&h, &args, true, require);
            assert_eq!(out.code, Some(code));
            let results = std::fs::read_to_string(h.data.join("day/2026-11-19.jsonl")).unwrap();
            assert_eq!(results.lines().count(), 1);
            assert!(results.contains("m1"));
        }
    }
}

#[test]
fn failed_source_and_unsupported_standup() {
    let h = home(&[
        PLAIN,
        ROWS,
        (
            "work/feed/feed-cycle.json",
            r#"{"stored":["mail"],"failed_sources":["mail"]}"#,
        ),
    ]);
    let args = ["work", "feed", "cycle", "--require", "mail"];
    let (out, _) = compare_live(&h, &args, true, "failed source");
    assert_eq!(out.code, Some(1));
    let h = home(&[
        PLAIN,
        BATCH,
        ROWS,
        ("work/standup.json", r#"{"rows":[{"title":"Review"}]}"#),
    ]);
    assert_refused_unwritten(&h, &args, "standup publish");
    let h = home(&[PLAIN, ROWS, ("work/feed/feed-cycle.json", "{")]);
    assert_refused_unwritten(&h, &args, "broken batch");
}

#[test]
fn busy_cycle_does_not_take_or_clear_the_batch() {
    let h = home(&[PLAIN, BATCH, ROWS]);
    let args = ["work", "feed", "cycle", "--require", "mail"];
    let observe_locked = |side| {
        restore(&h);
        std::fs::create_dir_all(h.data.join("work/live")).unwrap();
        let file = std::fs::File::create(h.data.join("work/live/.cycle.lock")).unwrap();
        file.lock().unwrap();
        let out = observe_current(&h, &args, &side);
        assert_eq!(
            std::fs::read_to_string(h.data.join(BATCH.0)).unwrap(),
            BATCH.1
        );
        out
    };
    let inputs = serde_json::json!([oracle::start(&h, &args), oracle::portable_args(&h, &args)]);
    let expected = oracle::answer("busy-cycle", inputs, || {
        oracle::result(&observe_locked(Side::Python))
    });
    assert_eq!(expected["code"], 2, "{expected}");
    assert_eq!(oracle::result(&observe_locked(Side::Native)), expected);
}

#[test]
fn declared_source_without_acquisition_is_a_gap() {
    let h = home(&[
        PLAIN,
        ROWS,
        BATCH,
        (
            "settings.yaml",
            "feed_tool_sources: ['mcp__mail__*=mail']\n",
        ),
        ("sensitive-terms.txt", "mail\n"),
    ]);
    let (out, _) = compare_live(
        &h,
        &["work", "feed", "cycle", "--json"],
        true,
        "declared and unverified",
    );
    assert_eq!(out.code, Some(1));
    assert!(out.stdout.contains("[REDACTED]"));
    assert!(!out.stdout.contains("mail"));
}

// Intentional difference from the single Python batch. A named completion
// must leave legacy work alone and discard abandoned cycles after one day.
#[test]
fn named_completion_prunes_old_work_and_keeps_the_default() {
    let h = home(&[
        PLAIN,
        ROWS,
        (
            "work/feed/feed-cycle.json",
            r#"{
        "stored":["mail"],"ids":["m1"],
        "cycles":{
            "recent":{"updated":"2026-11-20T08:00:00Z","stored":["chat"]},
            "old":{"updated":"2026-11-19T08:59:59Z","stored":["mail"]}
        }
    }"#,
        ),
    ]);
    let finish = |id: &str, source: &str| {
        let out = native_command(&h, &["work", "feed", "cycle", "--require", source])
            .env("CAREERBREW_FEED_CYCLE_ID", id)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    finish("recent", "chat");
    let left: serde_json::Value =
        serde_json::from_slice(&std::fs::read(h.data.join(BATCH.0)).unwrap()).unwrap();
    assert_eq!(left, serde_json::json!({"stored":["mail"],"ids":["m1"]}));
    finish("", "mail");
}

#[test]
fn damaged_named_cycles_give_a_repair_without_losing_work() {
    for record in [
        r#"{"cycles":[]}"#,
        r#"{"cycles":{"recent":[]}}"#,
        r#"{"cycles":{"recent":{"updated":"bad"}}}"#,
    ] {
        let h = home(&[PLAIN, ROWS]);
        let path = h.data.join(BATCH.0);
        std::fs::write(&path, record).unwrap();
        let out = native_command(&h, &["work", "feed", "cycle", "--require", "mail"])
            .env("CAREERBREW_FEED_CYCLE_ID", "recent")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        let message = String::from_utf8_lossy(&out.stdout);
        assert!(
            message.contains("careerbrew data edit work/feed/feed-cycle.json"),
            "{message}"
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), record);
    }
}
