//! Parity cases for the `rust-02` native handlers (`src/steps/rust02.rs`):
//! the test environment sets `DO_NOT_TRACK=1`, so both telemetry commands
//! return at once on both sides. Plus cases native must refuse, and the
//! redaction of each printed line when the home has sensitive terms.
mod common;
use common::{assert_same, observe, prepare_setup, strict, Setup, Side};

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

fn refuses(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    assert!(
        !assert_same(&home, args, false, label),
        "{label}: {args:?} served"
    );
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
    refuses(&setup, &["telemetry", "send", "--dry-run"], "send dry run");
    refuses(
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
    refuses(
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
