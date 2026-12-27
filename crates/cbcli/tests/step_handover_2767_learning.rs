//! Learning and settings inputs of #2767 that handed over to Python: `teach`
//! and `research stale` on a corporate machine, goal dates and errors, and
//! `config set` with a byte order mark, other letters or an unknown key.
//! Each case compares the native answer with Python's recorded one, or says
//! why Python has none. The recorded answers hold no stderr, so the native
//! run is also checked to print nothing there.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, compare_live, prepare_setup};
use std::path::Path;
use std::process::Command;

use common::{strict, Home, Setup};

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\n");
const MARKED: (&str, &str) = (
    "settings.yaml",
    "\u{feff}serve_port: 9000\ntimezone: Etc/UTC\n",
);

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

/// Run the native program again and require an empty stderr.
fn quiet(home: &Home, program: &Path, args: &[&str]) -> (Option<i32>, String) {
    common::restore(home);
    let mut cmd = Command::new(program);
    common::base(&mut cmd, home);
    let out = cmd.args(args).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stderr), "", "{args:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    (out.status.code(), stdout)
}

fn native() -> &'static Path {
    Path::new(common::BIN)
}

/// A home whose caller counts as the owner, as a terminal does.
fn owner(id: &'static str) -> Home {
    owner_with(id, &[PLAIN])
}

fn owner_with(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    let mut h = home(id, files);
    common::mark_test_owner(&h.data);
    common::keep(&h);
    h.oracle_inputs
        .push(h._dir.path().join("snap/.data.careerbrew-test-owner"));
    common::with_env(&mut h, "CAREERBREW_TEST_OWNER", "1");
    h
}

/// Python's role guard names `drill`, not `teach` or `research stale`.
#[test]
fn teach_and_stale_research_on_a_corporate_machine_match_python() {
    strict(NOW);
    let h = home("h2767-corporate", &[PLAIN, CORPORATE]);
    for args in [
        &["teach", "feedback", "slower lessons please"][..],
        &["teach", "improvements"],
    ] {
        assert_same(&h, args, true, "2767 corporate");
    }
    // The recorder's console script runs from the pinned checkout, so its
    // native program would hand `research stale` over: it runs Python alone.
    let mut h = home("h2767-stale", &[PLAIN, CORPORATE]);
    common::with_env(&mut h, "CAREERBREW_NATIVE", "off");
    assert_same(&h, &["research", "stale"], true, "2767 research.stale");
}

/// Every form that `date.fromisoformat` takes is saved as one form, and each
/// refused field prints its sentence and saves nothing.
#[test]
fn an_owner_goal_date_or_field_matches_python() {
    strict(NOW);
    let cases: [(&'static str, &[&str]); 9] = [
        (
            "h2767-long-basic",
            &["add-long-term", "Lead", "--by", "20261220"],
        ),
        ("h2767-long-bad", &["add-long-term", "Lead", "--by", "soon"]),
        ("h2767-long-none", &["add-long-term", "Lead", "--by", ""]),
        ("h2767-long-blank", &["add-long-term", "  ", "--by", "soon"]),
        ("h2767-set-short", &["set", "Mock loop", "--minutes", "5"]),
        ("h2767-set-long", &["set", "Mock loop", "--minutes", "601"]),
        ("h2767-set-blank", &["set", "  ", "--date", "soon"]),
        (
            "h2767-set-basic",
            &["set", "Mock loop", "--date", "20261220"],
        ),
        (
            "h2767-set-week",
            &["set", "Mock loop", "--date", "2026-W52-1"],
        ),
    ];
    for (id, rest) in cases {
        let h = owner(id);
        let args: Vec<&str> = ["goals"].iter().chain(rest).copied().collect();
        compare_live(&h, &args, true, id);
    }
}

#[test]
fn a_settings_file_with_a_byte_order_mark_matches_python() {
    strict(NOW);
    for args in [
        &["config", "set", "serve_port", "9100"][..],
        &["config", "unset", "serve_port"],
        &["telemetry", "off"],
    ] {
        let h = home("h2767-mark", &[PLAIN, MARKED]);
        assert_same(&h, args, true, "2767 byte order mark");
    }
}

#[test]
fn a_refused_setting_with_other_letters_or_an_unknown_key_matches_python() {
    strict(NOW);
    let h = home("h2767-config", &[PLAIN]);
    for (key, value) in [
        ("serve_port", "neuf é"),
        ("work_days", "lundi, mardi é"),
        ("telemetry_consent", "peut-être"),
        ("no.such", "1"),
        ("two words", "1"),
        ("clé", "1"),
        ("it's", "1"),
        ("", "1"),
    ] {
        assert_same(&h, &["config", "set", key, value], true, "2767 config.set");
    }
}

/// A work machine saves no job-hunt goal and says it in Python's words, also
/// for a compact date.
#[test]
fn a_job_hunt_goal_on_a_work_machine_matches_python() {
    strict(NOW);
    let h = owner_with("h2767-goal-corporate", &[PLAIN, CORPORATE]);
    let args = [
        "goals",
        "set",
        "Screen",
        "--kind",
        "interview",
        "--date",
        "20261220",
    ];
    compare_live(&h, &args, true, "2767 corporate goal");
    let (code, out) = quiet(&h, native(), &args);
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.starts_with("interview and job-search goals are personal-only"),
        "{out}"
    );
}

