//! rust-28b native `machine new-user` with one company plugin: parity with
//! the Python CLI in synthetic homes. The plugin comes from `plugin new`
//! (installed), or from its folder through `--plugin` after `plugin
//! remove`. Git repos are planted under the synthetic `~/apps`. The native
//! side runs with no Python (`CAREERBREW_NATIVE_PYTHON` names a missing
//! file), so a hand-over could not hide a native mismatch.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, prepare_setup};

use common::*;

const NOW: &str = "2026-11-30T09:00:00";
const ME: [&str; 6] = [
    "--email",
    "a@example.com",
    "--name",
    "Synthetic Person",
    "--github-user",
    "synthetic-login",
];

// Debug Rust omits the release freshness check. Give the pinned Python
// checkout the same readiness input without building a second program.
const CURRENT_BUILD: &str = r#"
case "${1:-}:${2:-}" in
  */scripts/build-native.sh:--check) exit 0 ;;
  *) exec /bin/bash "$@" ;;
esac
"#;

fn home(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    let setup = Setup { id, cli, files };
    let mut h = if id == "rust28b-newuser-overlap" {
        oracle::pin_zone();
        oracle::setup_in(&setup, overlap_dir(id))
    } else {
        prepare_setup(&setup)
    };
    synthetic_index(&mut h);
    fake_tools(&mut h, &[("bash", CURRENT_BUILD)]);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

/// Two git repos under `~/apps` (one a level deeper) and a plain folder.
fn plant_repos(h: &Home) {
    // The restored copy of `h.home` (see `common::prepare`).
    let snap = h._dir.path().join("snap").join("home").join("apps");
    for dir in ["alpha/.git", "group/beta/.git", "notes"] {
        std::fs::create_dir_all(snap.join(dir)).unwrap();
    }
}

fn args<'a>(extra: &[&'a str]) -> Vec<&'a str> {
    let mut out = vec!["machine", "new-user"];
    out.extend(ME);
    out.extend_from_slice(extra);
    out
}

fn recorded_python(h: &Home, args: &[&str], label: &str) -> serde_json::Value {
    oracle::answer(label, oracle::start(h, args), || {
        oracle::result(&observe(h, args, &Side::Python))
    })
}

/// Intentional difference (#3298): setup saves the profile under the lock of
/// `data set`. Python made no lock file, so drop that one empty row.
fn without_profile_lock(mut result: serde_json::Value) -> serde_json::Value {
    let empty = file_line(".profile-set.lock", b"");
    if let Some(files) = result["files"].as_array_mut() {
        files.retain(|row| *row != empty);
    }
    result
}

/// An installed plugin with two tools on a personal machine: the role
/// change, the profile, the sources, the connectors (an older jira entry is
/// replaced), the readiness rows and the run page.
#[test]
fn new_user_with_an_installed_plugin_writes_the_same_page_as_python() {
    strict(NOW);
    let h = home(
        "rust28b-newuser-page",
        &[&[
            "plugin",
            "new",
            "Zyxquo",
            "--connect",
            "github,jira",
            "--no-prompt",
        ]],
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    plant_repos(&h);
    assert_same(&h, &args(&[]), true, "machine.new-user");
}

// Match the oracle's canonical path length for sealed plugin locks.
// A fresh random hash keeps concurrent homes distinct. Hex excludes zyx.
fn overlap_dir(seed: &str) -> tempfile::TempDir {
    use std::hash::{BuildHasher, RandomState};
    let root = std::fs::canonicalize("/tmp").unwrap();
    let width = 32 - root.as_os_str().len();
    let nonce = RandomState::new().hash_one(seed);
    tempfile::Builder::new()
        .prefix(&format!("step-{nonce:0width$x}"))
        .rand_bytes(0)
        .tempdir_in(root)
        .unwrap()
}

#[test]
fn overlapping_terms_cannot_hide_the_page_path() {
    use careerbrew_policy::outputs::redact_union;
    let terms = ["zyx".to_owned(), "zyxquo".to_owned()];
    for i in 0..20 {
        let candidate = format!("step-{i}-ZyX");
        assert_ne!(redact_union(&candidate, &terms), candidate);
        let dir = overlap_dir(&candidate);
        let name = dir.path().file_name().unwrap().to_str().unwrap();
        let suffix = name.strip_prefix("step-").unwrap();
        assert!(!suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_hexdigit()));
        let path = dir.path().to_str().unwrap();
        assert_eq!(path.len(), 38);
        assert_eq!(
            redact_union(&format!("{path}/Zyxquo"), &terms),
            format!("{path}/[REDACTED]")
        );
    }
}

