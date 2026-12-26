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
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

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

/// A home with one installed plugin whose step `/a` holds `fields`, and one
/// overdue row, which `day check` would rewrite.
fn plugin_home(id: &'static str, fields: &str) -> common::Home {
    let manifest = format!("name: sample\nversion: '1'\nwork_steps:\n  - step: /a\n{fields}");
    // The home is restored before each command, so the manifest is one of its
    // files.
    prepare_setup(&Setup {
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
            (
                "day/work-2026-11-20.json",
                r#"{"day":"2026-11-20","handled":{},"rows":[{"step":"/a","status":"running","started":"2026-11-20T07:00:00+00:00","attempt":0}]}"#,
            ),
        ])),
    })
}

/// Mode, size and change time of each entry under the data folder. The root is
/// left out: each run sets its mode, as Python's `data_root` does. So are the
/// logs, which the caller counts.
fn metadata(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, u32, u64, i64, i64)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let found = std::fs::symlink_metadata(&path).unwrap();
        let name = path.strip_prefix(root).unwrap().to_path_buf();
        if name == Path::new("logs") {
            continue;
        }
        out.push((
            name,
            found.mode(),
            found.size(),
            found.mtime(),
            found.mtime_nsec(),
        ));
        if found.is_dir() {
            metadata(root, &path, out);
        }
    }
    out.sort();
}

/// Each file under the log folder, with its bytes.
fn log_files(dir: &Path, out: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            log_files(&path, out);
        } else {
            out.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
}

/// The refusal changes no metadata and writes one `cli.error` event.
fn assert_only_the_event(h: &common::Home, args: &[&str], id: &str) {
    common::restore(h);
    let seen = || {
        let mut out = Vec::new();
        metadata(&h.data, &h.data, &mut out);
        let mut logs = std::collections::BTreeMap::new();
        log_files(&h.data.join("logs"), &mut logs);
        (out, logs)
    };
    let (before, mut old) = seen();
    observe_current(h, args, &Side::Native);
    let (after, mut new) = seen();
    assert_eq!(after, before, "{id}: {args:?}");
    let events = h.data.join("logs/events.jsonl");
    let was = old.remove(&events).unwrap_or_default();
    let now = new.remove(&events).unwrap_or_default();
    assert_eq!(new, old, "{id}: {args:?}");
    let added = String::from_utf8(now.strip_prefix(&was[..]).unwrap().to_vec()).unwrap();
    let added: Vec<&str> = added.lines().collect();
    assert_eq!(added.len(), 1, "{id}: {added:?}");
    assert!(added[0].contains("cli.error"), "{id}: {added:?}");
}

#[test]
fn an_invalid_plugin_step_stops_day_check_and_update_by_name() {
    strict("2026-11-20T09:00:00+00:00");
    for (id, line, field) in [
        ("plugin-null-after", "after:", Some("after")),
        ("plugin-null-scope", "scope:", Some("scope")),
        ("plugin-null-uses", "uses:", Some("uses")),
        ("plugin-null-watch", "watch:", Some("watch")),
        ("plugin-two-null", "scope:\n    uses:", Some("uses")),
        ("plugin-bad-verify", "verify: ''", None),
        ("plugin-bad-timeout", "timeout: 0", None),
    ] {
        let h = plugin_home(id, &format!("    {line}\n"));
        for args in [CHECK, UPDATE] {
            // A named stop logs its error event and writes nothing else.
            common::assert_refused_unwritten(&h, args, id);
            assert_only_the_event(&h, args, id);
            let got = observe_current(&h, args, &Side::Native);
            assert!(common::named_refusal(&got), "{id}: {got:?}");
            assert_eq!(got.code, Some(2), "{id}: {got:?}");
            match field {
                Some(field) => assert!(
                    got.stdout.contains(&format!("(field `{field}`; fix:")),
                    "{id}: {got:?}"
                ),
                None => assert!(!got.stdout.contains("(field "), "{id}: {got:?}"),
            }
        }
    }
}

#[test]
fn the_later_spelling_of_a_plugin_field_wins() {
    strict("2026-11-20T09:00:00+00:00");
    let h = plugin_home(
        "plugin-aliases",
        "    longRunning: true\n    operator_turn: true\n    operatorTurn: false\n",
    );
    let got = observe_current(&h, CHECK, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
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

/// The probe alone sets no mode: each CLI run does, so only a direct call shows it.
#[test]
fn the_manifest_probe_leaves_the_data_folder_mode() {
    let h = plugin_home("plugin-probe-mode", "    after:\n");
    common::restore(&h);
    std::fs::set_permissions(&h.data, std::fs::Permissions::from_mode(0o750)).unwrap();
    let mut before = Vec::new();
    metadata(&h.data, &h.data, &mut before);
    std::env::set_var("CAREERBREW_HOME", &h.data);

    let context = careerbrew_vault::transfer::Context::from_env().unwrap();
    let refused = careerbrew_setup::plugins::refused_manifest(&context);

    assert_eq!(refused.and_then(|refused| refused.field), Some("after"));
    let mode = std::fs::metadata(&h.data).unwrap().mode() & 0o777;
    assert_eq!(mode, 0o750);
    let mut after = Vec::new();
    metadata(&h.data, &h.data, &mut after);
    assert_eq!(after, before);
    assert!(!h.data.join("logs/events.jsonl").exists());
}
