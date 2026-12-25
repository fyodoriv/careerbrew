//! The plugin commands in a home `init` made, with a profile and terms
//! that the printed lines must redact (issue #1279).
mod common;
#[path = "python_need/home.rs"]
mod signed_home;
use common::{assert_same, copy_tree, observe, observe_current, restore, Home, Scenario, Side};

/// A synthetic employer name the profile marks as sensitive.
const TERM: &str = "zyxquo-works";
const PLUGIN_LOCK: &str = "plugins.lock.json";

/// Runs `args` on the saved home and saves what they left.
fn prepare(h: &Home, args: &[&str]) {
    restore(h);
    let done = observe_current(h, args, &Side::Python);
    assert_eq!(done.code, Some(0), "{}", done.stdout);
    let live = h.home.parent().unwrap();
    let saved = live.with_file_name("snap");
    std::fs::remove_dir_all(&saved).unwrap();
    copy_tree(live, &saved);
}

fn home() -> Home {
    common::strict("2026-12-03T10:00:00");
    common::prepare(&Scenario {
        id: "plugin-init",
        cli: &[&["init"]],
        files: &[("sensitive-terms.txt", "zyxquo-works\n")],
        serves: &[],
        must_refuse: false,
        odd_key_path: false,
    })
}

#[test]
fn missing_source_prints_the_clone_error() {
    let h = home();
    assert_same(&h, &["plugin", "add", "no-such-folder"], true, "plugin.add");
    assert_same(&h, &["plugin", "add", TERM], true, "plugin.add");
}

#[test]
fn absent_plugin_errors_match() {
    let h = home();
    for name in ["sample", TERM] {
        assert_same(&h, &["plugin", "remove", name], true, "plugin.remove");
        assert_same(&h, &["plugin", "update", name, "v2"], true, "plugin.update");
        assert_same(&h, &["settings", "team", name], true, "settings");
    }
    let shown = observe(&h, &["plugin", "remove", TERM], &Side::Native);
    assert!(!shown.stdout.contains(TERM), "{}", shown.stdout);
}

#[test]
fn installed_plugin_is_removed_and_a_team_selected() {
    let h = home();
    let folder = h._dir.path().join("snap").join("home").join("acme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("careerbrew-plugin.yaml"),
        "name: acme\nversion: '1'\nteam_settings: teams.yaml\n",
    )
    .unwrap();
    std::fs::write(folder.join("teams.yaml"), "crew: {}\n").unwrap();
    let source = h.home.join("acme").to_str().unwrap().to_owned();
    prepare(&h, &["plugin", "add", &source]);
    assert_same(&h, &["settings", "team", "crew"], true, "settings");
    assert_same(
        &h,
        &["plugin", "update", "acme", "v2"],
        true,
        "plugin.update",
    );
    let out = h._dir.path().join("snap/data/out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("doc.md"), "synthetic\n").unwrap();
    assert_same(&h, &["plugin", "remove", "acme"], true, "plugin.remove");
}

/// An empty source is the current folder to Python: refuse before a write.
#[test]
fn empty_source_is_left_to_python() {
    let h = home();
    let got = observe(&h, &["plugin", "add", ""], &Side::Native);
    assert_eq!(got.code, Some(64), "{}", got.stdout);
    assert!(!h.data.join("plugins").exists());
    assert!(got.events.is_empty(), "{:?}", got.events);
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

fn sealed(path: &std::path::Path) -> bool {
    let bytes = std::fs::read(path).unwrap();
    bytes.starts_with(b"gAAAAA") || bytes.starts_with(b"CBV1\n")
}

/// Change one field of the synthetic signed release in the saved home.
fn change_release(h: &Home, field: &str, value: serde_json::Value) {
    use careerbrew_vault::{store::Store, synthetic::key_for_data};
    let saved = h._dir.path().join("snap");
    let root = saved.join("records");
    let key = saved.join("home/key");
    let keys = |create| key_for_data(&root, &key, create);
    let store = Store::new(&root, true, &keys);
    let path = root.join(PLUGIN_LOCK);
    let mut lock: serde_json::Value =
        serde_json::from_str(&store.read_text(&path, None, false).unwrap().unwrap()).unwrap();
    lock["plugins"]["demo"][field] = value;
    store.write_text(&path, &lock.to_string()).unwrap();
}

#[test]
fn scaffold_retains_the_signed_release_and_its_terms() {
    common::strict("2026-12-03T10:00:00");
    let h = signed_home::snapshot(true);
    let serial = "18446744073709551617";
    change_release(&h, "serial", serde_json::from_str(serial).unwrap());
    let args = ["plugin", "new", "Samplekit", "--no-prompt"];
    let (out, _) = common::compare_live(&h, &args, true, "second plugin");
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    let listed = observe_current(&h, &["plugin", "list"], &Side::Python);
    assert!(listed.stdout.contains("demo"), "{}", listed.stdout);
    assert!(listed.stdout.contains("tag=v1"), "{}", listed.stdout);
    assert!(h.data.join("plugins/demo/terms.txt").is_file());
    assert!(h.data.join("plugins/samplekit").is_dir());
    let keys = |create| careerbrew_vault::synthetic::key_for_data(&h.data, h.key.as_ref(), create);
    let store = careerbrew_vault::store::Store::new(&h.data, true, &keys);
    let lock = store
        .read_text(&h.data.join(PLUGIN_LOCK), None, false)
        .unwrap()
        .unwrap();
    assert!(lock.contains(serial));
}

#[test]
fn scaffold_prompts_and_stores_or_skips_a_connector_token() {
    let mut h = home();
    common::fake_tools(
        &mut h,
        &[(
            "security",
            r#"test "$1" = "-i" || exit 1
            read -r command
            case "$command" in
                *" -w synthetic-test-value") touch "$CAREERBREW_HOME/work/connector-saved" ;;
                *) exit 1 ;;
            esac"#,
        )],
    );
    std::fs::write(
        h._dir.path().join("snap/data/settings.yaml"),
        "run_pages: false\n",
    )
    .unwrap();
    let args = ["plugin", "new", "Samplekit", "--connect", "slack"];
    let pty = r#"
import errno, os, pty, select, signal, sys, time
pid, fd = pty.fork()
if pid == 0:
    os.execv(sys.argv[1], sys.argv[1:])
out = b""
sent = False
deadline = time.monotonic() + 30
while True:
    if not select.select([fd], [], [], max(0, deadline - time.monotonic()))[0]:
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
        raise RuntimeError("plugin did not finish its terminal prompt")
    try:
        chunk = os.read(fd, 65536)
    except OSError as e:
        if e.errno != errno.EIO:
            raise
        break
    if not chunk:
        break
    out += chunk
    if not sent and b"token for samplekit (input hidden, Enter to skip): " in out:
        time.sleep(0.1)
        os.write(fd, os.environ["SYNTHETIC_RESPONSE"].encode() + b"\n")
        sent = True
_, status = os.waitpid(pid, 0)
sys.stdout.buffer.write(out.replace(b"\r\n", b"\n"))
sys.exit(os.waitstatus_to_exitcode(status))
"#;
    let run = |native: bool, response: &str| {
        restore(&h);
        let py = common::repo().join(".venv/bin/python");
        let mut cmd = std::process::Command::new(&py);
        cmd.arg("-c").arg(pty);
        if native {
            cmd.arg(common::BIN);
        } else {
            cmd.arg(&py).args(["-m", "careerbrew"]);
        }
        cmd.args(args);
        common::base(&mut cmd, &h);
        cmd.env("CAREERBREW_NATIVE", "off")
            .env("SYNTHETIC_RESPONSE", response);
        common::observation(&h, cmd.output().unwrap())
    };
    for response in ["", "synthetic-test-value"] {
        let want = run(false, response);
        assert_eq!(want.code, Some(0), "{want:?}");
        assert!(want.stdout.contains("Enter to skip"));
        assert!(!want.stdout.contains("synthetic-test-value"));
        assert_eq!(
            h.data.join("work/connector-saved").exists(),
            !response.is_empty()
        );
        assert_eq!(run(true, response), want);
    }
}

