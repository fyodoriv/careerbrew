//! Plugin command cases that need a Linux kernel limit or lock. They run
//! the native binary only. A recorded suite may not hold them, because a
//! recording must have the same cases on every system (#2247).
#![cfg(target_os = "linux")]
mod common;
use common::{restore, Home, Setup, Side};

const PLUGIN_LOCK: &str = "plugins.lock.json";

/// Runs `args` on the saved home and saves what they left.
fn prepare(h: &Home, args: &[&str]) {
    restore(h);
    run_setup(h, args);
    let live = h.home.parent().unwrap();
    let saved = live.with_file_name("snap");
    std::fs::remove_dir_all(&saved).unwrap();
    common::copy_tree(live, &saved);
}

fn run_setup(h: &Home, args: &[&str]) {
    let mut cmd = std::process::Command::new(common::BIN);
    common::base(&mut cmd, h);
    let done = cmd.args(args).output().unwrap();
    assert!(done.status.success(), "{args:?}: {done:?}");
}

/// A home the native `init` made: these cases start no Python.
fn home() -> Home {
    common::strict("2026-12-03T10:00:00");
    let setup = Setup {
        id: "plugin-init",
        cli: &[],
        files: &[("sensitive-terms.txt", "zyxquo-works\n")],
    };
    let dir = tempfile::tempdir().unwrap();
    common::prepare_step(&setup, dir, |home, _| run_setup(home, &["init"]))
}

/// Plants a plugin `acme` outside the data root and installs it.
fn install_acme(h: &Home, extra: &str, files: &[(&str, &str)]) {
    let folder = h._dir.path().join("snap").join("home").join("acme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("careerbrew-plugin.yaml"),
        format!("name: acme\nversion: '1'\n{extra}"),
    )
    .unwrap();
    for (name, text) in files {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let source = h.home.join("acme").to_str().unwrap().to_owned();
    prepare(h, &["plugin", "add", &source]);
}

#[test]
fn plugin_purge_picks_up_evidence_added_while_it_waits_for_the_inbox_lock() {
    let h = home();
    install_acme(&h, "", &[]);
    restore(&h);
    std::fs::write(h.data.join(".plaintext"), "").unwrap();
    let evidence = h.data.join("work/purge-race.jsonl");
    std::fs::create_dir_all(evidence.parent().unwrap()).unwrap();
    let lock_path = h.data.join("day/inbox.lock");
    let inbox = careerbrew_vault::lock::acquire_exact(&lock_path).unwrap();
    let kept = r#"{"id":"kept","origin":"plugin:other"}"#;
    let added = r#"{"id":"added","origin":"plugin:acme"}"#;
    std::fs::write(&evidence, format!("{kept}\n")).unwrap();
    let mut cmd = std::process::Command::new(common::BIN);
    common::base(&mut cmd, &h);
    let child = cmd
        .args(["plugin", "remove", "acme", "--purge-data"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let waiting = common::waiting_on_lock(&child, &lock_path);
    let evidence_lock = careerbrew_vault::lock::lock_path(&evidence);
    let writer = careerbrew_vault::lock::acquire_exact(&evidence_lock).unwrap();
    std::fs::write(&evidence, format!("{kept}\n{added}\n")).unwrap();
    drop(writer);
    drop(inbox);
    let got = child.wait_with_output().unwrap();
    assert!(waiting, "purge must wait for the inbox lock");
    assert!(got.status.success(), "{got:?}");
    assert!(String::from_utf8_lossy(&got.stdout).contains("purged 1 record(s)"));
    let saved = std::fs::read_to_string(evidence).unwrap();
    assert!(
        saved.contains("kept") && !saved.contains("added"),
        "{saved}"
    );
}

fn with_file_size_limit(h: &Home, args: &[&str], limit: libc::rlim_t) -> common::Observed {
    use std::os::unix::process::CommandExt;

    common::observe_configured(h, args, &Side::Native, |command| {
        // SAFETY: Only async-signal-safe operations run in the child.
        unsafe {
            command.pre_exec(move || {
                if libc::signal(libc::SIGXFSZ, libc::SIG_IGN) == libc::SIG_ERR
                    || libc::setrlimit(
                        libc::RLIMIT_FSIZE,
                        &libc::rlimit {
                            rlim_cur: limit,
                            rlim_max: limit,
                        },
                    ) != 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    })
}

#[test]
fn removal_restores_the_plugin_when_the_lock_write_fails() {
    let h = home();
    install_acme(&h, "", &[("marker.txt", "original plugin\n")]);
    restore(&h);
    let lock = h.data.join(PLUGIN_LOCK);
    let before = std::fs::read(&lock).unwrap();
    let got = with_file_size_limit(&h, &["plugin", "remove", "acme"], 0);
    assert_eq!(got.code, Some(2), "{got:?}");
    assert!(
        got.stdout.contains("could not finish removing the plugin"),
        "{got:?}"
    );
    assert_eq!(std::fs::read(&lock).unwrap(), before);
    let plugins = h.data.join("plugins");
    assert!(plugins.join("acme/careerbrew-plugin.yaml").is_file());
    assert_eq!(
        std::fs::read(plugins.join("acme/marker.txt")).unwrap(),
        b"original plugin\n"
    );
    assert_eq!(std::fs::read_dir(&plugins).unwrap().count(), 1);
}

#[test]
fn local_add_stops_after_installing_the_folder_if_the_lock_write_fails() {
    let h = home();
    restore(&h);
    let source = h.home.join("acme");
    std::fs::create_dir(&source).unwrap();
    // The general installer accepts the extra manifest field. Both files
    // fit under the limit, but the sealed lock cannot be written.
    let manifest = "name: acme\nversion: '1'\nsensitive_terms: terms.txt\n";
    std::fs::write(source.join("careerbrew-plugin.yaml"), manifest).unwrap();
    std::fs::write(source.join("terms.txt"), "synthetic-term\n").unwrap();
    let lock = h.data.join(PLUGIN_LOCK);
    assert!(!lock.exists());
    let args = ["plugin", "add", source.to_str().unwrap()];
    let got = with_file_size_limit(&h, &args, 128);
    assert_eq!(got.code, Some(2), "{got:?}");
    assert!(
        got.stdout
            .contains("could not finish installing the plugin"),
        "{got:?}"
    );
    assert_eq!(
        std::fs::read_to_string(h.data.join("plugins/acme/careerbrew-plugin.yaml")).unwrap(),
        manifest
    );
    assert_eq!(
        std::fs::read(h.data.join("plugins/acme/terms.txt")).unwrap(),
        b"synthetic-term\n"
    );
    assert!(!lock.exists());
}
