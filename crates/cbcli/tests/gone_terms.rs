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

    // With the file in place the handover happens again.
    fs::write(plugin.join("terms.txt"), "Cinderholt\n").unwrap();
    let handed = run(root, &["no-such-command"]);
    assert_eq!(handed.status.code(), Some(64));
}
