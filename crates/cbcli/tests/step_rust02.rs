//! Parity cases for the `rust-02` native handlers (`src/steps/rust02.rs`):
//! the test environment sets `DO_NOT_TRACK=1`, so both telemetry commands
//! return at once. Also cover fallback cases and the
//! redaction of each printed line when the home has sensitive terms.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::{observe, strict, with_env, Setup, Side};
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-11-20T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
/// Two terms that the printed lines hold, so `say` redacts them.
const TERMS: (&str, &str) = ("sensitive-terms.txt", "switch\nnothing sent\n");

/// Python's `say` redacts a term in the line; the native line is the same.
fn redacts(setup: &Setup, args: &[&str], line: &str, label: &str) {
    let home = prepare_setup(setup);
    assert_same(&home, args, true, label);
    assert_eq!(observe(&home, args, &Side::Native).stdout, line, "{label}");
}

fn may_refuse(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    assert_same(&home, args, false, label);
}

#[test]
fn telemetry_send_matches_python() {
    strict(NOW);
    // Route key: "telemetry.send".
    let home = prepare_setup(&Setup {
        id: "send",
        cli: &[],
        files: &[PLAIN],
    });
    assert_same(&home, &["telemetry", "send"], true, "telemetry.send off");
    let sealed = prepare_setup(&Setup {
        id: "send-sealed",
        cli: &[],
        files: &[],
    });
    assert_same(
        &sealed,
        &["telemetry", "send"],
        true,
        "telemetry.send sealed",
    );
    let setup = Setup {
        id: "send-refuse",
        cli: &[],
        files: &[PLAIN],
    };
    may_refuse(&setup, &["telemetry", "send", "--dry-run"], "send dry run");
    may_refuse(
        &setup,
        &["telemetry", "send", "--dry-run", "--json"],
        "send dry run json",
    );
    // A sensitive-terms file makes `say` redact.
    for (id, files) in [
        ("send-terms", &[PLAIN, TERMS][..]),
        ("send-terms-sealed", &[TERMS][..]),
    ] {
        redacts(
            &Setup {
                id,
                cli: &[],
                files,
            },
            &["telemetry", "send"],
            "[REDACTED]: DO_NOT_TRACK is set\n",
            "send with terms",
        );
    }
    // Python stops on a profile that is not a map: native refuses.
    may_refuse(
        &Setup {
            id: "send-odd-profile",
            cli: &[],
            files: &[PLAIN, ("profile.yaml", "- one\n- two\n")],
        },
        &["telemetry", "send"],
        "send with an odd profile",
    );
}

#[test]
fn telemetry_record_install_matches_python() {
    strict(NOW);
    // Route key: "telemetry.record-install".
    let home = prepare_setup(&Setup {
        id: "install",
        cli: &[],
        files: &[PLAIN],
    });
    for (args, label) in [
        (
            &[
                "telemetry",
                "record-install",
                "--started",
                "1",
                "--ok",
                "true",
            ][..],
            "record-install ok",
        ),
        (
            &[
                "telemetry",
                "record-install",
                "--started",
                "7",
                "--ok",
                "false",
            ][..],
            "record-install failed",
        ),
    ] {
        assert_same(&home, args, true, label);
    }
    redacts(
        &Setup {
            id: "install-terms",
            cli: &[],
            files: &[PLAIN, TERMS],
        },
        &[
            "telemetry",
            "record-install",
            "--started",
            "1",
            "--ok",
            "true",
        ],
        "install numbers not recorded (an off [REDACTED] is set)\n",
        "record-install with terms",
    );
}

/// With no off switch the numbers are saved, and after a yes they become
/// the one install event. The duration is read from the clock, so the fresh
/// cases compare everything but its digits.
#[test]
fn telemetry_record_install_without_a_switch_matches_python() {
    strict(NOW);
    let started = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis()
        - 60_000)
        .to_string();
    let args = |started: &'static str| {
        [
            "telemetry",
            "record-install",
            "--started",
            started,
            "--ok",
            "true",
        ]
    };
    let started: &'static str = started.leak();
    let digitless = |events: &[String]| -> Vec<String> {
        events
            .iter()
            .map(|row| match row.split_once("\"duration_ms\":") {
                Some((head, tail)) => {
                    let tail = tail.trim_start_matches(|c: char| c == ' ' || c.is_ascii_digit());
                    format!("{head}\"duration_ms\":{tail}")
                }
                None => row.clone(),
            })
            .collect()
    };
    let names = |files: &[String]| -> Vec<String> {
        files
            .iter()
            .map(|line| line.split(' ').next().unwrap().to_owned())
            .collect()
    };
    for (id, settings) in [
        ("install-fresh", "{}\n"),
        ("install-yes", "telemetry_consent: 'yes'\n"),
    ] {
        let files: &'static [(&'static str, &'static str)] =
            Box::leak(Box::new([PLAIN, ("settings.yaml", settings)]));
        let mut home = common::prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        with_env(&mut home, "DO_NOT_TRACK", "0");
        let want = observe(&home, &args(started), &Side::Python);
        let native = observe(&home, &args(started), &Side::Native);
        assert_eq!(native.code, want.code, "{id}: exit");
        assert_eq!(native.stdout, want.stdout, "{id}: stdout");
        assert_eq!(names(&native.files), names(&want.files), "{id}: files");
        assert_eq!(
            digitless(&native.events),
            digitless(&want.events),
            "{id}: events"
        );
        // A time long past is the same error on both sides.
        common::assert_same(&home, &args("1"), true, "record-install old");
    }
}
