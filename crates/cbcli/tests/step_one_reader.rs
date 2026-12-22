//! The one Rust reader for private terms (#1290). The expected list and
//! redacted texts are recorded from `privacy.sensitive_terms()` and
//! `privacy.redact` over the same made-up home. Every term is made up.
mod common;
// This suite records a library answer, so it uses only the record file.
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_setup::redaction::{installed, sensitive_terms, terms_or_reason};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

/// Separators between letters and look-alike letters.
const TEXTS: &[&str] = &[
    "Q.u.i.l.l.f.e.a.t.h.e.r left",
    "quill-feather left",
    "Qu1llfeather left",
    "Quill\u{200b}feather left",
    "\u{ff31}uill\u{ff46}eather left",
    "Brind lemoss left",
];

const PYTHON: &str = r#"
import json, sys
from careerbrew import privacy
terms = privacy.sensitive_terms()
print(json.dumps({"terms": sorted(terms), "shown": [privacy.redact(t) for t in sys.argv[1:]]}))
"#;

/// What Python answers for `root`: recorded once, replayed after.
fn python(root: &Path) -> Value {
    let key = root.join("absent");
    let mut cmd = Command::new(common::repo().join(".venv/bin/python"));
    cmd.args(["-c", PYTHON])
        .args(TEXTS)
        .current_dir(common::repo())
        .env_clear()
        .env("HOME", root)
        .env("CAREERBREW_HOME", root)
        .env("CAREERBREW_KEY_FILE", &key)
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_EVENTS", "off");
    let env: Vec<_> = cmd
        .get_envs()
        .map(|(name, value)| {
            (
                name.to_str().unwrap(),
                value
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace(root.to_str().unwrap(), "<home>"),
            )
        })
        .collect();
    let files = oracle::snapshot(root, &key, str::to_owned, |_, text| text);
    oracle::answer("reader", json!([PYTHON, TEXTS, env, files]), || {
        let done = cmd.output().unwrap();
        assert!(done.status.success(), "{done:?}");
        serde_json::from_slice(&done.stdout).unwrap()
    })
}

fn plugin(root: &Path, name: &str, term: &str) {
    let dir = root.join("plugins").join(name);
    fs::create_dir_all(&dir).unwrap();
    let manifest = format!("name: {name}\nversion: '1'\nsensitive_terms: terms.txt\n");
    fs::write(dir.join("careerbrew-plugin.yaml"), manifest).unwrap();
    fs::write(dir.join("terms.txt"), format!("{term}\n")).unwrap();
}

/// The LinkedIn block: it must stop before its model step and write nothing.
fn linkedin_stops() -> String {
    let stopped = careerbrew_career::linkedin::compose("", 3, None, &mut |_| {
        panic!("no text may leave without the terms")
    });
    match stopped {
        Ok(_) => panic!("no block without the terms"),
        Err(error) => error.message,
    }
}

#[test]
fn the_reader_answers_as_python_does_or_stops() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // One test reads the environment in this binary.
    std::env::set_var("CAREERBREW_HOME", root);
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("absent"));
    std::env::set_var("CAREERBREW_ENCRYPT", "off");

    // Line breaks other than `\n`.
    let list = "# note\r\nQuillfeather\rBrindlemoss\u{c}Marrowgate\u{2028}Thistlewick\nab\n";
    fs::write(root.join("sensitive-terms.txt"), list).unwrap();
    // A map-shaped `sensitive`: its text keys are terms.
    let profile = "name: Orla Vantrell\nsensitive:\n  Hollowmere: client\n  Fennimore: null\n  ab: short\n  12345: number\n";
    fs::write(root.join("profile.yaml"), profile).unwrap();
    // Two plugins, each with its own terms file.
    plugin(root, "demo", "Cinderholt");
    plugin(root, "extra", "Ravenscar");
    let lock = json!({"plugins": {
        "demo": {"origin": "plugin:demo", "local_path": "/made/up/demo", "exec_allowed": true},
        "extra": {"origin": "plugin:extra"},
    }})
    .to_string();
    fs::write(root.join("plugins.lock.json"), &lock).unwrap();

    let want = python(root);
    let mut terms = terms_or_reason(root).unwrap();
    let shown: Vec<String> = TEXTS
        .iter()
        .map(|text| careerbrew_policy::redact(text, &terms))
        .collect();
    assert_eq!(json!(shown), want["shown"]);
    terms.sort();
    assert_eq!(json!(terms), want["terms"]);

    // A terms file that is gone: no list, and both repair commands.
    fs::remove_file(root.join("plugins/demo/terms.txt")).unwrap();
    assert_eq!(sensitive_terms(root, &installed().unwrap()), None);
    let reason = terms_or_reason(root).unwrap_err();
    assert!(
        reason.contains("`careerbrew plugin add /made/up/demo --allow-exec`"),
        "{reason}"
    );
    assert!(
        reason.contains("`careerbrew plugin remove demo`"),
        "{reason}"
    );
    assert_eq!(linkedin_stops(), reason);
    fs::write(root.join("plugins/demo/terms.txt"), "Cinderholt\n").unwrap();

    // A damaged plugin lock: an error, never a shorter list.
    fs::write(root.join("plugins.lock.json"), r#"{"plugins": []}"#).unwrap();
    assert!(terms_or_reason(root).is_err());
    linkedin_stops();
    assert!(!root.join("work").exists(), "nothing is written");
    fs::write(root.join("plugins.lock.json"), &lock).unwrap();

    // An encrypted home whose key is missing.
    std::env::set_var("CAREERBREW_ENCRYPT", "on");
    fs::write(root.join("sensitive-terms.txt"), "CBV1\nsealed\n").unwrap();
    assert_eq!(
        sensitive_terms(root, &installed().unwrap_or_default()),
        None
    );
    assert!(!root.join("absent").exists(), "a read creates no key");
}

