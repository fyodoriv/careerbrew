//! Recorded parity with the signed synthetic plugin used by the census.
mod common;
#[path = "python_need/home.rs"]
mod home;
#[allow(dead_code, reason = "the signed home needs its own setup")]
#[path = "common/oracle.rs"]
mod oracle;

#[test]
fn signed_plugin_planner_parity() {
    use careerbrew_vault::{store::Store, synthetic::key_for_data};
    use std::path::Path;

    std::env::set_var("CAREERBREW_TEST_ZONE", "UTC");
    common::strict("2026-11-30T10:00:00");
    let signed = home::snapshot(true);
    let keys = |create| key_for_data(&signed.data, Path::new(&signed.key), create);
    let store = Store::new(&signed.data, true, &keys);
    let text = store
        .read_text(&signed.data.join("plugins.lock.json"), None, false)
        .unwrap()
        .unwrap();
    let mut lock: serde_json::Value = serde_json::from_str(&text).unwrap();
    let release = &mut lock["plugins"]["demo"];
    // The fixture verified the signed tag before installing it. Replace
    // fields that depend on the temporary checkout and signing key before
    // recording file digests. Keep the signed tree hash.
    for (key, value) in [
        ("source", "file:///synthetic/plugin"),
        ("signer", "/synthetic/signers"),
        ("signer_fingerprint", "synthetic"),
        ("tag_oid", "0000000000000000000000000000000000000000"),
    ] {
        assert!(release[key].is_string(), "{key}");
        release[key] = value.into();
    }
    let lock = lock.to_string();
    let terms = std::fs::read_to_string(signed.data.join("plugins/demo/terms.txt")).unwrap();
    let term = terms.trim();
    let target = common::prepare_step(
        &common::Setup {
            id: "signed-plugin-planner",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ],
        },
        |target, _| {
            let work = target.data.join("work");
            std::fs::create_dir(&work).unwrap();
            std::fs::write(
                work.join("tasks.yaml"),
                format!("tasks:\n- {{id: {term}, title: Synthetic task, estimate_h: 1}}\n"),
            )
            .unwrap();
            common::copy_tree(&signed.data.join("plugins"), &target.data.join("plugins"));
            std::fs::write(target.data.join("plugins.lock.json"), &lock).unwrap();
        },
    );
    let focus = ["work", "focus"];
    oracle::assert_same(&target, &focus, true, "signed plugin work focus");
    let focus = common::observe(&target, &focus, &common::Side::Native);
    assert!(focus.stdout.contains("[REDACTED]"), "{focus:?}");
    assert!(!focus.stdout.contains(term), "{focus:?}");
    common::restore(&target);
    let mut before = Vec::new();
    common::walk(&target.data, &target.data, &mut before);
    before.sort();
    for args in [&["day", "next"], &["day", "plan"]] {
        let direct = common::observe(&target, args, &common::Side::Native);
        assert_eq!(direct.code, Some(64), "{args:?}: {direct:?}");
        assert!(
            direct.stdout.is_empty() && direct.events.is_empty(),
            "{direct:?}"
        );
        assert_eq!(direct.files, before, "{args:?}: wrote before handing off");
        oracle::assert_same(&target, args, false, "signed plugin planner handoff");
    }
}
