//! Daily commands that handed a normal input to Python (#2767): each case is
//! now served and matches Python (stdout, exit code, data files, event rows).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::{strict, tools_without_popups, with_env, Setup};
use oracle::{assert_same, native_stop, prepare_setup};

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
            &format!("agent by default: {title}"),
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

/// An empty or relative entry in PATH is the current folder. No notifier is
/// found here (they are off): refusing such a PATH is the fault this catches.
#[test]
fn notify_off_with_an_odd_path() {
    strict(NOW);
    tools_without_popups();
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

/// A saved name can break a line. Hiding the terms line by line then shows a
/// term that spans the break.
#[test]
fn work_team_list_hides_a_term_across_a_line_break() {
    strict(NOW);
    let shown = home(
        "team-term-break",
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
            ("sensitive-terms.txt", "Project Canary\n"),
            (
                "work/team.yaml",
                "team:\n- {name: \"Project\\nCanary\", login: \"Project\\nCanary\"}\n",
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

/// Python counts task numbers without a limit.
#[test]
fn work_task_after_a_very_large_number() {
    strict(NOW);
    let large = home(
        "task-large-number",
        &[
            PLAIN,
            (
                "work/tasks.yaml",
                "tasks:\n- id: t18446744073709551615\n  title: Synthetic\n",
            ),
        ],
    );
    assert_same(
        &large,
        &[
            "work",
            "task",
            "Next",
            "--why",
            "synthetic",
            "--source",
            "agent",
        ],
        true,
        "large task number",
    );
}

/// Python saves the task before it opens the inbox, so damage there does not
/// lose it. The error goes to stderr and hides private terms like the rest.
#[test]
fn work_task_is_kept_beside_a_damaged_inbox() {
    strict(NOW);
    let damaged = home(
        "task-damaged-inbox",
        &[
            PLAIN,
            ("day/inbox.json", "{not json"),
            ("sensitive-terms.txt", "t001\n"),
        ],
    );
    let mut command = std::process::Command::new(common::BIN);
    common::base(&mut command, &damaged);
    let out = command
        .args(["work", "task", "Keep me", "--why", "synthetic"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("task [REDACTED] is saved"), "{said}");
    assert!(!said.contains("t001"), "{said}");
    let read = |name: &str| std::fs::read_to_string(damaged.data.join(name)).unwrap();
    assert!(read("work/tasks.yaml").contains("title: Keep me"));
    assert_eq!(read("day/inbox.json"), "{not json");
}

/// Python saves an old `link` field as `links`.
#[test]
fn work_task_beside_an_old_link() {
    strict(NOW);
    let old = home(
        "task-old-link",
        &[
            PLAIN,
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: Synthetic\n  link: https://example.com/one\n",
            ),
        ],
    );
    assert_same(
        &old,
        &["work", "task", "Next", "--why", "synthetic"],
        true,
        "old link",
    );
}

/// A link that only Python reads hands over while nothing is written: no lock
/// file exists yet.
#[test]
fn work_task_looks_at_the_records_before_the_first_lock() {
    strict(NOW);
    let number = home(
        "task-number-link",
        &[
            PLAIN,
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: Synthetic\n  link: 5\n",
            ),
        ],
    );
    let stopped = native_stop(
        &number,
        &["work", "task", "Next", "--why", "synthetic"],
        "number link",
    );
    assert_eq!(stopped.code, Some(64), "{}", stopped.stdout);
    for lock in ["work/.tasks.yaml.lock", "day/inbox.lock"] {
        assert!(!number.data.join(lock).exists(), "{lock}");
    }
}

/// The queue cannot be sealed with this key. The lock exists by then, so
/// Python must not start.
#[test]
fn notify_check_that_cannot_save_stops_without_python() {
    strict(NOW);
    let sealed = home(
        "notify-bad-key",
        &[PLAIN, ("settings.yaml", "notify_events: true\n")],
    );
    std::fs::remove_file(sealed.data.join(".plaintext")).unwrap();
    std::fs::write(&sealed.key, "not a key\n").unwrap();
    common::keep(&sealed);
    let stopped = common::observe(&sealed, &["notify", "check"], &common::Side::Native);
    assert_eq!(stopped.code, Some(2), "{}", stopped.stdout);
    assert!(stopped.stdout.starts_with("error: "), "{}", stopped.stdout);
    assert!(sealed.data.join("day/notifications.lock").exists());
}