#[test]
fn scaffold_refuses_before_writing() {
    for case in [
        "unknown tool",
        "destination",
        "staging",
        "non-ASCII company",
        "lock key",
    ] {
        let h = home();
        let snap = h._dir.path().join("snap");
        let root = snap.join("data");
        let dest = "careerbrew-plugins/careerbrew-samplekit";
        let mut args = vec!["plugin", "new", "Samplekit", "--no-prompt"];
        match case {
            "unknown tool" => args.extend(["--connect", "unknown"]),
            "destination" => std::fs::create_dir_all(snap.join("home").join(dest)).unwrap(),
            "staging" => std::fs::create_dir_all(root.join("plugins/.staging")).unwrap(),
            "non-ASCII company" => args[2] = "Samplekít",
            "lock key" => {
                std::fs::create_dir_all(root.join("plugins")).unwrap();
                std::fs::write(root.join(PLUGIN_LOCK), r#"{"other":{}}"#).unwrap();
            }
            _ => unreachable!(),
        }
        common::assert_refused_unwritten(&h, &args, case);
        assert!(
            !h.home.join(dest).join("careerbrew-plugin.yaml").exists(),
            "{case}"
        );
    }
}

#[test]
fn overlapping_prior_term_stops_the_scaffold_before_writes() {
    let h = home();
    install_acme(
        &h,
        "sensitive_terms: terms.txt\n",
        &[("terms.txt", "Testword5\n")],
    );
    let args = ["plugin", "new", "Samplekit", "--no-prompt"];
    common::assert_refused_unwritten(&h, &args, "equal length overlap");
    assert!(!h.home.join("careerbrew-plugins").exists());
}

#[test]
fn a_failure_after_writing_the_scaffold_never_hands_off() {
    let mut h = home();
    // The copy refuses a symlink introduced by Git after the files exist.
    common::fake_tools(&mut h, &[("git", "ln -s README.md \"$5/unexpected\"")]);
    let args = ["plugin", "new", "Samplekit", "--no-prompt"];
    let out = observe(&h, &args, &Side::Native);
    assert_eq!(out.code, Some(1));
    assert_eq!(
        out.stdout,
        "plugin creation failed, check the installed copy before retrying\n"
    );
    assert!(h
        .home
        .join("careerbrew-plugins/careerbrew-samplekit/unexpected")
        .is_symlink());
    assert!(!h.data.join("plugins/samplekit").exists());
}

#[test]
fn scaffold_preserves_prior_terms_and_evidence_resources() {
    common::strict("2026-12-03T10:00:00");
    let h = home();
    install_acme(
        &h,
        "sensitive_terms: terms.txt\n",
        &[("terms.txt", "plugin created\npromotion criteria\n")],
    );
    let args = ["plugin", "new", "Samplekit", "--no-prompt"];
    let (out, _) = common::compare_live(&h, &args, true, "prior plugin term");
    assert_eq!(out.code, Some(0));
    assert!(out.stdout.contains("[REDACTED]"), "{}", out.stdout);
    assert!(!out.stdout.contains("promotion criteria"));
    assert!(!out.stdout.contains("plugin created"));
    let h = home();
    install_acme(
        &h,
        "provides:\n  evidence_sources: sources.yaml\n",
        &[("sources.yaml", "sources: []\n")],
    );
    let resource = "plugins/acme/sources.yaml";
    let original = std::fs::read(h._dir.path().join("snap/data").join(resource)).unwrap();
    assert_same(&h, &args, true, "existing evidence resource");
    assert_eq!(std::fs::read(h.data.join(resource)).unwrap(), original);
}

#[test]
fn scaffold_with_an_existing_empty_connector_map_matches_python() {
    let h = home();
    let work = h._dir.path().join("snap/data/work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("connectors.yaml"), "{}\n").unwrap();
    let args = ["plugin", "new", "Samplekit", "--no-prompt"];
    assert_same(&h, &args, true, "existing empty connector map");
}

#[test]
fn scaffold_with_a_distinct_installed_ladder_matches_python() {
    let h = home();
    install_acme(
        &h,
        "provides:\n  ladders: earlier.yaml\n",
        &[("earlier.yaml", "id: earlier-eng\n")],
    );
    let file = "plugins/acme/earlier.yaml";
    let original = std::fs::read(h._dir.path().join("snap/data").join(file)).unwrap();
    let args = ["plugin", "new", "Samplekit", "--no-prompt"];
    assert_same(&h, &args, true, "installed ladder with a different ID");
    assert_eq!(std::fs::read(h.data.join(file)).unwrap(), original);
}

#[test]
fn scaffold_keeps_a_plugin_registered_during_git_init() {
    let mut h = home();
    install_acme(
        &h,
        "sensitive_terms: terms.txt\n",
        &[("terms.txt", "promotion criteria\n")],
    );
    let incoming = h._dir.path().join("incoming");
    std::fs::create_dir(&incoming).unwrap();
    let saved = h._dir.path().join("snap/data");
    std::fs::rename(saved.join(PLUGIN_LOCK), incoming.join(PLUGIN_LOCK)).unwrap();
    std::fs::rename(saved.join("plugins/acme"), incoming.join("acme")).unwrap();
    common::with_env(&mut h, "STAGED_PLUGIN", incoming.to_str().unwrap());
    common::fake_tools(
        &mut h,
        &[(
            "git",
            r#"if [ "$1" = init ]; then
                mkdir -p "$CAREERBREW_HOME/plugins"
                cp -R "$STAGED_PLUGIN/acme" "$CAREERBREW_HOME/plugins/acme"
                cp "$STAGED_PLUGIN/plugins.lock.json" "$CAREERBREW_HOME/plugins.lock.json"
            fi"#,
        )],
    );

    let args = ["plugin", "new", "Samplekit", "--no-prompt"];
    let (want, _) = common::compare_live(&h, &args, true, "plugin registered during git init");
    assert_eq!(want.code, Some(0));
    assert!(!want.stdout.contains("promotion criteria"));
    let keys = |create| careerbrew_vault::synthetic::key_for_data(&h.data, h.key.as_ref(), create);
    let store = careerbrew_vault::store::Store::new(&h.data, true, &keys);
    let lock = store
        .read_text(&h.data.join(PLUGIN_LOCK), None, false)
        .unwrap()
        .unwrap();
    let lock: serde_json::Value = serde_json::from_str(&lock).unwrap();
    assert_eq!(lock["plugins"]["acme"]["name"], "acme");
    assert_eq!(lock["plugins"]["samplekit"]["name"], "samplekit");
}

#[test]
fn scaffold_checks_an_installed_ladder_resource_glob() {
    let h = home();
    install_acme(
        &h,
        "provides:\n  ladders: ladders/*.yaml\n",
        &[("ladders/earlier.yaml", "id: earlier-eng\n")],
    );
    let args = ["plugin", "new", "Samplekit", "--no-prompt"];
    assert_same(&h, &args, true, "nonconflicting installed ladder glob");
    assert!(h.data.join("plugins/acme/ladders/earlier.yaml").is_file());
}

#[test]
fn scaffold_defers_possible_ladder_collisions_before_writes() {
    let h = home();
    install_acme(
        &h,
        "provides:\n  ladders: clash.yaml\n",
        &[("clash.yaml", "id: samplekit-eng\n")],
    );
    let args = ["plugin", "new", "Samplekit", "--no-prompt"];
    common::assert_refused_unwritten(&h, &args, "possible ladder collision");
    assert!(!h.home.join("careerbrew-plugins").exists());
}

#[test]
fn missing_plugin_tree_stays_missing() {
    common::strict("2026-12-03T10:00:00");
    let h = signed_home::snapshot(true);
    std::fs::rename(
        h._dir.path().join("snap/records/plugins"),
        h._dir.path().join("saved-plugins"),
    )
    .unwrap();
    for args in [
        &["plugin", "new", "Samplekit", "--no-prompt"][..],
        &["plugin", "refresh"],
    ] {
        common::assert_refused_unwritten(&h, args, "missing plugin folder");
    }
}

#[test]
fn signed_refresh_hands_off_uncertain_sources_and_verifiers() {
    common::strict("2026-12-03T10:00:00");
    let mut h = signed_home::snapshot(true);
    common::with_env(&mut h, "GIT_ALLOW_PROTOCOL", "file");
    let path = h.path.clone();
    let saved = h._dir.path().join("snap/records").join(PLUGIN_LOCK);
    let original = std::fs::read(&saved).unwrap();
    let exec = h._dir.path().join("exec");
    std::fs::create_dir(&exec).unwrap();
    std::os::unix::fs::symlink("/usr/bin/ssh-keygen", exec.join("ssh-keygen")).unwrap();
    let args = ["plugin", "refresh"];
    for case in [
        "relative PATH",
        "Git verifier",
        "remote",
        "local path",
        "relative signer",
        "invalid tag",
    ] {
        h.path.clone_from(&path);
        h.env.retain(|(key, _)| key != "GIT_EXEC_PATH");
        std::fs::write(&saved, &original).unwrap();
        match case {
            "relative PATH" => {
                // It reaches the verifier from the CLI or its Git checkout.
                let parents = "../".repeat(exec.components().count() + 8);
                let relative = format!("{parents}{}", exec.strip_prefix("/").unwrap().display());
                h.path.push(':');
                h.path.push_str(&relative);
            }
            "Git verifier" => common::with_env(&mut h, "GIT_EXEC_PATH", exec.to_str().unwrap()),
            "remote" => change_release(&h, "source", "https://example.com/plugin.git".into()),
            "local path" => change_release(&h, "local_path", h.home.to_str().unwrap().into()),
            "relative signer" => change_release(&h, "signer", "signers".into()),
            "invalid tag" => {
                h.path = "/usr/bin:/bin".into();
                change_release(&h, "tag", "-invalid".into());
                let (out, _) = common::compare_live(&h, &args, true, case);
                assert_eq!(out.code, Some(2));
                assert!(out.stdout.contains("release verification failed"));
                continue;
            }
            _ => unreachable!(),
        }
        common::assert_refused_unwritten(&h, &args, case);
    }
}

#[test]
fn valid_tag_needs_both_a_signer_file_and_a_verifier() {
    common::strict("2026-12-03T10:00:00");
    let mut h = signed_home::snapshot(true);
    let args = ["plugin", "refresh"];
    common::with_env(&mut h, "GIT_ALLOW_PROTOCOL", "file");
    change_release(&h, "tag", "v1".into());
    let signer = h._dir.path().join("signers");
    assert!(signer.is_file());
    let verifier = std::path::Path::new(&h.path).join("ssh-keygen");
    assert!(!verifier.exists());
    let (out, _) = common::compare_live(&h, &args, true, "missing verifier");
    assert_eq!(out.code, Some(2));
    assert!(out.stdout.contains("release verification failed"));
    std::os::unix::fs::symlink("/usr/bin/ssh-keygen", &verifier).unwrap();
    assert!(verifier.is_file());
    let (out, _) = common::compare_live(&h, &args, true, "valid tag, signer and PATH verifier");
    assert_eq!(out.code, Some(0));
    let other = signed_home::snapshot(true);
    std::fs::copy(other._dir.path().join("signers"), &signer).unwrap();
    restore(&h);
    let before = std::fs::read(h.data.join(PLUGIN_LOCK)).unwrap();
    let (out, _) = common::compare_live(&h, &args, true, "wrong signer");
    assert_eq!(out.code, Some(2));
    assert!(out.stdout.contains("release verification failed"));
    assert_eq!(std::fs::read(h.data.join(PLUGIN_LOCK)).unwrap(), before);
    std::fs::remove_file(signer).unwrap();
    let (out, _) = common::compare_live(&h, &args, true, "missing signer file");
    assert_eq!(out.code, Some(2));
    assert!(out.stdout.contains("release verification failed"));
}

/// In a home with a key file Python seals the new lock, and so does Rust.
#[test]
fn removal_in_a_home_with_a_key_file_seals_the_lock_as_python_does() {
    let h = home();
    install_acme(&h, "", &[]);
    assert!(std::path::Path::new(&h.key).is_file());
    let lock = h.data.join("plugins.lock.json");
    for side in [Side::Python, Side::Native] {
        let removed = observe(&h, &["plugin", "remove", "acme"], &side);
        assert_eq!(removed.code, Some(0), "{}", removed.stdout);
        assert!(sealed(&lock));
        let listed = observe_current(&h, &["plugin", "list"], &Side::Python);
        assert!(
            listed.stdout.starts_with("no plugins installed"),
            "{}",
            listed.stdout
        );
    }
    assert_same(&h, &["plugin", "remove", "acme"], true, "plugin.remove");
}

#[test]
fn removal_redacts_a_plugin_named_like_the_employer() {
    let h = home();
    prepare(&h, &["data", "set", "profile.yaml", "--employer", "acme"]);
    install_acme(&h, "", &[]);
    assert_same(&h, &["plugin", "remove", "acme"], true, "plugin.remove");
    let shown = observe(&h, &["plugin", "remove", "acme"], &Side::Native);
    assert!(!shown.stdout.contains("acme"), "{}", shown.stdout);
}

/// The plugin's own terms go with it, so its name prints after removal.
#[test]
fn removal_of_a_plugin_whose_terms_hold_its_name() {
    let h = home();
    install_acme(
        &h,
        "sensitive_terms: terms.txt\n",
        &[("terms.txt", "acme\n")],
    );
    assert_same(&h, &["plugin", "remove", "acme"], true, "plugin.remove");
}

/// A refused `plugin add` or `remove`: nothing printed, logged or deleted.
fn refused(h: &Home, args: &[&str]) {
    let got = observe(h, args, &Side::Native);
    assert_eq!(got.code, Some(64), "{args:?}: {}", got.stdout);
    let removed = got.events.iter().any(|row| row.contains("plugin.remove"));
    assert!(!removed, "{args:?}: {:?}", got.events);
}

#[test]
fn remote_fetch_errors_match_python_and_an_unresolved_home_path_hands_over() {
    let mut h = home();
    common::fake_tools(
        &mut h,
        &[("git", "echo fixture-clone-unavailable >&2; exit 1")],
    );
    for source in [
        "host:repo",
        "https://example.com/x.git",
        "ssh://example.com/x.git",
    ] {
        let args = ["plugin", "add", source];
        assert!(assert_same(&h, &args, true, source));
        assert!(!h.data.join("plugins").join("acme").exists());
    }
    let unresolved = ["plugin", "add", "~/nope"];
    common::assert_refused_unwritten(&h, &unresolved, "home-relative source");
    assert!(!assert_same(&h, &unresolved, false, "home-relative source"));
    restore(&h);
    refused(&h, &["plugin", "add", "--", "-nope"]);
    assert!(!h.data.join("plugins").exists());
}

#[test]
fn a_missing_path_beside_a_git_folder_stays_with_python() {
    let h = home();
    let bare = h._dir.path().join("snap").join("home").join("foo.git");
    let made = std::process::Command::new("/usr/bin/git")
        .args(["init", "--quiet", "--bare"])
        .arg(&bare)
        .status()
        .unwrap();
    assert!(made.success());
    let source = h.home.join("foo").to_str().unwrap().to_owned();
    refused(&h, &["plugin", "add", &source]);
    assert!(!h.data.join("plugins").exists());
}

#[test]
fn removal_in_an_odd_data_root_stays_with_python() {
    for folder in ["donn\u{e9}es", "x/.git/records"] {
        let mut h = home();
        let root = h.home.join(folder);
        h.env
            .push(("CAREERBREW_HOME".into(), root.to_str().unwrap().into()));
        prepare(&h, &["init"]);
        install_acme(&h, "", &[]);
        refused(&h, &["plugin", "remove", "acme"]);
        assert!(root.join("plugins/acme").is_dir(), "{folder}");
    }
}

#[test]
fn removal_of_a_linked_plugin_folder_stays_with_python() {
    let h = home();
    install_acme(&h, "", &[]);
    let saved = h._dir.path().join("snap");
    std::fs::rename(saved.join("data/plugins/acme"), saved.join("home/moved")).unwrap();
    std::os::unix::fs::symlink(h.home.join("moved"), saved.join("data/plugins/acme")).unwrap();
    refused(&h, &["plugin", "remove", "acme"]);
    assert!(h.home.join("moved/careerbrew-plugin.yaml").is_file());
    assert!(h.data.join("plugins/acme").exists());
}

#[test]
fn local_add_preserves_another_plugin_and_uses_its_redaction_terms() {
    let h = home();
    install_acme(
        &h,
        "sensitive_terms: terms.txt\n",
        &[("terms.txt", "second-plugin\n")],
    );
    let folder = h._dir.path().join("snap/home").join("second-plugin");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("careerbrew-plugin.yaml"),
        "name: second-plugin\nversion: '1'\n",
    )
    .unwrap();
    let source = h.home.join("second-plugin");
    let args = ["plugin", "add", source.to_str().unwrap()];
    assert!(assert_same(&h, &args, true, "another plugin is installed"));
    let run = |side| {
        let result = observe(&h, &args, side);
        assert_eq!(result.code, Some(0));
        assert!(result.stdout.contains("[REDACTED]"), "{result:?}");
        assert!(!result.stdout.contains("second-plugin"), "{result:?}");
        let listed = observe_current(&h, &["plugin", "list"], side);
        assert_eq!(listed.code, Some(0));
        assert!(listed.stdout.contains("acme"), "{listed:?}");
        assert!(h
            .data
            .join("plugins/second-plugin/careerbrew-plugin.yaml")
            .is_file());
        listed
    };
    assert_eq!(run(&Side::Native), run(&Side::Python));

    prepare(&h, &args);
    let moved = h._dir.path().join("snap/home").join("moved-second-plugin");
    std::fs::rename(&folder, &moved).unwrap();
    let new_source = h.home.join("moved-second-plugin");
    let add_again = ["plugin", "add", new_source.to_str().unwrap()];
    assert!(assert_same(
        &h,
        &add_again,
        true,
        "re-add a moved source alongside another plugin"
    ));
    prepare(&h, &add_again);

    let first = h._dir.path().join("snap/home").join("acme");
    let second = moved;
    std::fs::write(first.join("terms.txt"), "synthetic-updated-term\n").unwrap();
    std::fs::write(second.join("new.txt"), "synthetic added file\n").unwrap();
    let args = ["plugin", "refresh"];
    assert!(assert_same(
        &h,
        &args,
        true,
        "refresh multiple local plugins"
    ));
    let result = observe(&h, &args, &Side::Native);
    assert_eq!(result.code, Some(0), "{result:?}");
    assert!(result
        .stdout
        .contains("refreshed 2 plugin(s): acme, second-plugin"));
    assert_eq!(
        std::fs::read(h.data.join("plugins/second-plugin/new.txt")).unwrap(),
        b"synthetic added file\n"
    );
}

/// Change the saved installed copy the way a person or Finder does.
fn edit_installed(h: &Home, name: &str) {
    let copy = h._dir.path().join("snap/data/plugins").join(name);
    std::fs::write(copy.join(".DS_Store"), "synthetic finder file\n").unwrap();
    std::fs::write(copy.join("note.txt"), "edited copy\n").unwrap();
}

#[test]
fn readding_over_an_edited_installed_copy_matches_python() {
    let home = home();
    install_acme(&home, "", &[("note.txt", "source version\n")]);
    edit_installed(&home, "acme");
    let source = home.home.join("acme");
    let args = ["plugin", "add", source.to_str().unwrap()];
    assert!(assert_same(&home, &args, true, "add over an edited copy"));
}

#[test]
fn refreshing_one_edited_installed_copy_matches_python() {
    let home = home();
    install_acme(&home, "", &[("note.txt", "source version\n")]);
    edit_installed(&home, "acme");
    let args = ["plugin", "refresh"];
    assert!(assert_same(&home, &args, true, "refresh an edited copy"));
}

#[test]
fn refreshing_two_plugins_with_an_edited_copy_matches_python() {
    let home = home();
    install_acme(&home, "", &[("note.txt", "source version\n")]);
    let folder = home._dir.path().join("snap/home").join("second");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("careerbrew-plugin.yaml"),
        "name: second\nversion: '1'\n",
    )
    .unwrap();
    let source = home.home.join("second");
    prepare(&home, &["plugin", "add", source.to_str().unwrap()]);
    edit_installed(&home, "acme");
    let args = ["plugin", "refresh"];
    assert!(assert_same(
        &home,
        &args,
        true,
        "refresh with an edited copy"
    ));
}

