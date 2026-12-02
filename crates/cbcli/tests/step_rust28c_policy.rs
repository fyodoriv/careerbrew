//! rust-28c native handlers (policy half): parity with the Python CLI in
//! synthetic homes for "connect" and "plugin.new".
mod common;

use common::*;

const NOW: &str = "2026-11-30T09:00:00";

fn home() -> Home {
    prepare_setup(&Setup {
        id: "rust28c-policy",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    })
}

/// "connect" from a pipe with no plugin: the token guide, then a missing
/// field (exit 2) or the pipe refusal (exit 3).
#[test]
fn connect_from_a_pipe_matches_python() {
    strict(NOW);
    let h = home();
    for args in [
        vec!["connect", "jira"],
        vec!["connect", "jira", "--base-url", "https://jira.example.com"],
        vec![
            "connect",
            "jira",
            "--base-url",
            "https://jira.example.com",
            "--email",
            "a@example.com",
        ],
        vec!["connect", "github"],
        vec!["connect", "github", "--user", "synthetic"],
        vec!["connect", "slack"],
        vec!["connect", "gdocs", "--no-verify"],
        vec!["connect", "zoom", "--days", "3"],
        vec!["connect", "pagerduty"],
        vec!["connect", "outlook", "--paste"],
    ] {
        assert_same(&h, &args, true, "connect");
    }
}

/// Network, secret and Enterprise-host cases go to Python.
#[test]
fn connect_refuses_what_it_cannot_match() {
    strict(NOW);
    let h = home();
    for args in [
        vec![
            "connect",
            "slack",
            "--ref",
            "env:SYNTHETIC_TOKEN",
            "--no-verify",
        ],
        vec!["connect", "outlook"],
        vec![
            "connect",
            "github",
            "--user",
            "synthetic",
            "--api",
            "https://github.example.com/api/v3",
        ],
    ] {
        assert_eq!(observe(&h, &args, &Side::Native).code, Some(64), "{args:?}");
    }
}

/// "plugin.new" argument errors: no plugin name, unknown tools.
#[test]
fn plugin_new_errors_match_python() {
    strict(NOW);
    let h = home();
    let dir = h.home.join("plugins-new").display().to_string();
    for args in [
        vec!["plugin", "new", "!!"],
        vec!["plugin", "new", "a"],
        vec!["plugin", "new", "9lives", "--no-prompt"],
        vec![
            "plugin",
            "new",
            "Synthetic Co",
            "--dir",
            &dir,
            "--connect",
            "jira,nope,,other",
            "--no-prompt",
        ],
    ] {
        assert_same(&h, &args, true, "plugin.new");
    }
}

/// A run that creates the plugin, or a folder it cannot check, goes to
/// Python.
#[test]
fn plugin_new_refuses_what_it_cannot_match() {
    strict(NOW);
    let h = home();
    let inside = h.data.join("plugin").display().to_string();
    for args in [
        vec![
            "plugin",
            "new",
            "Synthetic",
            "--dir",
            "rel/dir",
            "--no-prompt",
        ],
        vec!["plugin", "new", "Synthetic", "--connect", "nope"],
        vec![
            "plugin",
            "new",
            "Synthetic",
            "--dir",
            &inside,
            "--connect",
            "nope",
        ],
    ] {
        assert_eq!(observe(&h, &args, &Side::Native).code, Some(64), "{args:?}");
    }
}

fn plugin_home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn plugin_runs(h: &Home) {
    let dir = h.home.join("plugins-ok").display().to_string();
    for args in [
        vec!["plugin", "new", "Acme", "--no-prompt"],
        vec![
            "plugin",
            "new",
            "Acme",
            "--connect",
            "jira,github",
            "--no-prompt",
        ],
        vec![
            "plugin",
            "new",
            "Acme Corp",
            "--connect",
            "jira,github,slack",
            "--email",
            "a@example.com",
            "--github-user",
            "synthetic",
            "--github-api",
            "https://github.example.com/api/v3",
            "--jira-url",
            "https://synthetic.atlassian.net",
            "--dir",
            &dir,
            "--no-prompt",
        ],
    ] {
        assert_same(h, &args, true, "plugin.new create");
    }
}

/// "plugin.new" creates, installs and connects the plugin natively: a
/// plaintext and a sealed home, pages on and off, a corporate machine.
#[test]
fn plugin_new_creates_the_plugin_like_python() {
    strict(NOW);
    plugin_runs(&home());
    plugin_runs(&plugin_home(
        "rust28c-plugin-sealed",
        &[("settings.yaml", "timezone: Etc/UTC\nladder: generic-swe\n")],
    ));
    plugin_runs(&plugin_home(
        "rust28c-plugin-nopages",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        ],
    ));
    plugin_runs(&plugin_home(
        "rust28c-plugin-corporate",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("machine.yaml", "role: corporate\n"),
        ],
    ));
}