/// Python takes a `telemetry.json` that is not a map as empty.
#[test]
fn telemetry_off_with_a_list_in_the_state_file_matches_python() {
    strict(NOW);
    const LIST: (&str, &str) = ("telemetry.json", "[1]\n");
    let h = home("h2767-telemetry-list", &[PLAIN, LIST]);
    let args = ["telemetry", "off"];
    assert_same(&h, &args, true, "2767 telemetry list");
    let (code, out) = quiet(&h, native(), &args);
    assert_eq!(code, Some(0), "{out}");
}

/// `telemetry status` and `on` read a list in `telemetry.json` as empty.
#[test]
fn telemetry_status_and_on_read_a_list_in_the_state_file_as_empty() {
    strict(NOW);
    const LIST: (&str, &str) = ("telemetry.json", "[1]\n");
    let h = home("h2767-telemetry-read", &[PLAIN, LIST]);
    for args in [&["telemetry", "status"][..], &["telemetry", "on"]] {
        let (code, out) = quiet(&h, native(), args);
        assert_eq!(code, Some(0), "{args:?}: {out}");
        assert!(!out.contains("cannot read its files"), "{out}");
    }
}

/// A feedback row that cannot be appended ends here: the append may have
/// written a part of it, so Python must not write it again. Python stops with
/// a traceback, so there is no answer to record.
#[test]
fn a_failed_feedback_append_does_not_hand_over() {
    strict(NOW);
    let h = home("h2767-feedback-folder", &[PLAIN]);
    std::fs::create_dir_all(h.data.join("teach/feedback.jsonl")).unwrap();
    common::keep(&h);
    let (code, out) = quiet(&h, native(), &["teach", "feedback", "slower please"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.starts_with("error: could not save the feedback"),
        "{out}"
    );
}

/// `checked:` as a number or as a week date is a date to Python. The source
/// list comes from the program's own checkout, so the program runs from a
/// made-up one. The recorder has no such checkout: the ages are fixed here.
#[test]
fn stale_research_reads_every_date_form() {
    strict(NOW);
    let h = home("h2767-stale-forms", &[PLAIN]);
    let checkout = h._dir.path().join("checkout");
    for folder in ["config", "knowledge", "target/debug"] {
        std::fs::create_dir_all(checkout.join(folder)).unwrap();
    }
    for entry in std::fs::read_dir(common::repo().join("config")).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(
                entry.path(),
                checkout.join("config").join(entry.file_name()),
            )
            .unwrap();
        }
    }
    std::fs::write(checkout.join("Cargo.toml"), "").unwrap();
    std::fs::write(
        checkout.join("knowledge/sources.yaml"),
        "sources:\n  number: {url: 'https://example.com/a', checked: 20261101}\n  week: {url: 'https://example.com/b', checked: '2026-W44-7'}\n",
    )
    .unwrap();
    let program = checkout.join("target/debug/careerbrew-native");
    // A link leaves no writer open when the program starts.
    if std::fs::hard_link(native(), &program).is_err() {
        std::fs::copy(native(), &program).unwrap();
    }
    let (code, out) = quiet(&h, &program, &["research", "stale", "--days", "10"]);
    assert_eq!(code, Some(0), "{out}");
    for id in ["number", "week"] {
        assert!(out.contains(id), "{out}");
    }
    assert_eq!(out.matches("  29d  ").count(), 2, "{out}");
}
