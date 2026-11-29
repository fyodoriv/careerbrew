//! Parity cases for the `rust-02` native handlers (`src/steps/rust02.rs`):
//! the test environment sets `DO_NOT_TRACK=1`, so both telemetry commands
//! return at once on both sides. Plus cases native must refuse.
mod common;
use common::{assert_same, prepare_setup, strict, Setup};

const NOW: &str = "2026-11-20T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const TERMS: (&str, &str) = ("sensitive-terms.txt", "zebrafruit\n");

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
    // Negative control: a sensitive-terms file makes `say` redact.
    refuses(
        &Setup {
            id: "send-terms",
            cli: &[],
            files: &[PLAIN, TERMS],
        },
        &["telemetry", "send"],
        "send with terms",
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
    refuses(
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
        "record-install with terms",
    );
}