/// A short term in the data root and a longer one from the plugin (#700):
/// Python redacts the longer term whole. Synthetic terms.
#[test]
fn new_user_redacts_overlapping_terms_longest_first() {
    strict(NOW);
    let h = home(
        "rust28b-newuser-overlap",
        &[&["plugin", "new", "Zyxquo", "--no-prompt"]],
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("sensitive-terms.txt", "zyx\n"),
        ],
    );
    plant_repos(&h);
    assert_same(&h, &args(&[]), true, "machine.new-user");
}

/// Pages off: the step lines, on a corporate machine, in a sealed home,
/// with no tools and a `--repos` folder that does not exist.
#[test]
fn new_user_prints_the_steps_with_pages_off() {
    strict(NOW);
    let h = home(
        "rust28b-newuser-text",
        &[
            &["machine", "set", "corporate"],
            &["plugin", "new", "Zyxquo", "--no-prompt"],
        ],
        &[("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n")],
    );
    plant_repos(&h);
    assert_same(&h, &args(&[]), true, "machine.new-user text");
    let missing = args(&["--repos", "/nonexistent-synthetic"]);
    assert_same(&h, &missing, true, "machine.new-user missing repos");
}

/// `--plugin <folder>` with no plugin installed: the install, then the run.
#[test]
fn new_user_installs_a_plugin_folder_like_python() {
    strict(NOW);
    let h = home(
        "rust28b-newuser-install",
        &[
            &[
                "plugin",
                "new",
                "Zyxquo",
                "--connect",
                "jira",
                "--no-prompt",
            ],
            &["plugin", "remove", "zyxquo"],
        ],
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    plant_repos(&h);
    let folder = format!("{}/careerbrew-plugins/careerbrew-zyxquo", h.home.display());
    assert_same(
        &h,
        &args(&["--plugin", &folder]),
        true,
        "machine.new-user install",
    );
}

/// The usual new person: `careerbrew init` set up the home first, so it
/// holds the example profile (`Your Name`, `Your Employer` and job-hunt
/// fields), the example job files and `work/sources.yaml`. The role change
/// clears the job files and minimizes the profile, then the name and the
/// employer replace the placeholders. A plaintext home, then a sealed one.
#[test]
fn new_user_after_init_writes_the_same_profile_as_python() {
    strict(NOW);
    let h = home(
        "rust28b-newuser-init",
        &[
            &["init"],
            &[
                "plugin",
                "new",
                "Zyxquo",
                "--connect",
                "github,jira",
                "--no-prompt",
            ],
        ],
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    plant_repos(&h);
    assert_same(&h, &args(&[]), true, "machine.new-user after init");
    let h = home(
        "rust28b-newuser-init-sealed",
        &[&["init"], &["plugin", "new", "Zyxquo", "--no-prompt"]],
        &[("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n")],
    );
    plant_repos(&h);
    assert_same(&h, &args(&[]), true, "machine.new-user after init sealed");
}

/// rust-29n: no email at all (git has none) prints Python's error line,
/// with the plugin installed, and after installing a `--plugin` folder.
#[test]
fn new_user_with_no_email_prints_the_error() {
    strict(NOW);
    let mut h = home(
        "rust29n-newuser-no-email",
        &[&["plugin", "new", "Zyxquo", "--no-prompt"]],
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    fake_tools(&mut h, &[("git", "exit 1")]);
    assert_same(
        &h,
        &["machine", "new-user"],
        true,
        "machine.new-user no email",
    );
    let mut h = home(
        "rust29n-newuser-no-email-install",
        &[
            &[
                "plugin",
                "new",
                "Zyxquo",
                "--connect",
                "jira",
                "--no-prompt",
            ],
            &["plugin", "remove", "zyxquo"],
        ],
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    fake_tools(&mut h, &[("git", "exit 1")]);
    let folder = format!("{}/careerbrew-plugins/careerbrew-zyxquo", h.home.display());
    assert_same(
        &h,
        &["machine", "new-user", "--plugin", &folder],
        true,
        "machine.new-user no email install",
    );
}

#[test]
fn new_user_without_a_company_plugin_explains_the_next_step() {
    strict(NOW);
    let h = home(
        "new-user-no-company-plugin",
        &[],
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ("profile.yaml", "name: Saved Name\n"),
        ],
    );
    let args = args(&[]);
    let got = observe(&h, &args, &Side::Native);
    assert_eq!(got.code, Some(2), "{got:?}");
    assert!(got
        .stdout
        .starts_with("error: install the company plugin first"));
    assert!(!h.data.join("machine.yaml").exists());
    assert_eq!(
        std::fs::read(h.data.join("profile.yaml")).unwrap(),
        b"name: Saved Name\n"
    );
    assert_eq!(
        without_profile_lock(oracle::result(&got)),
        recorded_python(&h, &args, "no-company-plugin")
    );
}

#[test]
fn new_user_records_repositories_from_a_relative_search_root() {
    strict(NOW);
    let h = home(
        "new-user-relative-repos",
        &[&["plugin", "new", "Zyxquo", "--no-prompt"]],
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        ],
    );
    plant_repos(&h);
    let args = args(&["--repos", "./apps//./"]);
    let run = |side| {
        restore(&h);
        observe_configured(&h, &args, side, |cmd| {
            cmd.current_dir(&h.home);
        })
    };
    let got = run(&Side::Native);
    assert!(matches!(got.code, Some(0 | 1)), "{got:?}");
    let sources = std::fs::read_to_string(h.data.join("work/sources.yaml")).unwrap();
    assert!(sources.contains("path: apps/alpha"), "{sources}");
    assert!(sources.contains("path: apps/group/beta"), "{sources}");
    let want = oracle::answer(
        "relative-search-root",
        serde_json::json!([
            oracle::start(&h, &args),
            "home",
            "apps/alpha",
            "apps/group/beta"
        ]),
        || {
            let output = run(&Side::Python);
            let saved = std::fs::read_to_string(h.data.join("work/sources.yaml")).unwrap();
            serde_json::json!([oracle::result(&output), saved])
        },
    );
    assert_eq!(
        serde_json::json!([without_profile_lock(oracle::result(&got)), sources]),
        want
    );
}

#[test]
fn new_user_merges_connector_defaults_in_plugin_and_field_order() {
    strict(NOW);
    let h = home(
        "new-user-ordered-connector-defaults",
        &[],
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "plugins.lock.json",
                r#"{"plugins":{"base-demo":{"name":"base-demo","version":"1","origin":"plugin:base-demo","tree_sha256":"0000000000000000000000000000000000000000000000000000000000000000"},"other-demo":{"name":"other-demo","version":"1","origin":"plugin:other-demo","tree_sha256":"0000000000000000000000000000000000000000000000000000000000000000"}}}"#,
            ),
            (
                "plugins/base-demo/careerbrew-plugin.yaml",
                "name: base-demo\nversion: '1'\nconnector_defaults:\n  jira: {project: demo, base_url: 'https://jira.example.com'}\n  github: {api: 'https://api.example.com'}\n",
            ),
            (
                "plugins/other-demo/careerbrew-plugin.yaml",
                "name: other-demo\nversion: '1'\nconnector_defaults:\n  jira: {base_url: 'https://ignored.example.com', board: 42}\n",
            ),
        ],
    );
    let args = args(&[]);
    let got = observe(&h, &args, &Side::Native);
    assert!(matches!(got.code, Some(0 | 1)), "{got:?}");
    let path = h.data.join("work/connectors.yaml");
    let direct = std::fs::read_to_string(&path).unwrap();
    assert!(
        direct.contains("project: demo\n  base_url: https://jira.example.com\n  board: 42"),
        "{direct}"
    );
    assert!(direct.find("kind: jira").unwrap() < direct.find("kind: github").unwrap());
    // The public check reads `key…:` with a value as a key, so the recording holds a space there.
    let shown = |text: String| text.replace("keychain:", "keychain ");
    let want = oracle::answer("connector-default-order", oracle::start(&h, &args), || {
        let output = observe(&h, &args, &Side::Python);
        let saved = std::fs::read_to_string(path).unwrap();
        serde_json::json!([oracle::result(&output), shown(saved)])
    });
    assert_eq!(
        serde_json::json!([without_profile_lock(oracle::result(&got)), shown(direct)]),
        want
    );
}

