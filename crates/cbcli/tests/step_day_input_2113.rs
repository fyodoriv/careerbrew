//! Pinned Python answers for invalid step declarations and staging.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/seed.rs"]
mod seed;

use common::{observe_current, strict, Setup, Side};
use oracle::compare_live;
use seed::prepare_setup;

const CHECK: &[&str] = &["day", "check", "--json"];
const UPDATE: &[&str] = &["day", "update", "/careerbrew", "--status", "running"];

#[test]
fn day_verify_preserves_unicode_and_control_characters_in_arguments() {
    strict("2026-11-20T09:00:00+00:00");
    let h = prepare_setup(&Setup {
        id: "verify-text",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let file = h.home.join("café\u{1b}");
    std::fs::write(&file, "").unwrap();
    let verify = format!("/bin/test -f '{}'", file.display());
    let verify = serde_json::to_string(&verify).unwrap();
    std::fs::write(
        h.data.join("settings.yaml"),
        format!("timezone: Etc/UTC\nwork_steps: [{{step: /a, verify: {verify}}}]\n"),
    )
    .unwrap();

    let check = observe_current(&h, CHECK, &Side::Native);
    assert_eq!(check.code, Some(0), "{check:?}");

    let done = observe_current(
        &h,
        &["day", "update", "/a", "--status", "done"],
        &Side::Native,
    );
    assert_eq!(done.code, Some(0), "{done:?}");
    let saved = std::fs::read_to_string(h.data.join("day/work-2026-11-20.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let row = saved["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["step"] == "/a")
        .unwrap();
    assert_eq!(row["verify"], "pass");
}

#[test]
fn an_invalid_plugin_step_stops_day_check_and_update_by_name() {
    strict("2026-11-20T09:00:00+00:00");
    for (id, field) in [
        ("plugin-null-after", "after:"),
        ("plugin-bad-verify", "verify: ''"),
        ("plugin-bad-timeout", "timeout: 0"),
    ] {
        // The home is restored before each command, so the manifest is one of
        // its files.
        let manifest =
            format!("name: sample\nversion: '1'\nwork_steps:\n  - step: /a\n    {field}\n");
        let h = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new([
                (".plaintext", ""),
                (
                    "plugins.lock.json",
                    r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
                ),
                (
                    "plugins/sample/careerbrew-plugin.yaml",
                    Box::leak(manifest.into_boxed_str()),
                ),
            ])),
        });
        for args in [CHECK, UPDATE] {
            // A named stop logs its error event and writes nothing else.
            common::assert_refused_unwritten(&h, args, id);
            let got = observe_current(&h, args, &Side::Native);
            assert!(common::named_refusal(&got), "{id}: {got:?}");
            assert_eq!(got.code, Some(2), "{id}: {got:?}");
        }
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
