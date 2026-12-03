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
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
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

/// Installs a plugin with the Python CLI into the home, then keeps the
/// result as the snapshot every run restores.
fn install(h: &Home, files: &[(String, String)], allow_exec: bool) {
    let folder = h.home.join("plugin-src");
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
    let done = python(h, &args)
        .env("CAREERBREW_NATIVE", "off")
        .output()
        .unwrap();
    assert!(done.status.success(), "plugin add: {done:?}");
    let _ = std::fs::remove_file(h.data.join("logs/events.jsonl"));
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
/// source, and its checkup steps are skipped without `--allow-exec`.
#[test]
fn checkup_with_an_installed_plugin_matches_python() {
    strict(NOW);
    let steps = "checkup:\n- name: smoke\n  run: [/bin/sh, -c, 'exit 0']\n- run: ['true']\n";
    for (id, files) in [
        ("rust29a-checkup-plugin", &[PLAIN, ZONE][..]),
        (
            "rust29a-checkup-plugin-text",
            &[PLAIN, PAGES_OFF, PROFILE][..],
        ),
    ] {
        let h = home(id, files);
        install(&h, &plugin_files("sources: []\n", steps), false);
        assert_same(&h, &["checkup", "--offline"], true, "checkup plugin");
        assert_same(&h, &["checkup"], true, "checkup plugin online");
    }
}

/// Plugin checkup steps that run (`--allow-exec`): one passes, one exits 3,
/// one is found on `PATH`. Then a plugin file that changed since install.
#[test]
fn checkup_runs_plugin_steps_and_flags_a_changed_plugin() {
    strict(NOW);
    let steps = "checkup:\n- name: smoke\n  run: [/bin/sh, -c, 'exit 0']\n- name: lint\n  run: [/bin/sh, -c, 'echo out; echo err >&2; exit 3']\n- run: ['true']\n";
    let h = home("rust29a-checkup-exec", &[PLAIN, PAGES_OFF]);
    install(&h, &plugin_files("sources: []\n", steps), true);
    assert_same(&h, &["checkup", "--offline"], true, "checkup exec");
    let h = home("rust29a-checkup-exec-page", &[PLAIN, ZONE]);
    install(&h, &plugin_files("sources: []\n", steps), true);
    assert_same(&h, &["checkup", "--offline"], true, "checkup exec page");
    let h = home("rust29a-checkup-changed", &[PLAIN, PAGES_OFF]);
    install(&h, &plugin_files("sources: []\n", ""), false);
    tamper(&h);
    assert_same(&h, &["checkup", "--offline"], true, "checkup changed");
}

/// What the native checkup leaves to Python: a plugin evidence file with a
/// source to collect (online), and a step command that is not found.
#[test]
fn checkup_hands_over_plugin_cases_it_cannot_match() {
    strict(NOW);
    let h = home("rust29a-checkup-plugin-source", &[PLAIN, ZONE]);
    install(
        &h,
        &plugin_files(
            "sources:\n- kind: git\n  path: /nonexistent-synthetic\n",
            "",
        ),
        false,
    );
    assert_refused(&h, &["checkup"], "checkup plugin source");
    let h = home("rust29a-checkup-missing-tool", &[PLAIN, ZONE]);
    install(
        &h,
        &plugin_files(
            "sources: []\n",
            "checkup:\n- run: [no-such-synthetic-tool]\n",
        ),
        true,
    );
    assert_refused(&h, &["checkup", "--offline"], "checkup missing tool");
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
