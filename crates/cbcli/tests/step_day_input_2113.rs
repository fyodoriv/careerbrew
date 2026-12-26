//! Pinned Python answers for invalid step declarations and staging.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/seed.rs"]
mod seed;

use common::{strict, Setup};
use oracle::compare_live;
use seed::prepare_setup;

const CHECK: &[&str] = &["day", "check", "--json"];
const UPDATE: &[&str] = &["day", "update", "/careerbrew", "--status", "running"];

#[test]
fn invalid_plugin_steps_leave_the_manifest_error_to_python() {
    strict("2026-11-20T09:00:00+00:00");
    let h = prepare_setup(&Setup {
        id: "plugin-null-after",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "plugins.lock.json",
                r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
            ),
            (
                "plugins/sample/careerbrew-plugin.yaml",
                "name: sample\nversion: '1'\nwork_steps:\n  - step: /a\n    after:\n",
            ),
        ],
    });
    for args in [CHECK, UPDATE] {
        common::assert_refused_unwritten(&h, args, "a plugin manifest with a null dependency");
    }
}

#[test]
fn day_check_and_update_match_python_on_invalid_steps() {
    strict("2026-11-20T09:00:00+00:00");
    for (id, settings) in [
        (
            "two-faults",
            "work_steps: [{step: /a, scope: 'x y', after: 'p q'}]\n",
        ),
        (
            "bad-after-name",
            "work_steps: [{step: /a, scope: 'x y', after: '!!'}]\n",
        ),
        (
            "loop",
            "work_steps: [{step: /b, after: /a}, {step: /a, after: /b}]\n",
        ),
        ("invalid-name", "work_steps: [{step: 'error class'}]\n"),
        ("verify-type", "work_steps: [{step: /a, verify: 3}]\n"),
        ("verify-empty", "work_steps: [{step: /a, verify: ''}]\n"),
        (
            "verify-quote",
            "work_steps: [{step: /a, verify: \"echo '\"}]\n",
        ),
        ("timeout-zero", "work_steps: [{step: /a, timeout: 0}]\n"),
        ("timeout-type", "work_steps: [{step: /a, timeout: 30m}]\n"),
        (
            "long-timeout",
            "work_steps: [{step: /a, longRunning: true, timeout: 30}]\n",
        ),
    ] {
        let h = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[(".plaintext", "")],
        });
        let snapshot = h.home.parent().unwrap().with_file_name("snap").join("data");
        for root in [&h.data, &snapshot] {
            std::fs::write(root.join("settings.yaml"), settings).unwrap();
        }
        for args in [CHECK, UPDATE] {
            let (got, served) = compare_live(&h, args, true, id);
            assert!(served);
            assert_eq!(got.code, Some(2), "{id}: {args:?}");
            assert!(!h.data.join("day/work-2026-11-20.json").exists());
        }
    }
}