fn sources(dir: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() && name != "target" && name != "tests" {
            sources(&path, found);
        } else if name.ends_with(".rs") {
            found.push(path);
        }
    }
}

/// The places outside the reader that may name its inputs, one reason each.
const ALLOWED: &[(&str, &[(&str, &str)])] = &[
    (
        "\"sensitive-terms.txt\"",
        &[
            ("cbcli/src/lib.rs", "asks whether any input exists"),
            (
                "cbcli/src/steps/rust07.rs",
                "init and refresh preconditions",
            ),
            ("cbcli/src/steps/rust15.rs", "list of known data files"),
            ("cbcli/src/steps/rust16.rs", "list of known data files"),
            ("cbcli/src/steps/rust20_import.rs", "appends imported terms"),
            ("cbcli/src/steps/rust28b2_collect.rs", "refuses odd text"),
            ("cbcli/src/steps/rust28c.rs", "list of redaction inputs"),
            ("cbcli/src/steps/rust28c_plugin.rs", "writes a new plugin"),
            (
                "cbcli/src/steps/rust28m_linkedin.rs",
                "names it in a message",
            ),
            ("cbcli/src/steps/unowned.rs", "list of known data files"),
            ("tutor/src/notion.rs", "appends imported terms"),
            ("vault/src/store.rs", "seals the file"),
        ],
    ),
    (
        "\"sensitive_terms\"",
        &[
            (
                "cbcli/src/steps/plugin_install.rs",
                "the plugin being installed",
            ),
            ("cbcli/src/steps/rust07.rs", "refuses a plugin that has one"),
            ("cbcli/src/steps/rust28c_plugin.rs", "writes a new manifest"),
            ("setup/src/plugins.rs", "validates the manifest"),
        ],
    ),
    (
        "\"sensitive\"",
        &[
            (
                "cbcli/src/steps/rust07.rs",
                "refuses a template with a term",
            ),
            ("policy/src/allow.rs", "filters supplied vector values"),
        ],
    ),
];

/// A second reader has to name one of the reader's inputs, whatever its
/// function is called.
#[test]
fn no_second_reader_appears() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    sources(&repo.join("crates"), &mut files);
    sources(&repo.join("xtask/src"), &mut files);
    assert!(files.len() > 100, "the walk found the sources");
    let mut bad = Vec::new();
    for path in files {
        // Fixture writers, and the reader itself.
        if path.ends_with("synthetic.rs") || path.ends_with("setup/src/redaction.rs") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        if text.contains("fn sensitive_terms(") {
            bad.push(format!("{}: a second reader", path.display()));
        }
        for (literal, allowed) in ALLOWED {
            if text.contains(literal) && !allowed.iter().any(|(name, _)| path.ends_with(name)) {
                bad.push(format!("{}: {literal}", path.display()));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "read terms with careerbrew_setup::redaction, or add a reason: {bad:#?}"
    );
}