#[test]
fn remote_add_and_refresh_match_python_without_a_live_server() {
    let mut h = home();
    common::fake_tools(
        &mut h,
        &[(
            "git",
            r#"
set -eu
target=
for arg in "$@"; do
    source=$target
    target=$arg
done
case "$source" in
  https://example.com/*|ssh://example.com/*|host:repo) ;;
  *) exit 1 ;;
esac
mkdir -p "$target"
printf 'name: remote-plugin\nversion: 1.0.0\n' > "$target/careerbrew-plugin.yaml"
"#,
        )],
    );
    let saved = h._dir.path().join("snap/data");
    std::fs::write(saved.join(".plaintext"), "").unwrap();
    for source in [
        "https://example.com/plugin.git",
        "ssh://example.com/plugin.git",
        "host:repo",
    ] {
        let args = ["plugin", "add", source];
        assert!(assert_same(&h, &args, true, source));
    }
    prepare(&h, &["plugin", "add", "https://example.com/plugin.git"]);
    assert!(assert_same(
        &h,
        &["plugin", "refresh"],
        true,
        "remote refresh"
    ));
}

#[test]
fn remote_add_deploys_commands_from_a_supported_checkout() {
    let mut h = home();
    common::fake_tools(
        &mut h,
        &[
            (
                "git",
                r#"
set -eu
for target do :; done
mkdir -p "$target"
printf 'name: remote-command\nversion: 1.0.0\nprovides: {commands: helper.md}\n' > "$target/careerbrew-plugin.yaml"
printf '# Synthetic helper\n' > "$target/helper.md"
"#,
            ),
            (
                "agentbrew",
                "test \"$*\" = 'sync --only commands' && test -f Agentfile.yaml",
            ),
        ],
    );
    let saved = h._dir.path().join("snap").join("data");
    std::fs::write(saved.join(".plaintext"), "").unwrap();
    let args = ["plugin", "add", "https://example.com/plugin.git"];
    assert_same(&h, &args, true, "remote command plugin");
    let data = std::fs::read_to_string(h.data.join("agentbrew/Agentfile.yaml")).unwrap();
    assert!(data.contains("remote-command/helper.md"));
    prepare(&h, &args);
    let relocated = ["plugin", "add", "ssh://example.com/relocated.git"];
    assert!(assert_same(
        &h,
        &relocated,
        true,
        "re-add a remote command plugin"
    ));
    prepare(&h, &relocated);
    assert_same(&h, &["plugin", "refresh"], true, "refresh remote commands");

    let source = h.home.join("local-companion");
    let saved = h._dir.path().join("snap/home").join("local-companion");
    std::fs::create_dir_all(&saved).unwrap();
    std::fs::write(
        saved.join("careerbrew-plugin.yaml"),
        "name: local-companion\nversion: '1'\nprovides: {commands: local.md}\n",
    )
    .unwrap();
    std::fs::write(saved.join("local.md"), "# Local synthetic helper\n").unwrap();
    prepare(&h, &["plugin", "add", source.to_str().unwrap()]);
    std::fs::write(saved.join("local.md"), "# Refreshed synthetic helper\n").unwrap();
    let args = ["plugin", "refresh"];
    assert!(assert_same(
        &h,
        &args,
        true,
        "refresh local and remote commands together"
    ));
    let result = observe(&h, &args, &Side::Native);
    assert_eq!(result.code, Some(0), "{result:?}");
    assert!(result.stdout.contains("local-companion, remote-command"));
    let fragment = std::fs::read_to_string(h.data.join("agentbrew/Agentfile.yaml")).unwrap();
    assert!(fragment.contains("local-companion/local.md"), "{fragment}");
    assert!(fragment.contains("remote-command/helper.md"), "{fragment}");
}

