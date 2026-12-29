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
        got.stdout.contains("could not finish removing the plugin")
            && got.stdout.contains("careerbrew plugin remove acme"),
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

// Intentional differences from the recorded Python behavior (#3140).
#[test]
fn removal_keeps_the_source_and_git_history_under_out() {
    let h = home();
    restore(&h);
    let source = h.data.join("out/plugin-source");
    run_setup(
        &h,
        &[
            "plugin",
            "new",
            "Synthetic",
            "--dir",
            source.to_str().unwrap(),
            "--no-prompt",
        ],
    );
    let ladder = source.join("ladders/synthetic-eng.yaml");
    std::fs::write(&ladder, "id: edited\n").unwrap();
    let git = |args: &[&str]| {
        let result = std::process::Command::new("git")
            .current_dir(&source)
            .env_clear()
            .env("HOME", &h.home)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.com",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        result.stdout
    };
    git(&["add", "ladders"]);
    git(&["commit", "-qm", "fixture"]);
    let head = git(&["rev-parse", "HEAD"]);
    std::fs::write(h.data.join("out/stale"), "old").unwrap();
    run_setup(&h, &["plugin", "remove", "synthetic"]);
    assert!(!h.data.join("out/stale").exists());
    assert_eq!(std::fs::read_to_string(ladder).unwrap(), "id: edited\n");
    assert_eq!(git(&["rev-parse", "HEAD"]), head);
}

#[test]
fn scaffold_merges_a_setting_saved_while_it_waits() {
    let h = home();
    restore(&h);
    std::fs::write(h.data.join(".plaintext"), "").unwrap();
    let settings = h.data.join("settings.yaml");
    std::fs::write(&settings, "run_pages: true\n").unwrap();
    let lock = careerbrew_vault::lock::lock_path(&settings);
    let writer = careerbrew_vault::lock::acquire_exact(&lock).unwrap();
    let mut cmd = std::process::Command::new(common::BIN);
    common::base(&mut cmd, &h);
    let child = cmd
        .args(["plugin", "new", "Samplekit", "--no-prompt"])
        .spawn()
        .unwrap();
    let waiting = common::waiting_on_lock(&child, &lock);
    std::fs::write(&settings, "run_pages: false\n").unwrap();
    drop(writer);
    let got = child.wait_with_output().unwrap();
    assert!(waiting && got.status.success(), "{got:?}");
    let text = std::fs::read_to_string(settings).unwrap();
    assert!(
        text.contains("run_pages: false") && text.contains("ladder: samplekit-eng"),
        "{text}"
    );
}

#[test]
fn refresh_moves_the_old_install_instead_of_deleting_it_first() {
    use std::io::Read;
    use std::os::fd::FromRawFd;
    let h = home();
    restore(&h);
    run_setup(&h, &["plugin", "new", "Samplekit", "--no-prompt"]);
    let path = h.data.join("plugins/samplekit");
    let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: name is a live C string. The file owns the new descriptor once.
    let mut events = unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        assert!(fd >= 0);
        let file = std::fs::File::from_raw_fd(fd);
        assert!(
            libc::inotify_add_watch(fd, name.as_ptr(), libc::IN_MOVE_SELF | libc::IN_DELETE_SELF)
                >= 0
        );
        file
    };
    run_setup(&h, &["plugin", "refresh"]);
    // The first event on the old inode must be a move during the swap.
    let mut event = [0; std::mem::size_of::<libc::inotify_event>()];
    events.read_exact(&mut event).unwrap();
    assert_eq!(
        u32::from_ne_bytes(event[4..8].try_into().unwrap()) & libc::IN_MOVE_SELF,
        libc::IN_MOVE_SELF
    );
    run_setup(&h, &["plugin", "verify"]);
}

