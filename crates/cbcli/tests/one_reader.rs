//! The one Rust reader for private terms (#1290). The expected lists and
//! texts are what `privacy.sensitive_terms()` and `privacy.redact` answer for
//! the same made-up home. Every term is made up.
use careerbrew_setup::redaction::{gone_terms, installed, sensitive_terms};
use std::{fs, path::Path};

/// Python's answer for this home, in sorted order.
const PYTHON: &[&str] = &[
    "Brindlemoss",
    "Cinderholt",
    "Fennimore",
    "Hollowmere",
    "Marrowgate",
    "Orla Vantrell",
    "Quillfeather",
    "Thistlewick",
];

fn read(root: &Path) -> Option<Vec<String>> {
    let mut terms = sensitive_terms(root, &installed()?)?;
    terms.sort();
    Some(terms)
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
    // A plugin with its own terms file.
    let plugin = root.join("plugins/demo");
    fs::create_dir_all(&plugin).unwrap();
    let manifest = "name: demo\nversion: '1'\nsensitive_terms: terms.txt\n";
    fs::write(plugin.join("careerbrew-plugin.yaml"), manifest).unwrap();
    fs::write(plugin.join("terms.txt"), "Cinderholt\n").unwrap();
    let lock = r#"{"plugins": {"demo": {"origin": "plugin:demo"}}}"#;
    fs::write(root.join("plugins.lock.json"), lock).unwrap();
    assert_eq!(read(root).unwrap(), PYTHON);

    // Separators between letters and look-alike letters.
    let terms = read(root).unwrap();
    for text in [
        "Q.u.i.l.l.f.e.a.t.h.e.r left",
        "quill-feather left",
        "Qu1llfeather left",
        "Quill\u{200b}feather left",
        "\u{ff31}uill\u{ff46}eather left",
        "Brind lemoss left",
    ] {
        let shown = careerbrew_policy::redact(text, &terms);
        assert_eq!(shown, "[REDACTED] left", "{text}");
    }

    // A terms file that is gone: no list, and the plugin's name.
    fs::remove_file(plugin.join("terms.txt")).unwrap();
    let plugins = installed().unwrap();
    assert_eq!(gone_terms(&plugins), Some("demo"));
    assert_eq!(sensitive_terms(root, &plugins), None);
    fs::write(plugin.join("terms.txt"), "Cinderholt\n").unwrap();

    // An encrypted home whose key is missing.
    std::env::set_var("CAREERBREW_ENCRYPT", "on");
    fs::write(root.join("sensitive-terms.txt"), "gAAAAAsealed\n").unwrap();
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

/// A second reader would define the function again, or read the profile's
/// list itself.
#[test]
fn no_second_reader_appears() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    sources(crates, &mut files);
    assert!(files.len() > 100, "the walk found the sources");
    let allowed = |path: &Path, names: &[&str]| names.iter().any(|name| path.ends_with(name));
    for path in files {
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains("fn sensitive_terms(") || allowed(&path, &["setup/src/redaction.rs"]),
            "{}: call careerbrew_setup::redaction::sensitive_terms",
            path.display()
        );
        // `allow.rs` filters supplied values for the policy vectors.
        let readers = ["setup/src/redaction.rs", "policy/src/allow.rs"];
        assert!(
            !text.contains("\"sensitive\")") || allowed(&path, &readers),
            "{}: only the shared reader reads the profile's `sensitive`",
            path.display()
        );
    }
}