#[test]
fn plugin_purge_matches_python_on_existing_inbox_and_evidence() {
    let h = home();
    install_acme(&h, "", &[]);
    let saved = h._dir.path().join("snap/data");
    std::fs::write(saved.join(".plaintext"), "").unwrap();
    let removed = r#"{"id":"removed","origin":"plugin:acme"}"#;
    let kept = r#"{"id":"kept","origin":"plugin:other"}"#;
    for (path, text) in [
        (
            "day/inbox.json",
            format!(r#"{{"items":[{removed},{kept}]}}"#),
        ),
        ("work/evidence.jsonl", format!("{removed}\n{kept}\n")),
        ("work/.evidence.jsonl.lock", String::new()),
    ] {
        let path = saved.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let args = ["plugin", "remove", "acme", "--purge-data"];
    assert!(assert_same(
        &h,
        &args,
        true,
        "purge existing plugin evidence"
    ));
    let got = observe(&h, &args, &Side::Native);
    assert!(got.stdout.contains("purged 2 record(s)"), "{got:?}");
    for file in ["day/inbox.json", "work/evidence.jsonl"] {
        let text = std::fs::read_to_string(h.data.join(file)).unwrap();
        assert!(text.contains("kept"), "{file}");
        assert!(!text.contains("removed"), "{file}");
    }

    std::fs::write(saved.join("work/evidence.jsonl"), "damaged\n").unwrap();
    let got = observe(&h, &args, &Side::Native);
    assert_eq!(got.code, Some(2), "{got:?}");
    assert!(h.data.join("plugins/acme").is_dir());
    assert_eq!(
        std::fs::read(h.data.join("work/evidence.jsonl")).unwrap(),
        b"damaged\n"
    );
}

#[cfg(target_os = "linux")]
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

#[test]
fn local_add_redacts_terms_from_a_sealed_source() {
    let h = home();
    let saved = h._dir.path().join("snap");
    let source = saved.join("home/sealed-source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: sealed-source\nversion: '1'\nsensitive_terms: terms.txt\n",
    )
    .unwrap();
    let live = h.home.parent().unwrap();
    let key_file = saved.join(std::path::Path::new(&h.key).strip_prefix(live).unwrap());
    let key = std::fs::read_to_string(key_file).unwrap();
    std::fs::write(
        source.join("terms.txt"),
        careerbrew_vault::seal(key.trim(), b"sealed-source\n").unwrap(),
    )
    .unwrap();
    let path = h.home.join("sealed-source");
    let args = ["plugin", "add", path.to_str().unwrap()];
    assert!(assert_same(&h, &args, true, "sealed source terms"));
    let got = observe(&h, &args, &Side::Native);
    assert!(got.stdout.contains("[REDACTED]"), "{got:?}");
    assert!(!got.stdout.contains("sealed-source"), "{got:?}");
}

#[test]
fn plugin_add_copies_a_colon_in_a_local_folder_without_running_git() {
    let mut h = home();
    let source = h._dir.path().join("snap").join("home").join("work:plugin");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: colon-plugin\nversion: '1'\n",
    )
    .unwrap();
    common::fake_tools(&mut h, &[("git", "touch \"$HOME/git-ran\"; exit 1")]);
    let run = |side| {
        restore(&h);
        let got = common::observe_configured(&h, &["plugin", "add", "work:plugin"], side, |cmd| {
            cmd.current_dir(&h.home);
        });
        assert_eq!(got.code, Some(0), "{got:?}");
        assert!(!h.home.join("git-ran").exists());
        assert!(h
            .data
            .join("plugins/colon-plugin/careerbrew-plugin.yaml")
            .is_file());
        got
    };
    assert_eq!(run(&Side::Native), run(&Side::Python));
}

#[test]
fn local_plugins_with_distinct_ladder_ids_install_and_refresh() {
    let h = home();
    install_acme(
        &h,
        "provides: {ladders: ladder.yaml}\n",
        &[("ladder.yaml", "id: base-ladder\n")],
    );
    let saved = h._dir.path().join("snap");
    std::fs::write(saved.join("data/.plaintext"), "").unwrap();
    let folder = saved.join("home").join("second-ladder-plugin");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("careerbrew-plugin.yaml"),
        "name: second-ladder-plugin\nversion: '1'\nprovides: {ladders: ladder.yaml}\n",
    )
    .unwrap();
    std::fs::write(folder.join("ladder.yaml"), "id: second-ladder\n").unwrap();
    let source = h.home.join("second-ladder-plugin");
    let args = ["plugin", "add", source.to_str().unwrap()];
    assert_same(&h, &args, true, "distinct plugin ladders");
    prepare(&h, &args);
    assert_same(&h, &["plugin", "refresh"], true, "refresh distinct ladders");
}

