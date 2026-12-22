//! `metrics field` in a home with no salt yet: the salt, the report and the
//! events against recorded Python answers. It has its own file because a file
//! with recorded answers runs without Python (`scripts/step-oracle.sh replay`).
mod common;
#[path = "common/oracle.rs"]
#[allow(dead_code)]
mod oracle;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";

/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\ntime_baseline_pm_update: 12\n",
);

/// What a run with a new salt leaves behind, with the random label masked.
fn new_salt(home: &Home, out: &Observed) -> serde_json::Value {
    use std::os::unix::fs::PermissionsExt;
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(
            &home.data,
            std::path::Path::new(&home.key),
            create,
        )
    };
    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
    let path = home.data.join("field-salt");
    let salt = store.read_text(&path, None, false).unwrap().unwrap();
    assert_eq!(salt.len(), 32, "token_hex(16)");
    assert!(salt.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(!out.stdout.contains(&salt), "the salt must not be printed");
    let report = std::fs::read_to_string(home.data.join("out/field.json")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&report).unwrap();
    let label = value["machine"].as_str().unwrap();
    assert!(label.starts_with("m-") && label.len() == 12);
    let raw = std::fs::read(&path).unwrap();
    serde_json::json!({
        "code": out.code,
        "stdout": out.stdout.replace(label, "<machine>"),
        "events": out.events,
        "report": report.replace(label, "<machine>"),
        "sealed": raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA"),
        "mode": std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
    })
}

#[test]
fn metrics_field_writes_a_new_salt_as_python_does() {
    strict(NOW);
    type Files = &'static [(&'static str, &'static str)];
    let cases: [(&'static str, Files, &[&str]); 3] = [
        ("field-new", &[SETTINGS, PLAIN], &["metrics", "field"]),
        (
            "field-new-json",
            &[SETTINGS, PLAIN],
            &["metrics", "field", "--json"],
        ),
        ("field-new-sealed", &[SETTINGS], &["metrics", "field"]),
    ];
    for (id, files, args) in cases {
        let home = oracle::prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        let want = oracle::answer(&oracle::next_case(), oracle::start(&home, args), || {
            new_salt(&home, &observe(&home, args, &Side::Python))
        });
        // The recorder compares live too.
        let got = observe(&home, args, &Side::Native);
        assert_eq!(new_salt(&home, &got), want, "{id}");
    }
}
