//! Daily commands that handed a normal input to Python (#2767): each case is
//! now served and matches Python (stdout, exit code, data files, event rows).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::{strict, with_env, Setup};
use oracle::{assert_same, prepare_setup};

/// One clock for every test in this binary.
const NOW: &str = "2026-12-03T10:00:00";

/// The hosted runner seals a home without this marker: write cases get it.
const PLAIN: (&str, &str) = (".plaintext", "");

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> common::Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

/// A study goal that a corporate machine replaces with the `grow` goal: a
/// focus page that ignores the role names the promotion goal instead.
#[test]
fn work_focus_on_a_corporate_machine() {
    strict(NOW);
    let corporate = home(
        "focus-corporate",
        &[
            PLAIN,
            ("machine.yaml", "role: corporate\n"),
            (
                "goals.yaml",
                "queue:\n- {id: g1, kind: promotion, title: Synthetic case}\n- {id: g2, kind: grow, title: Synthetic growth, topics: [sql]}\n",
            ),
        ],
    );
    assert_same(&corporate, &["work", "focus"], true, "focus corporate");
}

/// Files that other commands save, and that the focus page does not read.
#[test]
fn work_focus_beside_saved_state() {
    strict(NOW);
    for (id, file, text) in [
        (
            "focus-agent-events",
            "work/agents/events.jsonl",
            "{\"agent\": \"synthetic\", \"at\": \"2026-12-03T09:00:00\"}\n",
        ),
        (
            "focus-live-sources",
            "work/live-sources.yaml",
            "sources: []\n",
        ),
        ("focus-live-state", "work/live/state.json", "{}"),
        ("focus-update-stamp", "work/update-success.json", "{}"),
    ] {
        let saved = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[PLAIN],
        });
        let path = saved.data.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        common::keep(&saved);
        assert_same(&saved, &["work", "focus"], true, id);
    }
}

/// Text outside ASCII in a new task: a title cut at the wrong place, or
/// escaped another way in the tasks file, differs from Python.
#[test]
fn work_task_with_text_outside_ascii() {
    strict(NOW);
    let fresh = home("task-unicode", &[PLAIN]);
    for (title, why) in [
        ("Caf\u{e9} r\u{e9}sum\u{e9}", "Zo\u{eb} asked"),
        ("Ship it \u{1f680}", "launch \u{2014} today"),
        ("Two\nlines\there", "a\u{a0}hard space\u{a0}"),
        ("\u{65e5}\u{672c}\u{8a9e}", "\u{2028}split\u{3000}"),
    ] {
        assert_same(
            &fresh,
            &["work", "task", title, "--why", why, "--source", "agent"],
            true,
            title,
        );
        assert_same(
            &fresh,
            &["work", "task", title, "--why", why],
            true,
            &format!("owner {title}"),
        );
    }
}

/// Names with accents: Python folds case for all letters, and escapes them in
/// `--json`. ASCII-only folding adds a second Zoë and misses the removal.
#[test]
fn work_team_with_accented_names() {
    strict(NOW);
    let roster = prepare_setup(&Setup {
        id: "team-accented",
        cli: &[&[
            "work",
            "team",
            "add",
            "Zo\u{eb} \u{c5}ngstr\u{f6}m",
            "--login",
            "@zo\u{eb}",
        ]],
        files: &[PLAIN],
    });
    let long = "\u{e9}".repeat(81);
    let exact = "\u{e9}".repeat(80);
    for args in [
        &[
            "work",
            "team",
            "add",
            "ZO\u{cb} \u{c5}NGSTR\u{d6}M",
            "--email",
            "ZO\u{cb}@Example.com",
        ][..],
        &["work", "team", "add", "Ren\u{e9}e O\u{2019}Brien"],
        &["work", "team", "add", exact.as_str()],
        &["work", "team", "add", long.as_str()],
        &["work", "team", "add", "X", "--email", "Zo\u{cb}"],
        &["work", "team", "remove", "ZO\u{cb}   \u{e5}ngstr\u{f6}m"],
        &["work", "team", "remove", "Nob\u{f6}dy"],
        &["work", "team", "list"],
        &["work", "team", "list", "--json"],
    ] {
        assert_same(&roster, args, true, &args[2..].join(" "));
    }
}

/// A plugin that lets agents read business data shows the names themselves.
#[test]
fn work_team_list_shows_accented_names() {
    strict(NOW);
    let shown = home(
        "team-shown",
        &[
            PLAIN,
            (
                "plugins.lock.json",
                "{\"plugins\":{\"demo-feed\":{\"name\":\"demo-feed\",\"version\":\"1\",\"origin\":\"plugin:demo-feed\"}}}",
            ),
            (
                "plugins/demo-feed/careerbrew-plugin.yaml",
                "name: demo-feed\nversion: '1'\npolicy:\n  agent_may_read_business: true\n",
            ),
            (
                "work/team.yaml",
                "team:\n- {name: Zo\u{eb} \u{1f600}, login: zo\u{eb}}\n- {name: \"Tab\\there\", email: t@example.com}\n",
            ),
        ],
    );
    for args in [
        &["work", "team", "list"][..],
        &["work", "team", "list", "--json"],
    ] {
        assert_same(&shown, args, true, &args[2..].join(" "));
    }
}

/// `sources: {}` has no source, as `sources: []` has.
#[test]
fn work_with_an_empty_sources_map() {
    strict(NOW);
    let empty = home(
        "sources-empty-map",
        &[PLAIN, ("work/sources.yaml", "sources: {}\n")],
    );
    for args in [&["work", "focus"][..], &["work", "collect"]] {
        assert_same(&empty, args, true, args[1]);
    }
}

/// An empty or relative entry in PATH is the current folder. Skipping it,
/// or refusing it, gives another notifier line than Python prints.
#[test]
fn notify_with_an_odd_path() {
    strict(NOW);
    // The recorder signs these folders by the name of this variable.
    let tools =
        std::env::var("CAREERBREW_TEST_TOOL_PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
    for (id, path) in [
        ("notify-path-trailing", format!("{tools}:")),
        ("notify-path-relative", format!("relbin:{tools}")),
    ] {
        let mut odd = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[PLAIN],
        });
        with_env(&mut odd, "PATH", &path);
        for args in [&["notify", "status"][..], &["notify", "check"]] {
            assert_same(&odd, args, true, &format!("{id} {}", args[1]));
        }
    }
}