#[test]
fn adding_an_extension_keeps_its_base_and_inherits_a_replaceable_default() {
    let h = home();
    install_acme(&h, "settings_defaults: {ladder: base-ladder}\n", &[]);
    let saved = h._dir.path().join("snap");
    std::fs::write(saved.join("data/.plaintext"), "").unwrap();
    let folder = saved.join("home/acme-extension");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("careerbrew-plugin.yaml"),
        "name: acme-extension\nversion: '1'\nextends: acme\nsettings_defaults: {ladder: extension-ladder}\n",
    )
    .unwrap();
    let path = h.home.join("acme-extension");
    let args = ["plugin", "add", path.to_str().unwrap()];
    assert_same(&h, &args, true, "local extension");
    let got = observe(&h, &args, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert!(h.data.join("plugins/acme/careerbrew-plugin.yaml").is_file());
    let text = std::fs::read_to_string(h.data.join("settings.yaml")).unwrap();
    assert!(text.contains("ladder: extension-ladder"), "{text}");
}

#[test]
fn refresh_applies_a_base_before_its_local_extension() {
    let h = home();
    let saved = h._dir.path().join("snap");
    std::fs::write(saved.join("data/.plaintext"), "").unwrap();
    for (name, manifest) in [
        (
            "zz-base",
            "name: zz-base\nversion: '1'\nsettings_defaults: {ladder: base-ladder}\n",
        ),
        (
            "aa-extension",
            "name: aa-extension\nversion: '1'\nextends: zz-base\n",
        ),
    ] {
        let folder = saved.join("home").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("careerbrew-plugin.yaml"), manifest).unwrap();
        let source = h.home.join(name);
        prepare(&h, &["plugin", "add", source.to_str().unwrap()]);
    }
    std::fs::write(
        saved.join("home").join("aa-extension/careerbrew-plugin.yaml"),
        "name: aa-extension\nversion: '2'\nextends: zz-base\nsettings_defaults: {ladder: extension-ladder}\n",
    )
    .unwrap();
    let args = ["plugin", "refresh"];
    assert_same(&h, &args, true, "refresh a base and an extension");
    let got = observe(&h, &args, &Side::Native);
    assert_eq!(got.stdout, "refreshed 2 plugin(s): zz-base, aa-extension\n");
    assert!(std::fs::read_to_string(h.data.join("settings.yaml"))
        .unwrap()
        .contains("ladder: extension-ladder"));
}