#[test]
fn purge_skips_consumed_study_documents_but_removes_plugin_records() {
    // Intentional difference from Python (#3216): imported JSONL is study text.
    let h = home();
    install_acme(&h, "", &[]);
    restore(&h);
    std::fs::write(h.data.join(".plaintext"), "").unwrap();
    let input = h.home.join("examples.jsonl");
    let text = "[1,2]\n[3,4]\n";
    std::fs::write(&input, text).unwrap();
    let spec = format!("Examples:{}", input.display());
    run_setup(&h, &["learn", "start", "toy", "--file", &spec, "--consume"]);
    assert!(!input.exists());
    let saved = h.data.join("learn/toy/inputs/file/examples.jsonl");
    let evidence = h.data.join("work/evidence.jsonl");
    std::fs::create_dir_all(evidence.parent().unwrap()).unwrap();
    std::fs::write(&evidence, "{\"origin\":\"plugin:acme\"}\n").unwrap();
    run_setup(&h, &["plugin", "remove", "acme", "--purge-data"]);
    assert!(!h.data.join("plugins/acme").exists());
    assert!(std::fs::read_to_string(evidence).unwrap().trim().is_empty());
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), text);
    assert!(!careerbrew_vault::lock::lock_path(&saved).exists());
}

#[test]
fn purge_leaves_the_other_plugins_examples_verifiable() {
    let h = home();
    install_acme(&h, "", &[]);
    restore(&h);
    let beta = h.home.join("beta");
    std::fs::create_dir(&beta).unwrap();
    std::fs::write(
        beta.join("careerbrew-plugin.yaml"),
        "name: beta\nversion: '1'\n",
    )
    .unwrap();
    let example = "{\"id\":\"example\"}\n";
    std::fs::write(beta.join("examples.jsonl"), example).unwrap();
    run_setup(&h, &["plugin", "add", beta.to_str().unwrap()]);
    run_setup(&h, &["plugin", "remove", "acme", "--purge-data"]);
    let installed = h.data.join("plugins/beta");
    assert!(!installed.join(".examples.jsonl.lock").exists());
    assert_eq!(
        std::fs::read_to_string(installed.join("examples.jsonl")).unwrap(),
        example
    );
    run_setup(&h, &["plugin", "verify"]);
}

#[test]
fn removal_accepts_the_same_accented_home_as_creation() {
    let mut h = home();
    restore(&h);
    h.home = h.home.join("José");
    h.data = h.home.join(".careerbrew");
    std::fs::create_dir_all(&h.data).unwrap();
    std::fs::write(h.data.join(".plaintext"), "").unwrap();
    run_setup(&h, &["plugin", "new", "Samplekit", "--no-prompt"]);
    run_setup(&h, &["plugin", "remove", "samplekit", "--purge-data"]);
    assert!(!h.data.join("plugins/samplekit").exists());
}

// Intentional differences from Python (#3140): never hand unsafe output
// cleanup back to the launcher or discard a folder with uncertain ownership.
#[test]
fn removal_skips_links_in_sources_and_reports_kept_folders() {
    for folder in ["out", "out/source"] {
        let h = home();
        install_acme(&h, "", &[]);
        restore(&h);
        let kept = h.data.join(folder);
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::create_dir(kept.join(".git")).unwrap();
        std::os::unix::fs::symlink("missing", kept.join("link")).unwrap();
        std::fs::write(kept.join("notes.txt"), "keep").unwrap();
        let got = common::observe_current(
            &h,
            &["plugin", "remove", "acme", "--purge-data"],
            &Side::Native,
        );
        assert_eq!(got.code, Some(0), "{got:?}");
        assert!(
            got.stdout.contains("kept") && got.stdout.contains("out"),
            "{got:?}"
        );
        assert_eq!(std::fs::read(kept.join("notes.txt")).unwrap(), b"keep");
        assert!(kept.join("link").is_symlink());
    }
}

