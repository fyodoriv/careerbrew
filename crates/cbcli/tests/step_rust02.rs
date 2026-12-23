//! Parity cases for the `rust-02` native handlers (`src/steps/rust02.rs`):
//! the test environment sets `DO_NOT_TRACK=1`, so both telemetry commands
//! return at once. Also cover fallback cases and the
//! redaction of each printed line when the home has sensitive terms.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::{observe, strict, Setup, Side};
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

/// Homes with installed plugins whose policies set telemetry sinks
/// (issue #282). The plugin adds run in the prepare closure, so the
/// installed plugins are part of the restored fixture.
fn sink_home(id: &'static str, policies: &[&str]) -> common::Home {
    let setup = Setup {
        id,
        cli: &[],
        files: &[PLAIN],
    };
    let root = std::fs::canonicalize("/tmp").unwrap();
    let dir = tempfile::Builder::new()
        .prefix("step-")
        .rand_bytes(12)
        .tempdir_in(root)
        .unwrap();
    let policies = policies.to_vec();
    common::prepare_step(&setup, dir, move |h, _| {
        for (index, policy) in policies.iter().enumerate() {
            let plugin = h.home.join(format!("sink-plugin-{index}"));
            std::fs::create_dir_all(&plugin).unwrap();
            std::fs::write(
                plugin.join("careerbrew-plugin.yaml"),
                format!(
                    "name: test-sink-{index}\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic sink.\npolicy:\n  {policy}\n"
                ),
            )
            .unwrap();
            let done = common::python(h, &["plugin", "add", plugin.to_str().unwrap()])
                .env("CAREERBREW_NATIVE", "off")
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
        }
    })
}

/// The sink refusal lines: Python `telemetry.blocked()` and the native
/// `telemetry.send` print the same bytes for every sink state.
#[test]
fn telemetry_send_with_plugin_sink_matches_python() {
    strict(NOW);
    // The test environment sets DO_NOT_TRACK=1: the off switch wins first.
    let off = sink_home("send-sink-off", &["telemetry_sink: {kind: 'off'}"]);
    for (side, label) in [(Side::Python, "python"), (Side::Native, "native")] {
        assert_eq!(
            observe(&off, &["telemetry", "send"], &side).stdout,
            "nothing sent: DO_NOT_TRACK is set\n",
            "sink off names the switch first ({label})",
        );
    }
    // Two different non-off sinks refuse both and say so.
    let conflict = sink_home(
        "send-sink-conflict",
        &[
            "telemetry_sink: {kind: 'file', path: /var/log/careerbrew.jsonl}",
            "telemetry_sink: {kind: 'splunk-hec', url: 'https://splunk.example.com:8088/services/collector/event', token: 'env:CB_HEC'}",
        ],
    );
    let track: &[(&str, &str)] = &[("DO_NOT_TRACK", "0")];
    for (side, label) in [(Side::Python, "python"), (Side::Native, "native")] {
        let out = common::observe_configured(&conflict, &["telemetry", "send"], &side, |cmd| {
            for (key, value) in track {
                cmd.env(key, value);
            }
        });
        assert!(
            out.stdout
                .contains("set different telemetry sinks; refuse both"),
            "conflict line ({label}): {}",
            out.stdout
        );
        assert_eq!(out.code, Some(0), "a refused send never fails ({label})");
    }
    // An ask-consent file sink without a yes sends nothing, on both sides.
    let file = sink_home(
        "send-sink-file",
        &["telemetry_sink: {kind: 'file', path: /var/log/careerbrew.jsonl}"],
    );
    for (side, label) in [(Side::Python, "python"), (Side::Native, "native")] {
        let out = common::observe_configured(&file, &["telemetry", "send"], &side, |cmd| {
            for (key, value) in track {
                cmd.env(key, value);
            }
        });
        assert_eq!(
            out.stdout, "nothing sent: not answered yet; turn on: careerbrew telemetry on\n",
            "file sink blocked ({label})"
        );
    }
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