#[test]
fn first_command_plugin_writes_its_fragment_and_runs_agentbrew() {
    let mut h = home();
    let saved = h._dir.path().join("snap");
    std::fs::write(saved.join("data/.plaintext"), "").unwrap();
    let folder = saved.join("home/command-plugin");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("careerbrew-plugin.yaml"),
        "name: command-plugin\nversion: '1'\nprovides: {commands: helper.md}\n",
    )
    .unwrap();
    std::fs::write(folder.join("helper.md"), "# Synthetic helper\n").unwrap();
    common::fake_tools(
        &mut h,
        &[(
            "agentbrew",
            r#"
set -eu
test "$*" = 'sync --only commands'
test -f Agentfile.yaml
printf 'deployed
' > "$HOME/agentbrew-ran"
"#,
        )],
    );
    let source = h.home.join("command-plugin");
    let args = ["plugin", "add", source.to_str().unwrap()];
    let run = |side| {
        let got = observe(&h, &args, side);
        assert_eq!(got.code, Some(0), "{got:?}");
        assert_eq!(
            std::fs::read(h.home.join("agentbrew-ran")).unwrap(),
            b"deployed\n"
        );
        let fragment = std::fs::read_to_string(h.data.join("agentbrew/Agentfile.yaml")).unwrap();
        assert!(
            fragment.contains("plugins/command-plugin/helper.md"),
            "{fragment}"
        );
        (got, fragment)
    };
    assert_eq!(run(&Side::Native), run(&Side::Python));
}

#[test]
fn adding_a_second_command_plugin_keeps_both_sources() {
    let mut h = home();
    let saved = h._dir.path().join("snap");
    std::fs::write(saved.join("data/.plaintext"), "").unwrap();
    for (name, cmd) in [("first-cmd", "first.md"), ("second-cmd", "second.md")] {
        let source = saved.join("home").join(name);
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("careerbrew-plugin.yaml"),
            format!("name: {name}\nversion: '1'\nprovides: {{commands: {cmd}}}\n"),
        )
        .unwrap();
        std::fs::write(source.join(cmd), "# Synthetic command\n").unwrap();
    }
    common::fake_tools(
        &mut h,
        &[(
            "agentbrew",
            "test \"$*\" = 'sync --only commands' && test -f Agentfile.yaml",
        )],
    );
    let first = h.home.join("first-cmd");
    let second = h.home.join("second-cmd");
    let run = |side| {
        restore(&h);
        let initial = common::observe_current(
            &h,
            &["plugin", "add", first.to_str().unwrap()],
            &Side::Python,
        );
        assert_eq!(initial.code, Some(0), "{initial:?}");
        let got = common::observe_current(&h, &["plugin", "add", second.to_str().unwrap()], side);
        assert_eq!(got.code, Some(0), "{got:?}");
        let fragment = std::fs::read_to_string(h.data.join("agentbrew/Agentfile.yaml")).unwrap();
        assert!(fragment.contains("first-cmd/first.md"));
        assert!(fragment.contains("second-cmd/second.md"));
        (got, fragment)
    };
    assert_eq!(run(&Side::Native), run(&Side::Python));
    prepare(&h, &["plugin", "add", first.to_str().unwrap()]);
    prepare(&h, &["plugin", "add", second.to_str().unwrap()]);
    std::fs::write(
        saved.join("home").join("first-cmd/first.md"),
        "# Updated command\n",
    )
    .unwrap();
    assert_same(
        &h,
        &["plugin", "refresh"],
        true,
        "refresh both command plugins",
    );
    assert_eq!(
        std::fs::read(h.data.join("plugins/first-cmd/first.md")).unwrap(),
        b"# Updated command\n"
    );
}

#[test]
fn removing_a_command_plugin_updates_the_managed_fragment() {
    let mut h = home();
    let saved = h._dir.path().join("snap");
    std::fs::write(saved.join("data/.plaintext"), "").unwrap();
    let source = saved.join("home").join("remove-command");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: remove-command\nversion: '1'\nprovides: {commands: remove-helper.md}\n",
    )
    .unwrap();
    std::fs::write(source.join("remove-helper.md"), "# Synthetic helper\n").unwrap();
    common::fake_tools(
        &mut h,
        &[(
            "agentbrew",
            "test \"$*\" = 'sync --only commands' && test -f Agentfile.yaml",
        )],
    );
    let outputs = h.home.join("managed-commands");
    common::with_env(&mut h, "CAREERBREW_COMMANDS_DIR", outputs.to_str().unwrap());
    let source = h.home.join("remove-command");
    let run = |side| {
        restore(&h);
        let add = common::observe_current(
            &h,
            &["plugin", "add", source.to_str().unwrap()],
            &Side::Python,
        );
        assert_eq!(add.code, Some(0), "{add:?}");
        let got = common::observe_current(&h, &["plugin", "remove", "remove-command"], side);
        assert_eq!(got.code, Some(0), "{got:?}");
        let fragment = std::fs::read(h.data.join("agentbrew/Agentfile.yaml")).unwrap();
        assert_eq!(fragment, b"commands: []\n");
        assert!(!h.data.join("plugins/remove-command").exists());
        assert!(source.join("remove-helper.md").is_file());
        got
    };
    assert_eq!(run(&Side::Native), run(&Side::Python));
}

#[test]
fn refresh_redeploys_an_owned_local_command() {
    let mut h = home();
    let saved = h._dir.path().join("snap");
    std::fs::write(saved.join("data/.plaintext"), "").unwrap();
    let source = saved.join("home").join("refresh-plugin");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: refresh-plugin\nversion: '1'\nprovides: {commands: refresh-helper.md}\n",
    )
    .unwrap();
    std::fs::write(source.join("refresh-helper.md"), "# Synthetic helper\n").unwrap();
    common::fake_tools(
        &mut h,
        &[(
            "agentbrew",
            "test \"$*\" = 'sync --only commands' && test -f Agentfile.yaml",
        )],
    );
    let outputs = h.home.join("managed-commands");
    common::with_env(&mut h, "CAREERBREW_COMMANDS_DIR", outputs.to_str().unwrap());
    let source = h.home.join("refresh-plugin");
    let run = |side| {
        restore(&h);
        let installed = common::observe_current(
            &h,
            &["plugin", "add", source.to_str().unwrap()],
            &Side::Python,
        );
        assert_eq!(installed.code, Some(0), "{installed:?}");
        std::fs::write(source.join("refresh-helper.md"), "# Updated helper\n").unwrap();
        let refreshed = common::observe_current(&h, &["plugin", "refresh"], side);
        assert_eq!(refreshed.code, Some(0), "{refreshed:?}");
        assert_eq!(
            std::fs::read(h.data.join("plugins/refresh-plugin/refresh-helper.md")).unwrap(),
            b"# Updated helper\n"
        );
        refreshed
    };
    assert_eq!(run(&Side::Native), run(&Side::Python));
}