#[test]
fn new_user_checks_the_ladder_inherited_from_the_selected_team() {
    strict(NOW);
    let h = home(
        "new-user-inherited-ladder",
        &[],
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\nselected_team: demo\n"),
            (
                "plugins.lock.json",
                r#"{"plugins":{"team-demo":{"name":"team-demo","version":"1","origin":"plugin:team-demo","tree_sha256":"0000000000000000000000000000000000000000000000000000000000000000"}}}"#,
            ),
            (
                "plugins/team-demo/careerbrew-plugin.yaml",
                "name: team-demo\nversion: '1'\nteam_settings: teams.yaml\nprovides: {ladders: ladder.yaml}\n",
            ),
            ("plugins/team-demo/teams.yaml", "demo: {ladder: team-ladder, target_level: staff}\n"),
            (
                "plugins/team-demo/ladder.yaml",
                "id: team-ladder\nlevels: [staff]\ncompetencies:\n- {id: work, name: Work, weight: 1, signals: [], expect: {staff: Guide}}\n",
            ),
        ],
    );
    let args = args(&[]);
    let got = observe(&h, &args, &Side::Native);
    assert!(matches!(got.code, Some(0 | 1)), "{got:?}");
    assert!(
        !got.stdout.contains("the active ladder comes from a plugin"),
        "{got:?}"
    );
    assert_eq!(
        without_profile_lock(oracle::result(&got)),
        recorded_python(&h, &args, "selected-team-ladder")
    );
}

