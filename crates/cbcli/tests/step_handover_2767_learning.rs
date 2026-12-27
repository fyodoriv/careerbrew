//! Learning and settings inputs of #2767 that handed over to Python: `teach`
//! and `research stale` on a corporate machine, goal dates and errors, and
//! `config set` with a byte order mark, other letters or an unknown key.
//! Each case compares the native answer with Python's recorded one.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, compare_live, prepare_setup};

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

/// A home whose caller counts as the owner, as a terminal does.
fn owner(id: &'static str) -> Home {
    let mut h = home(id, &[PLAIN]);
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