/// Without the right key or a readable lock, `plugin remove` changes nothing.
#[test]
fn removal_refuses_before_a_write_when_the_lock_cannot_be_used() {
    for case in ["missing key", "wrong key", "damaged lock"] {
        let h = home();
        install_acme(&h, "", &[]);
        let saved = h._dir.path().join("snap");
        // Start each invocation without the successful install's events.
        std::fs::remove_file(saved.join("data/logs/events.jsonl")).unwrap();
        let live = h.home.parent().unwrap();
        let key = saved.join(std::path::Path::new(&h.key).strip_prefix(live).unwrap());
        let lock = saved.join("data/plugins.lock.json");
        assert!(sealed(&lock), "{case}");
        match case {
            "missing key" => std::fs::remove_file(&key).unwrap(),
            "wrong key" => std::fs::write(&key, format!("{}=\n", "A".repeat(43))).unwrap(),
            _ => {
                let mut bytes = std::fs::read(&lock).unwrap();
                bytes.truncate(bytes.len() / 2);
                std::fs::write(&lock, bytes).unwrap();
            }
        }
        let before = std::fs::read(&lock).unwrap();
        common::assert_refused_unwritten(&h, &["plugin", "remove", "acme"], case);
        if case == "missing key" {
            for args in [
                &["plugin", "refresh"][..],
                &["plugin", "update", "acme", "v2"],
                &["settings", "team", "crew"],
            ] {
                common::assert_refused_unwritten(&h, args, case);
            }
        }
        assert!(!assert_same(&h, &["plugin", "remove", "acme"], false, case));
        assert_eq!(
            std::fs::read(h.data.join("plugins.lock.json")).unwrap(),
            before
        );
        assert!(h.data.join("plugins/acme").is_dir(), "{case}");
    }
}

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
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

/// A home with one installed command plugin and its own command folder.
fn command_home() -> Home {
    let mut h = home();
    let saved = h._dir.path().join("snap");
    std::fs::write(saved.join("data/.plaintext"), "").unwrap();
    for (name, command) in [("helper", "helper.md"), ("other", "other.md")] {
        let source = saved.join("home").join(name);
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("careerbrew-plugin.yaml"),
            format!("name: {name}\nversion: '1'\nprovides: {{commands: {command}}}\n"),
        )
        .unwrap();
        std::fs::write(source.join(command), "# Synthetic command\n").unwrap();
    }
    common::fake_tools(
        &mut h,
        &[(
            "agentbrew",
            "test \"$*\" = 'sync --only commands' && test -f Agentfile.yaml",
        )],
    );
    let outputs = h.home.join("managed-commands");
    common::with_env(&mut h, "CAREERBREW_COMMANDS_DIR", outputs.to_str().unwrap());
    let source = h.home.join("helper");
    prepare(&h, &["plugin", "add", source.to_str().unwrap()]);
    h
}

/// Refresh, remove and a second add, each compared with Python.
fn command_changes_match(h: &Home, label: &str) {
    let other = h.home.join("other");
    for args in [
        &["plugin", "refresh"][..],
        &["plugin", "remove", "helper"],
        &["plugin", "add", other.to_str().unwrap()],
    ] {
        assert!(assert_same(h, args, true, label));
    }
}

#[test]
fn a_missing_command_fragment_is_written_again_like_python() {
    let h = command_home();
    let saved = h._dir.path().join("snap/data/agentbrew/Agentfile.yaml");
    std::fs::remove_file(saved).unwrap();
    command_changes_match(&h, "missing fragment");
}

#[test]
fn a_stale_command_fragment_is_written_again_like_python() {
    let h = command_home();
    let saved = h._dir.path().join("snap/data/agentbrew/Agentfile.yaml");
    std::fs::write(saved, "commands:\n- /synthetic/moved/helper.md\n").unwrap();
    command_changes_match(&h, "stale fragment");
}

/// An older install left a copy of the command in the output folder.
fn legacy_copy(h: &Home, text: &str) {
    let outputs = h._dir.path().join("snap/home").join("managed-commands");
    std::fs::create_dir_all(&outputs).unwrap();
    std::fs::write(outputs.join("helper.md"), text).unwrap();
}

#[test]
fn an_untouched_legacy_command_is_archived_like_python() {
    let h = command_home();
    legacy_copy(&h, "# Synthetic command\n");
    command_changes_match(&h, "untouched legacy command");
}

#[test]
fn an_edited_legacy_command_is_kept_like_python() {
    let h = command_home();
    legacy_copy(&h, "# My own edit\n");
    command_changes_match(&h, "edited legacy command");
}

#[test]
fn readding_a_plain_versioned_plugin_over_an_edited_copy_matches_python() {
    let h = home();
    let folder = h._dir.path().join("snap/home").join("demo");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("careerbrew-plugin.yaml"),
        "name: demo\nversion: 1.0.0\n",
    )
    .unwrap();
    let source = h.home.join("demo");
    let args = ["plugin", "add", source.to_str().unwrap()];
    prepare(&h, &args);
    edit_installed(&h, "demo");
    assert!(assert_same(
        &h,
        &args,
        true,
        "plain version over an edited copy"
    ));
}

#[test]
fn refreshing_two_command_plugins_without_a_fragment_matches_python() {
    let h = command_home();
    let other = h.home.join("other");
    prepare(&h, &["plugin", "add", other.to_str().unwrap()]);
    let saved = h._dir.path().join("snap/data/agentbrew/Agentfile.yaml");
    std::fs::remove_file(saved).unwrap();
    assert!(assert_same(
        &h,
        &["plugin", "refresh"],
        true,
        "two command plugins, no fragment"
    ));
}

#[test]
fn an_invalid_time_zone_stops_a_local_add_before_writing() {
    let h = home();
    let saved = h._dir.path().join("snap");
    let folder = saved.join("home/demo");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("careerbrew-plugin.yaml"),
        "name: demo\nversion: '1'\n",
    )
    .unwrap();
    std::fs::write(saved.join("data/settings.yaml"), "timezone: Mars/Olympus\n").unwrap();
    restore(&h);
    let mut before = Vec::new();
    common::walk(&h.data, &h.data, &mut before);
    before.sort();
    let source = h.home.join("demo");
    let got = observe(
        &h,
        &["plugin", "add", source.to_str().unwrap()],
        &Side::Native,
    );
    assert_eq!(got.code, Some(64), "{got:?}");
    assert_eq!(got.files, before, "{got:?}");
}

/// A source folder in the saved home, with the given manifest and files.
fn folder(h: &Home, name: &str, manifest: &str, files: &[(&str, &str)]) -> String {
    let source = h._dir.path().join("snap/home").join(name);
    std::fs::create_dir_all(&source).unwrap();
    if !manifest.is_empty() {
        std::fs::write(source.join("careerbrew-plugin.yaml"), manifest).unwrap();
    }
    for (file, text) in files {
        std::fs::write(source.join(file), text).unwrap();
    }
    h.home.join(name).to_str().unwrap().to_owned()
}

#[test]
fn a_plugin_folder_python_refuses_gets_the_same_line() {
    let h = home();
    for (name, manifest) in [
        ("no-manifest", ""),
        ("bad-name", "name: Bad\nversion: '1'\n"),
        ("no-version", "name: demo\n"),
        (
            "unknown-kind",
            "name: demo\nversion: '1'\nprovides: {widgets: a.yaml}\n",
        ),
        (
            "missing-path",
            "name: demo\nversion: '1'\nprovides: {ladders: none.yaml}\n",
        ),
        (
            "too-new",
            "name: demo\nversion: '1'\nrequires: '>=999.0.0'\n",
        ),
        (
            "no-base",
            "name: demo\nversion: '1'\nextends: absent-base\n",
        ),
    ] {
        let source = folder(&h, name, manifest, &[]);
        assert!(assert_same(&h, &["plugin", "add", &source], true, name));
    }
}

#[test]
fn a_second_plugin_with_the_same_ladder_id_is_refused_like_python() {
    let h = home();
    let manifest =
        |name: &str| format!("name: {name}\nversion: '1'\nprovides: {{ladders: ladder.yaml}}\n");
    let ladder = [("ladder.yaml", "id: synthetic-ladder\nlevels: []\n")];
    let first = folder(&h, "first", &manifest("first"), &ladder);
    let second = folder(&h, "second", &manifest("second"), &ladder);
    prepare(&h, &["plugin", "add", &first]);
    assert!(assert_same(
        &h,
        &["plugin", "add", &second],
        true,
        "same ladder"
    ));
}