#[test]
fn removal_clears_nested_reports_and_day_gate_but_keeps_sibling_sources() {
    let h = home();
    install_acme(&h, "", &[]);
    restore(&h);
    let out = h.data.join("out");
    let derived = [
        "reports/latest.html",
        "reports/archive/run.json",
        "day-gate/result.md",
    ];
    for file in derived {
        let path = out.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "synthetic report").unwrap();
    }
    let source = out.join("source");
    std::fs::create_dir_all(source.join("ladders")).unwrap();
    std::fs::write(source.join("careerbrew-plugin.yaml"), "name: sample\n").unwrap();
    std::fs::write(source.join("ladders/edited.yaml"), "id: edited\n").unwrap();
    run_setup(&h, &["plugin", "remove", "acme"]);
    for file in derived {
        assert!(!out.join(file).exists(), "derived output remains: {file}");
    }
    assert!(source.join("careerbrew-plugin.yaml").is_file());
    assert_eq!(
        std::fs::read(source.join("ladders/edited.yaml")).unwrap(),
        b"id: edited\n"
    );
}

#[test]
fn unsafe_output_stops_removal_without_handing_off() {
    let h = home();
    install_acme(&h, "", &[]);
    restore(&h);
    let out = h.data.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("before"), "keep").unwrap();
    std::os::unix::fs::symlink("missing", out.join("link")).unwrap();
    let got = common::observe_current(&h, &["plugin", "remove", "acme"], &Side::Native);
    assert_eq!(got.code, Some(1), "{got:?}");
    assert!(
        got.stdout.contains("out") && got.stdout.contains("kept"),
        "{got:?}"
    );
    assert!(out.join("before").is_file() && out.join("link").is_symlink());
    assert!(h.data.join("plugins/acme").is_dir());
}

#[test]
fn adding_the_same_source_repairs_an_interrupted_replacement() {
    let h = home();
    restore(&h);
    run_setup(&h, &["plugin", "new", "Samplekit", "--no-prompt"]);
    let installed = h.data.join("plugins/samplekit");
    let saved = h.data.join("plugins/.staging");
    std::fs::rename(&installed, &saved).unwrap();
    let source = h.home.join("careerbrew-plugins/careerbrew-samplekit");
    run_setup(&h, &["plugin", "add", source.to_str().unwrap()]);
    assert!(installed.join("careerbrew-plugin.yaml").is_file());
    assert!(saved.join("careerbrew-plugin.yaml").is_file());
    run_setup(&h, &["plugin", "verify"]);
}

#[test]
fn plain_add_keeps_an_unregistered_folder() {
    let h = home();
    restore(&h);
    std::fs::write(h.data.join(".plaintext"), "").unwrap();
    let source = h.home.join("sample");
    let existing = h.data.join("plugins/sample");
    std::fs::create_dir_all(&existing).unwrap();
    std::fs::create_dir(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: sample\nversion: 0.1.0\n",
    )
    .unwrap();
    std::fs::write(existing.join("notes"), "keep").unwrap();
    let got = common::observe_current(
        &h,
        &["plugin", "add", source.to_str().unwrap()],
        &Side::Native,
    );
    assert_eq!(got.code, Some(2), "{got:?}");
    assert!(got.stdout.contains("kept"), "{got:?}");
    assert_eq!(std::fs::read(existing.join("notes")).unwrap(), b"keep");
}

#[test]
fn plain_add_also_repairs_a_missing_registered_folder() {
    let h = home();
    restore(&h);
    std::fs::write(h.data.join(".plaintext"), "").unwrap();
    let source = h.home.join("sample");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: sample\nversion: 0.1.0\n",
    )
    .unwrap();
    let args = ["plugin", "add", source.to_str().unwrap()];
    run_setup(&h, &args);
    let folder = h.data.join("plugins/sample");
    let prior = h.data.join("plugins/previous");
    std::fs::rename(&folder, &prior).unwrap();
    run_setup(&h, &args);
    assert!(prior.join("careerbrew-plugin.yaml").is_file());
    assert!(folder.join("careerbrew-plugin.yaml").is_file());
}
