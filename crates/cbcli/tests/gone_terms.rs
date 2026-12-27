//! A plugin terms file that is gone stops the command before any handover
//! to Python, which would read it as no terms (#1290).
use std::{fs, path::Path, process::Command, process::Output};

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("HOME", root)
        .env("CAREERBREW_HOME", root)
        .env("CAREERBREW_KEY_FILE", root.join("absent"))
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_NATIVE_HANDOFF", "1")
        .output()
        .unwrap()
}

#[test]
fn a_gone_terms_file_is_not_handed_over() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let plugin = root.join("plugins/demo");
    fs::create_dir_all(&plugin).unwrap();
    let manifest = "name: demo\nversion: '1'\nsensitive_terms: terms.txt\n";
    fs::write(plugin.join("careerbrew-plugin.yaml"), manifest).unwrap();
    let lock = r#"{"plugins": {"demo": {"origin": "plugin:demo"}}}"#;
    fs::write(root.join("plugins.lock.json"), lock).unwrap();

    // A command the native binary does not know is normally handed over.
    let stopped = run(root, &["no-such-command"]);
    let error = String::from_utf8(stopped.stderr).unwrap();
    assert_eq!(stopped.status.code(), Some(1), "{error}");
    assert!(error.contains("plugin demo names a terms file"), "{error}");
    assert!(stopped.stdout.is_empty());

    // With the file in place the parser can report the invalid command.
    fs::write(plugin.join("terms.txt"), "Cinderholt\n").unwrap();
    let parsed = run(root, &["no-such-command"]);
    assert_eq!(parsed.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&parsed.stderr).contains("invalid choice"));
}

/// Why the install path reads no other plugin's terms: with a plugin already
/// installed, it installs nothing.
#[test]
fn a_second_plugin_is_not_installed_natively() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("data");
    let plugin = root.join("plugins/demo");
    fs::create_dir_all(&plugin).unwrap();
    let manifest = "name: demo\nversion: '1'\nsensitive_terms: terms.txt\n";
    fs::write(plugin.join("careerbrew-plugin.yaml"), manifest).unwrap();
    fs::write(plugin.join("terms.txt"), "Cinderholt\n").unwrap();
    let lock = r#"{"plugins": {"demo": {"origin": "plugin:demo"}}}"#;
    fs::write(root.join("plugins.lock.json"), lock).unwrap();
    let other = dir.path().join("other");
    fs::create_dir_all(&other).unwrap();
    let manifest = "name: other\nversion: '1'\n";
    fs::write(other.join("careerbrew-plugin.yaml"), manifest).unwrap();

    let refused = run(&root, &["plugin", "add", other.to_str().unwrap()]);
    assert_eq!(refused.status.code(), Some(64));
    assert!(refused.stdout.is_empty());
    assert!(!root.join("plugins/other").exists());
}