#[test]
fn new_user_reports_a_failed_clone_without_repeating_it() {
    strict(NOW);
    let mut h = home(
        "rust28b-newuser-url",
        &[],
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    with_env(&mut h, "GIT_ALLOW_PROTOCOL", "ftp");
    fake_tools(
        &mut h,
        &[(
            "git",
            r#"
case " $* " in
  *" clone "*)
    echo clone >> "$HOME/clone-attempts"
    echo "synthetic clone failure" >&2
    exit 128
    ;;
  *) exec /usr/bin/git "$@" ;;
esac
"#,
        )],
    );
    let url = args(&["--plugin", "ftp://example.com/plugin.git"]);
    let got = observe(&h, &url, &Side::Native);
    assert_eq!(got.code, Some(2), "{got:?}");
    assert_eq!(
        got.stdout,
        "error: could not clone plugin source (fix: check the URL and your git access): synthetic clone failure\n"
    );
    assert_eq!(
        std::fs::read_to_string(h.home.join("clone-attempts")).unwrap(),
        "clone\n"
    );
    assert!(!h.data.join("plugins.lock.json").exists());
    assert!(!h.data.join("profile.yaml").exists());
    assert_eq!(
        without_profile_lock(oracle::result(&got)),
        recorded_python(&h, &url, "failed-plugin-clone")
    );
}

#[test]
fn new_user_installs_a_remote_plugin_from_a_synthetic_checkout() {
    strict(NOW);
    let mut h = home(
        "rust28b-newuser-remote",
        &[],
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\nladder: demo\n"),
            ("ladders/demo.yaml", "id: demo\nname: Demo\nlevels: [senior]\ncompetencies:\n- id: delivery\n  name: Delivery\n  weight: 0.5\n  signals: []\n  expect: {senior: synthetic}\n"),
        ],
    );
    plant_repos(&h);
    fake_tools(
        &mut h,
        &[(
            "git",
            r#"
set -eu
case " $* " in
  *" clone "*)
    for folder do :; done
    /bin/mkdir -p "$folder"
    printf 'name: remote-company
version: 1.0.0
' > "$folder/careerbrew-plugin.yaml"
    ;;
  *) exec /usr/bin/git "$@" ;;
esac
"#,
        )],
    );
    let args = args(&["--plugin", "https://example.com/plugin.git"]);
    let got = observe(&h, &args, &Side::Native);
    assert!(matches!(got.code, Some(0 | 1)), "{got:?}");
    assert!(h
        .data
        .join("plugins/remote-company/careerbrew-plugin.yaml")
        .is_file());
    assert_eq!(
        without_profile_lock(oracle::result(&got)),
        recorded_python(&h, &args, "synthetic-remote-plugin")
    );
}

