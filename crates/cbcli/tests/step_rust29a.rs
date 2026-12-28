//! rust-29a native redaction and company plugins (#452): `checkup` (online
//! and `--offline`) and `work collect` in homes with a `profile.yaml`, a
//! `sensitive-terms.txt` or installed plugins. Parity with the Python CLI
//! in synthetic homes. The native side runs with no Python
//! (`CAREERBREW_NATIVE_PYTHON` names a missing file), so a hand-over could
//! not hide a native mismatch.
//!
//! The plugin's own sensitive term is built at runtime from pieces: the
//! checkup scans this checkout with it, so the term must not sit in any
//! tracked file.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, prepare_setup};

use common::*;

const NOW: &str = "2026-11-30T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PAGES_OFF: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
const PLAIN: (&str, &str) = (".plaintext", "");
const PROFILE: (&str, &str) = (
    "profile.yaml",
    "name: Synthetic Person\nemployer: Synthlabs Example\nemail: person@example.test\nsensitive:\n- Design review\n- ab\n",
);
const TERMS: (&str, &str) = (
    "sensitive-terms.txt",
    "# synthetic terms\nlatency\n\nok\nincident\n",
);

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    home_cli(id, &[], files)
}

/// A home that the Python CLI sets up first (`data encrypt` seals it).
fn home_cli(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    let mut h = prepare_setup(&Setup { id, cli, files });
    // The synthetic plugin name must stay out of the checked-in file list.
    h.aliases.push((name(), "<plugin>"));
    oracle::checkup_fixture(&mut h);
    fake_tools(&mut h, &[("true", "exit 0")]);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

/// The plugin's name and its sensitive term, built at runtime.
fn term() -> String {
    ["Qor", "vant", "hel"].concat()
}

fn name() -> String {
    term().to_lowercase()
}

/// A plugin folder: a ladder made from the base one, an evidence file, a
/// terms file and `extra` manifest lines (checkup steps, a policy).
fn plugin_files(evidence: &str, extra: &str) -> Vec<(String, String)> {
    let name = name();
    let generic =
        std::fs::read_to_string(repo().join("knowledge/ladders/generic-swe.yaml")).unwrap();
    let manifest = format!(
        "name: {name}\nversion: 0.1.0\ndescription: Synthetic plugin.\nprovides:\n  ladders: ladders/*.yaml\n  evidence_sources: evidence.yaml\nsensitive_terms: terms.txt\nsettings_defaults:\n  ladder: {name}-eng\n{extra}"
    );
    vec![
        ("careerbrew-plugin.yaml".to_owned(), manifest),
        (
            format!("ladders/{name}-eng.yaml"),
            generic.replace("id: generic-swe", &format!("id: {name}-eng")),
        ),
        ("evidence.yaml".to_owned(), evidence.to_owned()),
        ("terms.txt".to_owned(), format!("# synthetic\n{}\n", term())),
    ]
}

/// Installs a plugin with the setup CLI into the home, then keeps the
/// result as the snapshot every run restores.
fn install(h: &Home, files: &[(String, String)], allow_exec: bool) {
    install_from(h, "plugin-src", files, allow_exec);
}

/// `install` from the source folder `src` under the home (a second plugin
/// needs its own).
fn install_from(h: &Home, src: &str, files: &[(String, String)], allow_exec: bool) {
    let folder = h.home.join(src);
    for (rel, text) in files {
        let path = folder.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let folder = folder.display().to_string();
    let mut args = vec!["plugin", "add", folder.as_str()];
    if allow_exec {
        args.push("--allow-exec");
    }
    let settings_lock = h.data.join(".settings.yaml.lock");
    let had_settings_lock = settings_lock.exists();
    if src == "plugin-two" {
        let lock = h.data.join("plugins.lock.json");
        let saved = oracle::answer(
            "policy/second-lock",
            serde_json::json!([oracle::start(h, &args), files]),
            || {
                let done = oracle::setup_command(h, &args).output().unwrap();
                assert!(done.status.success());
                let text = std::fs::read_to_string(&lock).unwrap();
                serde_json::json!(portable(text, &h.aliases))
            },
        );
        if !oracle::recording() {
            let text = saved
                .as_str()
                .unwrap()
                .replace("<home>", h.home.to_str().unwrap())
                .replace("<root>", h._dir.path().to_str().unwrap())
                .replace("<plugin>", &name());
            std::fs::write(lock, text).unwrap();
            copy_tree(
                &h.home.join(src),
                &h.data.join("plugins").join(format!("{}-two", name())),
            );
        }
    } else {
        let done = oracle::setup_command(h, &args).output().unwrap();
        assert!(done.status.success(), "plugin add: {done:?}");
    }
    let _ = std::fs::remove_file(h.data.join("logs/events.jsonl"));
    // Intentional difference (#3063): a native `plugin add` leaves the
    // settings lock file, which the recorded Python setup did not.
    if !had_settings_lock {
        let _ = std::fs::remove_file(&settings_lock);
    }
    let live = h.home.parent().unwrap().to_path_buf();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(&live, &snap);
}

/// Changes one file of the installed plugin in the snapshot.
fn tamper(h: &Home) {
    let path = h
        ._dir
        .path()
        .join("snap/data/plugins")
        .join(name())
        .join("evidence.yaml");
    std::fs::write(path, "sources: []\n# changed\n").unwrap();
}

/// A profile and a terms file: the checkup redacts the rows and the page
/// with them (a profile term `Synthlabs` sits in no row; the page is
/// still built through `privacy.redact`).
#[test]
fn checkup_with_a_profile_and_terms_matches_python() {
    strict(NOW);
    let h = home("rust29a-checkup-profile", &[PLAIN, ZONE, PROFILE, TERMS]);
    assert_same(&h, &["checkup", "--offline"], true, "checkup profile");
    assert_same(&h, &["checkup"], true, "checkup profile online");
    let h = home(
        "rust29a-checkup-profile-text",
        &[PLAIN, PAGES_OFF, PROFILE, TERMS],
    );
    assert_same(&h, &["checkup", "--offline"], true, "checkup profile text");
    let h = home("rust29a-checkup-terms-only", &[PLAIN, PAGES_OFF, TERMS]);
    assert_same(&h, &["checkup"], true, "checkup terms only");
}

/// An installed plugin: its terms join the repo scan and the redaction,
/// its ladder counts for promo coverage, its empty evidence file adds no
/// source, and its checkup steps are skipped without `--allow-exec`. The
/// online run with a profile, a terms file and run pages on, in a sealed
/// home (no `.plaintext`; `data encrypt` sealed the profile and the terms
/// file, and the plugin lock is sealed). The plugin's `ladders/` folder
/// holds a Finder `.DS_Store`, which `ladders/*.yaml` cannot match. (Each
/// run with plugin terms scans the whole checkout for them, about a minute
/// on a hosted Mac, so the plugin cases are few.)
#[test]
fn checkup_with_an_installed_plugin_matches_python() {
    strict(NOW);
    let steps = "checkup:\n- name: smoke\n  run: [/bin/sh, -c, 'exit 0']\n- run: ['true']\n";
    let mut files = plugin_files("sources: []\n", steps);
    files.push(("ladders/.DS_Store".to_owned(), "synthetic\n".to_owned()));
    let h = home_cli(
        "rust29a-checkup-plugin",
        &[&["data", "encrypt"]],
        &[ZONE, PROFILE, TERMS],
    );
    install(&h, &files, false);
    assert_same(&h, &["checkup"], true, "checkup plugin online");
}

/// Plugin checkup steps that run (`--allow-exec`): one passes, one exits 3,
/// one is found on `PATH`; and a plugin file changed since install.
#[test]
fn checkup_runs_plugin_steps_and_flags_a_changed_plugin() {
    strict(NOW);
    let steps = "checkup:\n- name: smoke\n  run: [/bin/sh, -c, 'exit 0']\n- name: lint\n  run: [/bin/sh, -c, 'echo out; echo err >&2; exit 3']\n- run: ['true']\n";
    let h = home("rust29a-checkup-exec", &[PLAIN, PAGES_OFF]);
    install(&h, &plugin_files("sources: []\n", steps), true);
    tamper(&h);
    assert_same(&h, &["checkup", "--offline"], true, "checkup exec changed");
}

/// A step command that is not found is refused with what to do.
#[test]
fn checkup_hands_over_plugin_cases_it_cannot_match() {
    strict(NOW);
    let h = home("rust29a-checkup-missing-tool", &[PLAIN, ZONE]);
    install(
        &h,
        &plugin_files(
            "sources: []\n",
            "checkup:\n- run: [no-such-synthetic-tool]\n",
        ),
        true,
    );
    let out = observe(&h, &["checkup", "--offline"], &Side::Native);
    assert_eq!(out.code, Some(2), "{}", out.stdout);
    assert!(
        out.stdout
            .starts_with("error: A plugin checkup command is not found"),
        "{}",
        out.stdout
    );
    assert!(out.events.is_empty());
}

const GH_SOURCE: (&str, &str) = (
    "work/sources.yaml",
    "sources:\n- kind: gh\n  author: \"@me\"\n  limit: 5\n",
);
const PRS: &str = r#"[{"number": 7, "title": "fix(api): Design review of latency", "url": "https://example.test/synth/repo/pull/7", "createdAt": "2026-11-18T10:00:00Z", "closedAt": null, "state": "merged", "repository": {"nameWithOwner": "synth/repo"}, "isDraft": false}, {"number": 8, "title": "notes on an incident", "url": "u8", "createdAt": "2026-11-19T10:00:00Z", "state": "open", "repository": {}, "isDraft": true}]"#;

fn gh(json: &str, code: i32) -> String {
    format!("printf '%s' '{json}'\nexit {code}")
}

/// `work collect` with a profile and terms: titles and the evidence line
/// are redacted. Pages off, then on.
#[test]
fn work_collect_with_a_profile_and_terms_matches_python() {
    strict(NOW);
    let mut h = home(
        "rust29a-collect-profile",
        &[PLAIN, PAGES_OFF, PROFILE, TERMS, GH_SOURCE],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    assert_same(&h, &["work", "collect"], true, "collect profile");
    let mut h = home(
        "rust29a-collect-profile-page",
        &[PLAIN, ZONE, PROFILE, TERMS, GH_SOURCE],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    assert_same(&h, &["work", "collect"], true, "collect profile page");
}

/// `work collect` with an installed plugin whose evidence file lists a `gh`
/// source: its rows carry the plugin's origin, after the user's.
#[test]
fn work_collect_reads_plugin_evidence_sources() {
    strict(NOW);
    let evidence = "sources:\n- kind: gh\n  author: \"@me\"\n  limit: 3\n";
    let mut h = home("rust29a-collect-plugin", &[PLAIN, PAGES_OFF]);
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    install(&h, &plugin_files(evidence, ""), false);
    assert_same(&h, &["work", "collect"], true, "collect plugin");
    let mut h = home("rust29a-collect-plugin-user", &[PLAIN, ZONE, GH_SOURCE]);
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    install(&h, &plugin_files(evidence, ""), false);
    assert_same(&h, &["work", "collect"], true, "collect plugin and user");
    let mut h = home("rust29a-collect-plugin-empty", &[PLAIN, PAGES_OFF]);
    fake_tools(&mut h, &[("gh", &gh("[]", 0))]);
    install(&h, &plugin_files("", ""), false);
    assert_same(&h, &["work", "collect"], true, "collect plugin empty file");
}

/// The two `checkup` steps of the no-second-run case: the first appends a
/// line to a counter file in the data folder, the second prints a byte that
/// is not UTF-8 (Python's `subprocess.run(text=True)` raises).
const COUNT_THEN_BYTES: &str = r#"checkup:
- name: count
  run: [/bin/sh, -c, 'echo x >> "$CAREERBREW_HOME/counter"']
- name: bytes
  run: [/bin/sh, -c, 'printf "ok\\377"']
"#;

/// A plugin step that prints text that is not UTF-8 after another step
/// ran: both sides end with Python's `UnicodeDecodeError` line, and the
/// first step ran once. The console script runs the native binary first:
/// a native hand-over there would run the counter step twice.
#[test]
fn checkup_never_runs_a_plugin_step_twice() {
    strict(NOW);
    let h = home("rust29a-checkup-once", &[PLAIN, ZONE]);
    install(&h, &plugin_files("sources: []\n", COUNT_THEN_BYTES), true);
    assert_same(&h, &["checkup", "--offline"], true, "checkup bytes");
    // The live folder holds the console script's run.
    let counter = std::fs::read_to_string(h.data.join("counter")).unwrap();
    assert_eq!(counter, "x\n", "the counter step ran more than once");
}

/// A sealed home (no `.plaintext`; `data encrypt` sealed the profile and
/// the terms file): `checkup` offline and online, and `work collect`.
#[test]
fn sealed_home_with_a_profile_and_terms_matches_python() {
    strict(NOW);
    let h = home_cli(
        "rust29a-sealed-checkup",
        &[&["data", "encrypt"]],
        &[ZONE, PROFILE, TERMS],
    );
    assert_same(&h, &["checkup", "--offline"], true, "sealed checkup");
    assert_same(&h, &["checkup"], true, "sealed checkup online");
    let mut h = home_cli(
        "rust29a-sealed-collect",
        &[&["data", "encrypt"]],
        &[ZONE, PROFILE, TERMS, GH_SOURCE],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    assert_same(&h, &["work", "collect"], true, "sealed collect");
}

/// `work collect` in a sealed home with an installed plugin (its lock
/// sealed too) whose evidence file lists a `gh` source, and whose
/// `ladders/` folder holds a Finder `.DS_Store`. (The sealed plugin checkup
/// is `checkup_with_an_installed_plugin_matches_python`.)
#[test]
fn sealed_home_with_a_plugin_and_a_ds_store_matches_python() {
    strict(NOW);
    let evidence = "sources:\n- kind: gh\n  author: \"@me\"\n  limit: 3\n";
    let mut files = plugin_files(evidence, "");
    files.push(("ladders/.DS_Store".to_owned(), "synthetic\n".to_owned()));
    let mut h = home_cli(
        "rust29a-sealed-plugin",
        &[&["data", "encrypt"]],
        &[ZONE, PROFILE, TERMS],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    install(&h, &files, false);
    assert_same(&h, &["work", "collect"], true, "sealed plugin collect");
}

/// A projects file whose project keeps its notes in the data folder.
const NOTES_PROJECT: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  synth:\n    memory: notes/synth.md\n    sources:\n    - kind: repo\n      ref: synth/repo\n",
);

/// `work collect` off a terminal with project memory sync on: a plugin
/// policy with `agent_may_read_business: true` lets the notes be written;
/// a second plugin that says `false` wins the strictest merge, and nothing
/// is written.
#[test]
fn work_collect_follows_the_plugin_business_policy() {
    strict(NOW);
    let allow = "policy:\n  agent_may_read_business: true\n";
    let mut h = home(
        "rust29a-collect-policy",
        &[PLAIN, ZONE, GH_SOURCE, NOTES_PROJECT],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    install(&h, &plugin_files("sources: []\n", allow), false);
    assert_same(&h, &["work", "collect"], true, "collect policy allows");

    let mut h = home(
        "rust29a-collect-policy-strict",
        &[PLAIN, ZONE, GH_SOURCE, NOTES_PROJECT],
    );
    fake_tools(&mut h, &[("gh", &gh(PRS, 0))]);
    install(&h, &plugin_files("sources: []\n", allow), false);
    let strict_plugin = vec![(
        "careerbrew-plugin.yaml".to_owned(),
        format!(
            "name: {}-two\nversion: 0.1.0\ndescription: Synthetic plugin.\npolicy:\n  agent_may_read_business: false\n",
            name()
        ),
    )];
    install_from(&h, "plugin-two", &strict_plugin, false);
    assert_same(&h, &["work", "collect"], true, "collect policy strictest");
}

#[test]
fn team_coverage_and_scan_failures_match_python() {
    strict(NOW);
    const NOTE: (&str,&str) = ("work/evidence.jsonl", "{\"at\":\"2026-11-27T10:00:00+00:00\",\"id\":\"note:0a1b2c3d4e5f\",\"impact\":\"\",\"kind\":\"note\",\"origin\":\"user\",\"tags\":[\"delivery\"],\"title\":\"Synthetic launch\"}\n");
    const HOMES: [Setup; 2] = [
        Setup {
            id: "team-goals",
            cli: &[],
            files: &[PLAIN, ZONE, NOTE, ("goals.yaml", "long_term: []\n")],
        },
        Setup {
            id: "team-projects",
            cli: &[],
            files: &[PLAIN, ZONE, NOTE, ("work/projects.yaml", "projects: {}\n")],
        },
    ];
    for Setup { id, files, .. } in HOMES {
        let h = home(id, files);
        let mut plugin = plugin_files("sources: []\n", "team_settings: teams.yaml\n");
        plugin[0].1 = plugin[0].1.replace(
            "settings_defaults:\n",
            "settings_defaults:\n  target_level: mid\n",
        );
        plugin[1].1 = plugin[1].1.replace("mid: 15,", "mid: 1,");
        plugin.push(("teams.yaml".into(), "{}\n".into()));
        install(&h, &plugin, false);
        assert_same(&h, &["checkup", "--offline"], true, id);
    }
    let mut h = home("checkup-unicode", &[PLAIN]);
    let data = h.data.with_file_name("café");
    std::fs::rename(&h.data, &data).unwrap();
    h.data = data;
    with_env(&mut h, "TZ", "Not/AZone");
    let mut plugin = plugin_files("sources: []\n", "");
    plugin[3].1 = "metrics.weekly\n".into();
    install(&h, &plugin, false);
    assert_same(&h, &["checkup", "--offline"], true, "scan and UTC");
    let report =
        std::fs::read_to_string(h.data.join("out/reports/checkup-20261130-090000.html")).unwrap();
    assert!(report.contains("privacy scan 1 finding(s)"));
    assert!(report.contains("careerbrew privacy scan"));
    assert!(report.contains("promo coverage"));
}