#[test]
fn a_linked_source_folder_is_added_like_python() {
    let h = home();
    folder(
        &h,
        "real",
        "name: linked\nversion: '1'\nteam_settings: teams.yaml\n",
        &[("teams.yaml", "crew: {}\n")],
    );
    let links = h._dir.path().join("snap/home");
    std::os::unix::fs::symlink("real", links.join("link")).unwrap();
    let link = h.home.join("link").to_str().unwrap().to_owned();
    assert!(assert_same(
        &h,
        &["plugin", "add", &link],
        true,
        "linked folder"
    ));
}

#[test]
fn a_refresh_python_refuses_gets_the_same_line() {
    for (label, manifest) in [("moved", ""), ("broken", "name: Bad\nversion: '1'\n")] {
        let h = home();
        let source = folder(&h, "acme", "name: acme\nversion: '1'\n", &[]);
        prepare(&h, &["plugin", "add", &source]);
        let saved = h._dir.path().join("snap/home").join("acme");
        if manifest.is_empty() {
            std::fs::remove_dir_all(saved).unwrap();
        } else {
            std::fs::write(saved.join("careerbrew-plugin.yaml"), manifest).unwrap();
        }
        assert!(assert_same(&h, &["plugin", "refresh"], true, label));
    }
}

#[test]
fn a_refused_second_refresh_keeps_the_first_like_python() {
    let h = home();
    let first = folder(&h, "first", "name: first\nversion: '1'\n", &[]);
    let second = folder(&h, "second", "name: second\nversion: '1'\n", &[]);
    prepare(&h, &["plugin", "add", &first]);
    prepare(&h, &["plugin", "add", &second]);
    let saved = h._dir.path().join("snap/home");
    std::fs::write(
        saved.join("first/careerbrew-plugin.yaml"),
        "name: first\nversion: '2'\n",
    )
    .unwrap();
    std::fs::remove_dir_all(saved.join("second")).unwrap();
    assert!(assert_same(
        &h,
        &["plugin", "refresh"],
        true,
        "partial refresh"
    ));
}

#[test]
fn unicode_folder_version_and_settings_are_added_like_python() {
    let h = home();
    let saved = h._dir.path().join("snap/data");
    std::fs::write(saved.join("settings.yaml"), "name: Zo\u{eb} Synthetic\n").unwrap();
    let source = folder(
        &h,
        "plug\u{ed}n",
        "name: uni\nversion: '1-\u{e9}'\nsettings_defaults: {ladder: acme-swe}\n",
        &[],
    );
    assert!(assert_same(
        &h,
        &["plugin", "add", &source],
        true,
        "unicode add"
    ));
}

/// Compares two git messages up to the cut. careerbrew keeps 200 characters of
/// git's output, and that output starts with the clone's own temporary folder.
/// The folder names differ in length, so on a Mac, with its long temporary
/// path, one side loses more of the last line. Linux paths are short: nothing
/// is cut there, so the whole messages must match.
fn assert_same_until_the_cut(native: &str, python: &str, both: &str) {
    assert!(native.contains(both), "{native}");
    assert!(python.contains(both), "{python}");
    if cfg!(target_os = "linux") {
        assert_eq!(native, python);
    }
    assert!(
        native.starts_with(python) || python.starts_with(native),
        "native: {native}\npython: {python}"
    );
}

#[test]
fn another_transport_is_cloned_or_refused_like_python() {
    let h = home();
    let release = [
        "plugin",
        "add",
        "http://127.0.0.1:1/demo.git@v1",
        "--signer",
        "ssh-ed25519 AAAA",
    ];
    assert!(assert_same(&h, &release, true, "release over http"));
    // The clone names its own temporary folder, so compare without that line.
    let clone = ["plugin", "add", "git://127.0.0.1:1/demo.git"];
    let outcome = |side: &Side| {
        restore(&h);
        let done = observe_current(&h, &clone, side);
        let lines = done
            .stdout
            .lines()
            .filter(|line| !line.contains("Cloning into"))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        (done.code, lines.join("\n"))
    };
    let (native, python) = (outcome(&Side::Native), outcome(&Side::Python));
    assert_eq!(native.0, python.0);
    assert_same_until_the_cut(
        &native.1,
        &python.1,
        "fatal: unable to connect to 127.0.0.1:",
    );
}

#[test]
fn a_renamed_manifest_is_refreshed_like_python() {
    for others in [false, true] {
        let h = home();
        let source = folder(&h, "acme", "name: acme\nversion: '1'\n", &[]);
        prepare(&h, &["plugin", "add", &source]);
        if others {
            let second = folder(&h, "second", "name: second\nversion: '1'\n", &[]);
            prepare(&h, &["plugin", "add", &second]);
        }
        let saved = h
            ._dir
            .path()
            .join("snap/home")
            .join("acme/careerbrew-plugin.yaml");
        std::fs::write(saved, "name: renamed\nversion: '2'\n").unwrap();
        assert!(assert_same(&h, &["plugin", "refresh"], true, "renamed"));
    }
}

fn commit(repo: &std::path::Path, manifest: &str) {
    std::fs::write(repo.join("careerbrew-plugin.yaml"), manifest).unwrap();
    for args in [&["add", "-A"][..], &["commit", "-qm", "synthetic"]] {
        let done = std::process::Command::new("git")
            .current_dir(repo)
            .args([
                "-c",
                "user.name=Synthetic",
                "-c",
                "user.email=s@example.invalid",
            ])
            .args(args)
            .status()
            .unwrap();
        assert!(done.success());
    }
}

#[test]
fn a_renamed_git_source_is_refreshed_like_python() {
    let h = home();
    let repo = h._dir.path().join("snap/home").join("remote");
    std::fs::create_dir_all(&repo).unwrap();
    let done = std::process::Command::new("git")
        .current_dir(&repo)
        .args(["init", "-q"])
        .status()
        .unwrap();
    assert!(done.success());
    commit(&repo, "name: acme\nversion: '1'\n");
    let url = format!("file://{}", h.home.join("remote").display());
    prepare(&h, &["plugin", "add", &url]);
    commit(&repo, "name: renamed\nversion: '2'\n");
    // A git index and reflog record times, so they differ on every clone.
    let outcome = |side: &Side| {
        restore(&h);
        let mut done = observe_current(&h, &["plugin", "refresh"], side);
        done.files
            .retain(|line| !line.contains(".git/index ") && !line.contains(".git/logs/"));
        done
    };
    let native = outcome(&Side::Native);
    assert_eq!(native.code, Some(0), "{native:?}");
    assert_eq!(native, outcome(&Side::Python));
}

#[test]
fn a_file_as_a_source_gets_the_clone_error() {
    let h = home();
    std::fs::write(
        h._dir.path().join("snap/home").join("notes.txt"),
        "synthetic\n",
    )
    .unwrap();
    let file = h.home.join("notes.txt").to_str().unwrap().to_owned();
    let args = ["plugin", "add", &file];
    // Git's later lines name the clone's own temporary folder, cut at 200
    // characters, so compare the first line.
    let outcome = |side: &Side| {
        restore(&h);
        let done = observe_current(&h, &args, side);
        let first = done
            .stdout
            .lines()
            .find(|line| !line.contains("Cloning into"))
            .unwrap()
            .to_owned();
        (first, (done.code, done.files))
    };
    let (native, python) = (outcome(&Side::Native), outcome(&Side::Python));
    assert_eq!(native.1, python.1);
    assert_same_until_the_cut(&native.0, &python.0, "error: '");
}