#[test]
fn new_user_inherits_git_config_and_finishes_after_one_clone() {
    use std::{fs, process::Command};

    strict(NOW);
    for (extends, repos, version_yaml, lock_version) in [
        ("", None, "'1'", "1"),
        ("extends: missing-base\n", Some("./apps"), "'1'", "1"),
        ("", Some("//synthetic/apps"), "'1'", "1"),
        ("", Some("./apps"), "true", "True"),
    ] {
        let mut h = common::prepare_step(
            &Setup {
                id: "new-user-configured-command-plugin",
                cli: &[],
                files: &[
                    (".plaintext", ""),
                    ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
                ],
            },
            tempfile::tempdir().unwrap(),
            |_, _| {},
        );
        let origin = h._dir.path().join("remote");
        fs::create_dir_all(origin.join("commands")).unwrap();
        let manifest = format!(
            "name: demo-addon\nversion: {version_yaml}\n{extends}provides: {{commands: [commands/demo-hello.md]}}\n"
        );
        fs::write(origin.join("careerbrew-plugin.yaml"), &manifest).unwrap();
        let command = "# Synthetic command\n";
        fs::write(origin.join("commands/demo-hello.md"), command).unwrap();
        for args in [
            &["init", "--quiet", "--template="][..],
            &[
                "add",
                "--",
                "careerbrew-plugin.yaml",
                "commands/demo-hello.md",
            ],
            &[
                "-c",
                "user.name=Synthetic Author",
                "-c",
                "user.email=author@example.com",
                "commit",
                "--quiet",
                "-m",
                "Synthetic plugin",
            ],
        ] {
            let status = Command::new("/usr/bin/git")
                .current_dir(&origin)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", &h.home)
                .args(args)
                .status()
                .unwrap();
            assert!(status.success(), "{args:?}");
        }
        let url = "https://example.com/synthetic-addon.git";
        // Only the inherited Git setting turns this URL into a local clone.
        // Restrict the fixture to the file transport even if the rewrite breaks.
        with_env(&mut h, "GIT_ALLOW_PROTOCOL", "file");
        with_env(&mut h, "GIT_CONFIG_COUNT", "1");
        with_env(
            &mut h,
            "GIT_CONFIG_KEY_0",
            &format!("url.file://{}.insteadOf", origin.display()),
        );
        with_env(&mut h, "GIT_CONFIG_VALUE_0", url);
        with_env(&mut h, "GIT_TERMINAL_PROMPT", "1");
        with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
        let command_outputs = h.home.join("rendered-commands");
        with_env(
            &mut h,
            "CAREERBREW_COMMANDS_DIR",
            command_outputs.to_str().unwrap(),
        );
        fake_tools(
            &mut h,
            &[
                (
                    "git",
                    r#"
if [ "$1" = clone ]; then
    printf '%s\n' "${GIT_TERMINAL_PROMPT:-unset}" >> "$HOME/clone-attempts"
fi
exec /usr/bin/git "$@"
"#,
                ),
                ("agentbrew", r#"printf '%s\n' "$*" >> "$HOME/command-sync""#),
            ],
        );
        let search = h._dir.path().join("search");
        let repo_path = search.join("sample");
        let double_root = format!("/{}", search.display());
        let repo_arg = repos.unwrap_or_else(|| {
            fs::create_dir_all(repo_path.join(".git")).unwrap();
            &double_root
        });
        let got = observe(
            &h,
            &args(&["--plugin", url, "--repos", repo_arg]),
            &Side::Native,
        );
        assert_eq!(
            fs::read_to_string(h.home.join("clone-attempts")).unwrap(),
            "1\n",
            "{got:?}"
        );
        if !extends.is_empty() {
            assert_eq!(got.code, Some(2), "{got:?}");
            assert_eq!(
                got.stdout,
                "error: plugin demo-addon extends missing-base, which is not installed (fix: `careerbrew plugin add <missing-base repo>` first)\n"
            );
        } else {
            assert!(matches!(got.code, Some(0 | 1)), "{got:?}");
            assert!(got
                .stdout
                .starts_with("set up for you with plugin demo-addon:"));
            let path = h.data.join("plugins/demo-addon/commands/demo-hello.md");
            assert_eq!(fs::read_to_string(&path).unwrap(), command);
            let fragment = fs::read_to_string(h.data.join("agentbrew/Agentfile.yaml")).unwrap();
            assert!(fragment.contains(path.to_str().unwrap()), "{fragment}");
            let lock: serde_json::Value =
                serde_json::from_slice(&fs::read(h.data.join("plugins.lock.json")).unwrap())
                    .unwrap();
            assert_eq!(
                lock["plugins"]["demo-addon"]["commands"],
                serde_json::json!(["demo-hello.md"])
            );
            assert_eq!(lock["plugins"]["demo-addon"]["version"], lock_version);
            if repo_arg == "//synthetic/apps" {
                assert!(got.stdout.contains("0 git repo(s)"), "{got:?}");
                assert_eq!(
                    fs::read_to_string(h.data.join("work/sources.yaml")).unwrap(),
                    "sources: []\n"
                );
            }
            if repos.is_none() {
                let sources = fs::read_to_string(h.data.join("work/sources.yaml")).unwrap();
                assert!(
                    sources.contains(&format!("path: /{}\n", repo_path.display())),
                    "{sources}"
                );
            }
            assert_eq!(
                fs::read_to_string(h.home.join("command-sync")).unwrap(),
                "sync --only commands\n"
            );
            assert!(h.data.join("profile.yaml").is_file());
            continue;
        }
        assert!(!h.data.join("plugins.lock.json").exists());
        assert!(!h.data.join("profile.yaml").exists());
        assert!(!h.home.join("command-sync").exists());
    }
}

/// #3298: a profile correction that finishes while setup runs stays. Linux can
/// see the wait, so a setup that takes no lock fails every time.
#[cfg(target_os = "linux")]
#[test]
fn a_name_corrected_while_setup_runs_stays() {
    strict(NOW);
    let h = home(
        "rust28b-newuser-corrected",
        &[&[
            "plugin",
            "new",
            "Zyxquo",
            "--connect",
            "github,jira",
            "--no-prompt",
        ]],
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("profile.yaml", "name: Alex\n"),
        ],
    );
    plant_repos(&h);
    restore(&h);
    let lock = h.data.join(".profile-set.lock");
    let held = careerbrew_vault::lock::acquire_exact(&lock).unwrap();
    let child = native_command(&h, &args(&[]))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let waiting = waiting_on_lock(&child, &lock);
    let profile = h.data.join("profile.yaml");
    std::fs::write(&profile, "name: Sam\n").unwrap();
    drop(held);
    let out = child.wait_with_output().unwrap();
    assert!(waiting, "setup must wait for {lock:?}: {out:?}");
    let saved = std::fs::read_to_string(&profile).unwrap();
    assert!(
        saved.contains("name: Sam") && saved.contains("employer:"),
        "{saved}"
    );
}

/// #3309: a connector saved while setup runs stays, because setup takes the
/// lock of the connector writers and reads the file again inside it.
#[cfg(target_os = "linux")]
#[test]
fn a_connector_saved_while_setup_runs_stays() {
    strict(NOW);
    let h = home(
        "rust28b-newuser-corrected",
        &[&[
            "plugin",
            "new",
            "Zyxquo",
            "--connect",
            "github,jira",
            "--no-prompt",
        ]],
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("profile.yaml", "name: Alex\n"),
        ],
    );
    plant_repos(&h);
    restore(&h);
    let work = h.data.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let file = work.join("connectors.yaml");
    let held = careerbrew_vault::lock::acquire_parent(&file).unwrap();
    let child = native_command(&h, &args(&[]))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let waiting = waiting_on_lock(&child, &work);
    std::fs::write(&file, "connectors:\n- kind: notion\n  name: added\n").unwrap();
    drop(held);
    let out = child.wait_with_output().unwrap();
    assert!(waiting, "setup must wait for {work:?}: {out:?}");
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(
        saved.contains("name: added") && saved.contains("kind: jira"),
        "{saved}"
    );
}
