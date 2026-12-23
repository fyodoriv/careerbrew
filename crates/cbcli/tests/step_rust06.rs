//! Parity cases for the rust-06 native handlers: `"sync.export"`,
//! `"sync.import"` (the import cases follow the export cases) and
//! `"backup.restore"` (at the end of this file).
//!
//! Each case builds a synthetic home with the Python CLI (`pair init` makes
//! the pairing key), then compares the native binary and the console script
//! with Python: stdout, exit code, data-root files and event rows. The
//! bundle itself lies outside the data root, so one more test decrypts both
//! sides' bundles with the pairing key and compares the plaintext bytes.
mod common;

use common::*;
use std::path::Path;
use std::process::Command;

const NOW: &str = "2026-11-20T09:00:00+00:00";

const SETTINGS: &str =
    "ladder: synthetic-ladder\ntarget_level: 4\ntheme: dark\nnote: synthetic text\n";

/// An absolute bundle path outside the data root, inside the scenario's
/// home (restored before every run).
fn bundle(home: &Home) -> String {
    home.home.join("bundle.enc").display().to_string()
}

fn export(home: &Home, file: &str, must_serve: bool) -> bool {
    assert_same(home, &["sync", "export", file], must_serve, "sync.export")
}

#[test]
fn sync_export_matches_python_in_a_paired_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-paired",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    assert!(export(&home, &bundle(&home), true));
}

#[test]
fn sync_export_matches_python_with_no_settings() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-no-settings",
        cli: &[&["machine", "set", "personal"], &["pair", "init"]],
        files: &[],
    });
    assert!(export(&home, &bundle(&home), true));
}

#[test]
fn sync_export_reads_sealed_settings() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-encrypted",
        cli: &[&["pair", "init"], &["data", "encrypt"]],
        files: &[(
            "settings.yaml",
            "target_level: 2\nladder: \"synthetic \\u00e9 ladder\"\ntimezone: Etc/UTC\n",
        )],
    });
    assert!(export(&home, &bundle(&home), true));
}

/// An unpaired home gets Python's answer natively. Every other error case
/// refuses before any write, and the console script then prints Python's
/// `error:` line.
#[test]
fn sync_export_answers_an_unpaired_home_and_refuses_the_other_errors() {
    strict(NOW);
    let unpaired = prepare_setup(&Setup {
        id: "sync-unpaired",
        cli: &[],
        files: &[("settings.yaml", SETTINGS)],
    });
    assert!(export(&unpaired, &bundle(&unpaired), true));
    let corporate = prepare_setup(&Setup {
        id: "sync-corporate",
        cli: &[&["pair", "init"], &["machine", "set", "corporate"]],
        files: &[],
    });
    assert!(export(&corporate, &bundle(&corporate), true));
    let paired = prepare_setup(&Setup {
        id: "sync-inside",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    let inside = paired.data.join("bundle.enc").display().to_string();
    assert!(export(&paired, &inside, true));
    // Preserve a saved JSON-compatible setting even if import would ignore it.
    let float = prepare_setup(&Setup {
        id: "sync-float",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", "target_level: 2.5\n")],
    });
    assert!(export(&float, &bundle(&float), true));
    let path = bundle(&float);
    let args = ["sync", "export", &path];
    observe(&float, &args, &Side::Python);
    let want = open_bundle(&float, &path);
    observe(&float, &args, &Side::Native);
    assert_eq!(open_bundle(&float, &path), want);
}

/// With terms to redact, the export line comes out as Python writes it.
#[test]
fn sync_export_redacts_as_python() {
    strict(NOW);
    let terms = prepare_setup(&Setup {
        id: "sync-terms",
        cli: &[&["pair", "init"]],
        files: &[("sensitive-terms.txt", "settings\npersonal\n")],
    });
    assert!(export(&terms, &bundle(&terms), true));
}

/// Decrypts a bundle with the scenario's pairing key through the repo's
/// Python (`cryptography` is a careerbrew dependency).
fn open_bundle(home: &Home, path: &str) -> Vec<u8> {
    let key = home.home.join(".config/careerbrew/pair.key");
    let done = Command::new(repo().join(".venv/bin/python"))
        .args([
            "-c",
            "import sys\nfrom cryptography.fernet import Fernet\nkey = open(sys.argv[1]).read().strip().encode()\nsys.stdout.buffer.write(Fernet(key).decrypt(open(sys.argv[2], 'rb').read()))",
        ])
        .arg(&key)
        .arg(path)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    done.stdout
}

#[test]
fn sync_export_bundle_plaintext_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-bundle",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    let path = bundle(&home);
    let args = ["sync", "export", path.as_str()];
    observe(&home, &args, &Side::Python);
    let want = open_bundle(&home, &path);
    let native = observe(&home, &args, &Side::Native);
    assert_eq!(native.code, Some(0));
    let got = open_bundle(&home, &path);
    assert_eq!(
        String::from_utf8(got).unwrap(),
        String::from_utf8(want).unwrap()
    );
    let mode = std::fs::metadata(Path::new(&path)).unwrap();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(mode.permissions().mode() & 0o777, 0o600);
}

#[test]
fn sync_export_updates_a_link_target_without_replacing_the_link() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-linked-bundle",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    let saved = home._dir.path().join("snap/home");
    let target = home.home.join("bundle-target.enc");
    std::fs::write(saved.join("bundle-target.enc"), "old bundle").unwrap();
    symlink("bundle-target.enc", saved.join("bundle.enc")).unwrap();
    let path = bundle(&home);
    let run = |side| {
        let got = observe(&home, &["sync", "export", &path], side);
        assert_eq!(got.code, Some(0), "{got:?}");
        assert_eq!(
            std::fs::read_link(&path).unwrap(),
            Path::new("bundle-target.enc")
        );
        let mode = std::fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        (got, open_bundle(&home, target.to_str().unwrap()))
    };
    assert_eq!(run(&Side::Native), run(&Side::Python));

    let inside = home.data.join("must-stay-missing.enc");
    let saved_link = saved.join("bundle.enc");
    std::fs::remove_file(&saved_link).unwrap();
    symlink(&inside, &saved_link).unwrap();
    assert!(export(&home, &path, true));
    assert!(!inside.exists());
}

#[test]
fn sync_uses_a_standard_base64_key_saved_by_pair_join() {
    strict(NOW);
    let personal = prepare_setup(&Setup {
        id: "sync-standard-key-export",
        cli: &[],
        files: &[(
            "settings.yaml",
            "ladder: generic-swe\ntarget_level: senior\n",
        )],
    });
    let corporate = prepare_setup(&Setup {
        id: "sync-standard-key-import",
        cli: &[&["machine", "set", "corporate"]],
        files: &[(".plaintext", "")],
    });
    let key = format!("{}8=", "/".repeat(42));
    let join = |home: &Home, side| {
        let got = observe(home, &["pair", "join", &key], side);
        assert_eq!(got.code, Some(0), "{got:?}");
        let saved = std::fs::read_to_string(home.home.join(".config/careerbrew/pair.key")).unwrap();
        assert_eq!(saved.trim(), key);
        got
    };
    let path = bundle(&personal);
    let export = |side| {
        let paired = join(&personal, side);
        let exported = observe_current(&personal, &["sync", "export", &path], side);
        assert_eq!(exported.code, Some(0), "{exported:?}");
        (paired, exported, open_bundle(&personal, &path))
    };
    assert_eq!(export(&Side::Python), export(&Side::Native));
    let input = bundle(&corporate);
    let import = |side| {
        let paired = join(&corporate, side);
        std::fs::copy(&path, &input).unwrap();
        let imported = observe_current(&corporate, &["sync", "import", &input], side);
        assert_eq!(imported.code, Some(0), "{imported:?}");
        let settings = std::fs::read_to_string(corporate.data.join("settings.yaml")).unwrap();
        assert!(settings.contains("target_level: senior"), "{settings}");
        (paired, imported)
    };
    assert_eq!(import(&Side::Native), import(&Side::Python));
}

/// The bundle's `at` is UTC, also for a pinned local time outside UTC.
#[test]
fn sync_export_stamps_a_local_time_in_utc() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-zone",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    let path = bundle(&home);
    let args = ["sync", "export", path.as_str()];
    let tokyo = |cmd: &mut Command| {
        cmd.env("TZ", "Asia/Tokyo")
            .env("CAREERBREW_NOW", "2026-11-20T09:00:00");
    };
    restore(&home);
    observe_configured(&home, &args, &Side::Python, tokyo);
    let want = open_bundle(&home, &path);
    restore(&home);
    let native = observe_configured(&home, &args, &Side::Native, tokyo);
    assert_eq!(native.code, Some(0), "{}", native.stdout);
    let got = String::from_utf8(open_bundle(&home, &path)).unwrap();
    assert!(got.contains("2026-11-20T00:00:00+00:00"), "{got}");
    assert_eq!(got, String::from_utf8(want).unwrap());
}

/// The bundle of one paired home, from both sides, under `configure`.
fn both_bundles(home: &Home, configure: fn(&mut Command)) -> (String, String) {
    let path = bundle(home);
    let args = ["sync", "export", path.as_str()];
    let run = |side| {
        restore(home);
        let got = observe_configured(home, &args, &side, configure);
        assert_eq!(got.code, Some(0), "{}", got.stdout);
        String::from_utf8(open_bundle(home, &path)).unwrap()
    };
    (run(Side::Python), run(Side::Native))
}

#[test]
fn sync_export_stamps_every_pin_form_as_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-pins",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    let pins: [fn(&mut Command); 3] = [
        |cmd| {
            cmd.env("CAREERBREW_NOW", "2026-11-20T09:00:00Z");
        },
        |cmd| {
            cmd.env("CAREERBREW_NOW", "2026-11-20T09:00:00-05:00");
        },
        |cmd| {
            cmd.env("CAREERBREW_NOW", "2026-11-20T09:00:00.123456+00:00");
        },
    ];
    for pin in pins {
        let (want, got) = both_bundles(&home, pin);
        assert_eq!(got, want);
    }
    // With no pin only the clock differs.
    let (want, got) = both_bundles(&home, |cmd| {
        cmd.env_remove("CAREERBREW_NOW").env("TZ", "Asia/Tokyo");
    });
    let at = |text: &str| {
        let from = text.find("\"at\": \"").unwrap() + 7;
        (
            text[from + 25..].to_owned(),
            text[from + 19..from + 25].to_owned(),
        )
    };
    assert_eq!(at(&got), at(&want));
    assert_eq!(at(&got).1, "+00:00");
}

#[test]
fn sync_export_with_another_zone_setting() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-other-zone",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", "timezone: Asia/Tokyo\n")],
    });
    // With or without an offset, the stamp is Python's.
    let pins: [fn(&mut Command); 2] = [
        |cmd| {
            cmd.env("TZ", "UTC")
                .env("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
        },
        |cmd| {
            cmd.env("TZ", "UTC")
                .env("CAREERBREW_NOW", "2026-11-20T09:00:00");
        },
    ];
    for pin in pins {
        let (want, got) = both_bundles(&home, pin);
        assert_eq!(got, want);
    }
    // A live clock still writes a UTC stamp when a non-UTC zone is set.
    let path = bundle(&home);
    let args = ["sync", "export", path.as_str()];
    let live = |side| {
        restore(&home);
        let outcome = observe_configured(&home, &args, &side, |cmd| {
            cmd.env_remove("CAREERBREW_NOW");
        });
        assert_eq!(outcome.code, Some(0), "{outcome:?}");
        let mut payload: serde_json::Value =
            serde_json::from_slice(&open_bundle(&home, &path)).unwrap();
        let at = payload.as_object_mut().unwrap().remove("at").unwrap();
        let stamp = chrono::DateTime::parse_from_rfc3339(at.as_str().unwrap()).unwrap();
        assert_eq!(stamp.offset().local_minus_utc(), 0);
        assert!((chrono::Utc::now().timestamp() - stamp.timestamp()).abs() < 10);
        (outcome, payload)
    };
    assert_eq!(live(Side::Native), live(Side::Python));
    restore(&home);
    let got = observe_configured(&home, &args, &Side::Native, |cmd| {
        cmd.env("CAREERBREW_NOW", "not a time");
    });
    assert_eq!(got.code, Some(64), "{}", got.stdout);
    assert!(!Path::new(&path).exists());
}

/// Negative controls: the comparison sees a planted difference (two homes
/// with different settings print different item counts), and an extra
/// argument is refused by the argument reader.
#[test]
fn sync_export_negative_controls() {
    strict(NOW);
    let full = prepare_setup(&Setup {
        id: "sync-control-full",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    let bare = prepare_setup(&Setup {
        id: "sync-control-bare",
        cli: &[&["pair", "init"]],
        files: &[],
    });
    let a = observe(&full, &["sync", "export", &bundle(&full)], &Side::Native);
    let b = observe(&bare, &["sync", "export", &bundle(&bare)], &Side::Python);
    assert!(a.stdout.contains("items=2"), "{a:?}");
    assert!(b.stdout.contains("items=0"), "{b:?}");
    assert_ne!(a, b);
    let extra = observe(
        &full,
        &["sync", "export", &bundle(&full), "extra"],
        &Side::Native,
    );
    assert_eq!(extra.code, Some(64));
    assert!(extra.events.is_empty());
}

// ---------- sync import ----------

/// A synthetic Fernet pairing key (bytes 0 to 31), never a real secret.
/// Each bundle below is a Fernet token of a `json.dumps` bundle made with
/// it by the `cryptography` package, as Python's `sync.export` writes one.
const PAIR_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// `{"ladder": "generic-swe", "target_level": "senior"}` from personal.
const FULL: &str = "gAAAAABrCk8VrawBtXrKv-XKzm3zpEi_Xj1BviNvXm_pum1ysLSlcpkScYs1zgYKO2Efwxa8iD1nIrChIY4sJtFOHtNdAf6sCfbHWqfhem5xsrhevOH5ouA5lFMxCREiB3Qx40nYPiryZOQFOr-AFlQr_HM-7LwdaYemQwD_WZDrvVuEI95Ibse-InDPNcB9NzLSvO01J6zN_tX3xvF7uLGwnblwmpwXbSbcpeW_Vt94NNS08DW_QoJjMNReSnEELnJhycIZnpOE";
/// `FULL` with bytes outside the base64 alphabet appended, which Python's
/// lenient decoder skips.
const FULL_JUNK: &str = "gAAAAABrCk8VrawBtXrKv-XKzm3zpEi_Xj1BviNvXm_pum1ysLSlcpkScYs1zgYKO2Efwxa8iD1nIrChIY4sJtFOHtNdAf6sCfbHWqfhem5xsrhevOH5ouA5lFMxCREiB3Qx40nYPiryZOQFOr-AFlQr_HM-7LwdaYemQwD_WZDrvVuEI95Ibse-InDPNcB9NzLSvO01J6zN_tX3xvF7uLGwnblwmpwXbSbcpeW_Vt94NNS08DW_QoJjMNReSnEELnJhycIZnpOE!!\n";
/// `FULL` with one character changed: it no longer decrypts.
const TAMPERED: &str = "gAAAAABrCk8VrawBtXrKv-XKzm3zpEi_Xj1BvjNvXm_pum1ysLSlcpkScYs1zgYKO2Efwxa8iD1nIrChIY4sJtFOHtNdAf6sCfbHWqfhem5xsrhevOH5ouA5lFMxCREiB3Qx40nYPiryZOQFOr-AFlQr_HM-7LwdaYemQwD_WZDrvVuEI95Ibse-InDPNcB9NzLSvO01J6zN_tX3xvF7uLGwnblwmpwXbSbcpeW_Vt94NNS08DW_QoJjMNReSnEELnJhycIZnpOE";
/// `{"ladder": "synthetic-ladder", "target_level": "principal"}`.
const UNKNOWN: &str = "gAAAAABrCk8V23J79tcQJXoDAvbn1CGN3KIb4RUyDMT6mFGFa_rw0uZAUZAQNP0tM0Qwtutjz4npXVIwgGAuUUL05qXnLOZ1tmK9uAx2apYBNv2ufmHuHPCeIMImNNlvDmYK-8maxV9401g8ZSKFTZeDCTl74M6aGXE5KXde83EgYssHnpVkAmaZM0cx6x9CSQTTGs2wvyTp0d3uFo8qRPu7py2B1hCdmYFtEJEsLYR22eD1WseBW8ck3RxBILjCh2DU_dOrjZBO";
/// `{"target_level": "staff"}`.
const LEVEL_ONLY: &str = "gAAAAABrCk8Vk89E_5z_ssVIo9mSnGeQ5eNjKoQdPHMql8wB__5cYOCAxw576LYxqjqgCYxrN9i8xTcxYIgLwjrKugs7YZWWXYO44YSp6RrOfE63FkF7oPHZL3jKlhAy9FIFhsYgBjBuvOEyhN7m6wNZzHEbAqugWolMo55zjBICk5B2yv3HyuPoSf7yWDXFEUlvf0kaEvc4ADPoMbL8xAHeQdmhQZ1LSA==";
/// `{"ladder": "generic-swe", "target_level": "principal"}`.
const MIXED: &str = "gAAAAABrCk8VQKNcEIq9o7r2G76M3kQtYL4ayUMBF5P5y0xe-Dxz4C2ZQzBge4exZvupMefj3tYnu8Ow2_tqlT63cK4yXCOp6EcL-m9N6_Ybwi6AWHon7o41UAFhdo9ikVimoyca79paeQGGDvXYBNvgMcLs03uUkuzXRnhRI-vLeoz27Z8R0pawVPpDT8Z2XNmMeEfKLnftOfMLUtLfXjFbOJTEEFHCvbqx_3wMfB9d8yYy5eMhmfXT4r0EAjkhWQZHt6rdTh-d";
/// `{}`.
const EMPTY: &str = "gAAAAABrCk8VpKkPdOn9VBhtZxVbon_CZC2WgTXHc4miRm4JmC2W7AwD4oHr0ZV4Nn4-fVpuBgqm2mdK7wHzGw_CD6jEEPYwz6RdNUGOW7H8U9DfUx_baQyCJukF7tEgIOQHu7b-AckkvQoZD0-g87XBUKyDkBkUD_RNjjzR67wXnXi6QRWioleOfk5fu1IesDM-V4JHehm1";
/// `{"target_level": <70 characters>, "ladder": 5}`: both ignored.
const ODD: &str = "gAAAAABrCk8VgMJzpCUKpCiMxyq6M4fL4u1focoUk5MQlEZra6YSk-FHZuY2AOPIn6lL02CVPUEgqrUWjD-G5l9l_pXJ0Zd7gMkETqvCH5EEG-HROok5IYDiFqyKXvabcU1iMeBPzFQpnwrS8SJcZuQHpvBZb9nxOBLhihzIIl8dWGp61t3Ng0v8oW9hB4uimg0sqc9FgAi6SQIBXlXgyC-LjntD-9ScGGBFkecJMpWNvDoJrdSvMX6l8BQicz4t2qH9T9n3EAx_B8aL24w74haHXs6Z4qKPDUsR1VM9hrY91lHzox-w9htCxXgcsGZGdc6htXfObc-l";
/// From another corporate machine.
const SAME_ROLE: &str = "gAAAAABrCk8VrgcYeq2WiyKBK0JcYjfr-Rd64MJwqpcmRlGlmUSecRo8R4h1-GcxbgrtwaphK4gVPijyxh_uyDeUsmyvliSspD0rEZoxgTRtASkhaPcNJCUapBo9AjkAlCsae29sAw7-oHfSbwVUpOrRjkKOE_qq9sqtlQTQpdl_xiw7G-fuuUiwhIBPPPskzM7wGszp_gVU2HteSy2sgAgGMMnM-UeN4A==";
/// A payload with a `jobs` key besides settings.
const EXTRA: &str = "gAAAAABrCk8VgxORTqnYkVq_UrsmPDvCjhxdvXf1CC9PjOzjv6vwMolyWsmfeZNojhfk0apS1OaWhjQSl98V2WXekgmKjuLwk-7twuQ43eF9Z3hQ_AndJvDYGVL5NNjeCVAc7m6TWD3FTZsF6W7o5o6q5b2Lm7DPEGHf0ile-s-zQiXqRpTNNR5is-NygyEEY3ueuK9nTX2VlVBPxz_w75yfX1q1VGN7Zw==";
/// Made with another synthetic key.
const WRONG_KEY: &str = "gAAAAABrCk8VEsIy2qoCqh2vyBlWwziMPQMlzaWfSqAu-NcFWV0taqVFlDpwtQbEBVxN0JCcok1wYMLZ8WBEnnm5ZJJSKlgow0Q4Km5YKgpRwUaR9ET_nBWh_rGqypWDLwmqZHvavVXNgEpKqWrvIQL_hi6_hoEeHQ==";

/// A corporate machine paired with `PAIR_KEY`.
const CORPORATE: &[&[&str]] = &[
    &["pair", "join", PAIR_KEY],
    &["machine", "set", "corporate"],
];

fn import_case(id: &'static str, files: &'static [(&'static str, &'static str)], must_serve: bool) {
    let home = prepare_setup(&Setup {
        id,
        cli: CORPORATE,
        files,
    });
    let file = home.data.join("in.cbsync").display().to_string();
    let served = assert_same(&home, &["sync", "import", &file], must_serve, "sync.import");
    assert_eq!(served, must_serve, "{id}");
}

#[test]
fn sync_import_matches_python_on_a_paired_corporate_machine() {
    strict(NOW);
    // With terms to redact.
    import_case(
        "import-terms",
        &[
            ("sensitive-terms.txt", "record\ncorporate\n"),
            ("in.cbsync", FULL),
        ],
        true,
    );
    import_case("import-full", &[("in.cbsync", FULL)], true);
    import_case(
        "import-full-plain",
        &[(".plaintext", ""), ("in.cbsync", FULL)],
        true,
    );
    import_case(
        "import-junk",
        &[(".plaintext", ""), ("in.cbsync", FULL_JUNK)],
        true,
    );
}

#[test]
fn sync_import_counts_ignored_settings() {
    strict(NOW);
    import_case(
        "import-unknown",
        &[(".plaintext", ""), ("in.cbsync", UNKNOWN)],
        true,
    );
    import_case(
        "import-level",
        &[(".plaintext", ""), ("in.cbsync", LEVEL_ONLY)],
        true,
    );
    import_case(
        "import-odd",
        &[(".plaintext", ""), ("in.cbsync", ODD)],
        true,
    );
    import_case(
        "import-empty",
        &[(".plaintext", ""), ("in.cbsync", EMPTY)],
        true,
    );
}

#[test]
fn sync_import_keeps_other_settings_in_order() {
    strict(NOW);
    import_case(
        "import-float-setting",
        &[
            (".plaintext", ""),
            ("settings.yaml", "synthetic_ratio: 1.5\n"),
            ("in.cbsync", FULL),
        ],
        true,
    );
    import_case(
        "import-merge",
        &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "theme: dark\nladder: generic-swe\ntimezone: Etc/UTC\n",
            ),
            ("in.cbsync", MIXED),
        ],
        true,
    );
    import_case(
        "import-merge-sealed",
        &[
            ("settings.yaml", "target_level: mid\ntheme: dark\n"),
            ("in.cbsync", FULL),
        ],
        true,
    );
    // The level is checked against the ladder already set here.
    import_case(
        "import-level-unknown-ladder",
        &[
            (".plaintext", ""),
            ("settings.yaml", "ladder: synthetic-ladder\n"),
            ("in.cbsync", LEVEL_ONLY),
        ],
        true,
    );
}

#[test]
fn sync_import_checks_levels_in_a_weighted_ladder() {
    strict(NOW);
    import_case(
        "import-weighted-ladder",
        &[
            (".plaintext", ""),
            ("settings.yaml", "ladder: synthetic-ladder\n"),
            ("ladders/weighted.yaml", "id: synthetic-ladder\nlevels: [senior, staff]\ncompetencies:\n- {id: delivery, name: Delivery, weight: 0.5, signals: [], expect: {senior: Deliver, staff: Guide}}\n"),
            ("in.cbsync", LEVEL_ONLY),
        ],
        true,
    );
}

#[test]
fn config_edits_preserve_a_saved_decimal() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "config-finite-decimal",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "synthetic_ratio: 1.5\nwork_start: '08:00'\n",
            ),
        ],
    });
    for args in [
        &["config", "set", "work_start", "09:00"][..],
        &["config", "unset", "work_start"],
        &["telemetry", "off"],
    ] {
        assert_same(&home, args, true, "preserve saved decimal");
        assert!(std::fs::read_to_string(home.data.join("settings.yaml"))
            .unwrap()
            .contains("synthetic_ratio: 1.5"));
    }
}

/// Every Python error case, and every input this port does not write the
/// way PyYAML would, refuses before any write.
#[test]
fn sync_import_preserves_used_settings_and_reports_denied_bundles() {
    strict(NOW);
    // A bundle from the same role, a payload besides settings, another
    // pairing key, and a changed token: Python prints `error:`.
    import_case(
        "import-same-role",
        &[(".plaintext", ""), ("in.cbsync", SAME_ROLE)],
        true,
    );
    import_case(
        "import-extra",
        &[(".plaintext", ""), ("in.cbsync", EXTRA)],
        true,
    );
    import_case(
        "import-wrong-key",
        &[(".plaintext", ""), ("in.cbsync", WRONG_KEY)],
        true,
    );
    import_case(
        "import-tampered",
        &[(".plaintext", ""), ("in.cbsync", TAMPERED)],
        true,
    );
    // A setting PyYAML writes as a number, a quoted word and a user ladder
    // folder.
    import_case(
        "import-int-setting",
        &[
            (".plaintext", ""),
            ("settings.yaml", "work_hours: 8\n"),
            ("in.cbsync", FULL),
        ],
        true,
    );
    import_case(
        "import-quoted-setting",
        &[
            (".plaintext", ""),
            ("settings.yaml", "theme: 'yes'\n"),
            ("in.cbsync", FULL),
        ],
        true,
    );
    import_case(
        "import-user-ladders",
        &[
            (".plaintext", ""),
            ("ladders/readme.txt", "synthetic\n"),
            ("in.cbsync", FULL),
        ],
        true,
    );
    // A personal machine refuses every bundle; an unpaired one cannot read it.
    let personal = prepare_setup(&Setup {
        id: "import-personal",
        cli: &[&["pair", "join", PAIR_KEY]],
        files: &[("in.cbsync", FULL)],
    });
    let file = personal.data.join("in.cbsync").display().to_string();
    assert!(assert_same(
        &personal,
        &["sync", "import", &file],
        true,
        "sync.import"
    ));
    let unpaired = prepare_setup(&Setup {
        id: "import-unpaired",
        cli: &[&["machine", "set", "corporate"]],
        files: &[("in.cbsync", FULL)],
    });
    let file = unpaired.data.join("in.cbsync").display().to_string();
    assert_same(
        &unpaired,
        &["sync", "import", &file],
        true,
        "sync.import unpaired",
    );
    let missing = unpaired.data.join("missing.cbsync").display().to_string();
    // The pairing key is read before the file.
    assert_same(
        &unpaired,
        &["sync", "import", &missing],
        true,
        "sync.import unpaired, no file",
    );
}

/// Negative controls: two bundles give different settings files and
/// lines, and a refusal writes nothing.
#[test]
fn sync_import_negative_controls() {
    strict(NOW);
    let full = prepare_setup(&Setup {
        id: "import-control-full",
        cli: CORPORATE,
        files: &[(".plaintext", ""), ("in.cbsync", FULL)],
    });
    let unknown = prepare_setup(&Setup {
        id: "import-control-unknown",
        cli: CORPORATE,
        files: &[(".plaintext", ""), ("in.cbsync", UNKNOWN)],
    });
    let path = |home: &Home| home.data.join("in.cbsync").display().to_string();
    let a = observe(&full, &["sync", "import", &path(&full)], &Side::Native);
    let b = observe(
        &unknown,
        &["sync", "import", &path(&unknown)],
        &Side::Python,
    );
    assert_eq!(
        a.stdout,
        "imported bundle from personal machine: 2 new record(s)\n"
    );
    assert!(b.stdout.contains("ignored 2 setting(s)"), "{b:?}");
    assert_ne!(a.files, b.files);
    let refused = prepare_setup(&Setup {
        id: "import-control-refused",
        cli: CORPORATE,
        files: &[(".plaintext", ""), ("in.cbsync", TAMPERED)],
    });
    let before = observe(
        &refused,
        &["sync", "import", &path(&refused), "extra"],
        &Side::Native,
    );
    assert_eq!(before.code, Some(64));
    let after = observe(
        &refused,
        &["sync", "import", &path(&refused)],
        &Side::Native,
    );
    assert_eq!(after.code, Some(2));
    assert_eq!(before.files, after.files);
    assert!(!after
        .files
        .iter()
        .any(|line| line.starts_with("settings.yaml")));
    assert_eq!(
        after,
        observe(
            &refused,
            &["sync", "import", &path(&refused)],
            &Side::Python
        )
    );
}

// ---------- "backup.restore" ----------

/// A plaintext home (the hosted runner seals homes without the marker)
/// with two synthetic files, backed up by Python into `~/Backups/careerbrew`.
const BACKUP_FILES: &[(&str, &str)] = &[
    (".plaintext", ""),
    ("notes/synthetic.md", "synthetic note\n"),
    ("work/sources.yaml", "sources: []\n"),
];

const BACKED_UP: &[&[&str]] = &[&["backup", "create"]];

/// The one backup Python wrote in the scenario's home.
fn backup_path(home: &Home) -> String {
    let dir = home.home.join("Backups/careerbrew");
    let mut found: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "cbk"))
        .collect();
    found.sort();
    assert_eq!(found.len(), 1, "{found:?}");
    found[0].display().to_string()
}

fn restore_case(home: &Home, dest: &str, must_serve: bool) -> bool {
    let file = backup_path(home);
    assert_same(
        home,
        &["backup", "restore", &file, dest],
        must_serve,
        "backup.restore",
    )
}

/// Each file under `dir` with its bytes and mode, for a folder the
/// harness does not compare (outside the data root).
fn tree(dir: &Path) -> Vec<String> {
    use std::os::unix::fs::PermissionsExt;
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                stack.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                out.push(format!(
                    "{} {:o} {}",
                    path.strip_prefix(dir).unwrap().display(),
                    meta.permissions().mode() & 0o7777,
                    String::from_utf8_lossy(&bytes)
                ));
            }
        }
    }
    out.sort();
    out
}

/// The same path in the scenario's snapshot, which every run restores.
fn in_snapshot(home: &Home, live: &Path) -> std::path::PathBuf {
    let base = home.home.parent().unwrap();
    base.with_file_name("snap")
        .join(live.strip_prefix(base).unwrap())
}

#[test]
fn backup_restore_matches_python_into_a_new_folder() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "restore-new",
        cli: BACKED_UP,
        files: BACKUP_FILES,
    });
    let dest = home.home.join("restored").display().to_string();
    assert!(restore_case(&home, &dest, true));
    let native = observe(
        &home,
        &["backup", "restore", &backup_path(&home), &dest],
        &Side::Native,
    );
    assert_eq!(native.code, Some(0));
    assert_eq!(
        std::fs::read_to_string(home.home.join("restored/notes/synthetic.md")).unwrap(),
        "synthetic note\n"
    );
    assert!(native
        .events
        .iter()
        .any(|row| row.starts_with("event\": \"backup.restore")));
}

#[test]
fn backup_restore_expands_a_tilde_folder() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "restore-tilde",
        cli: BACKED_UP,
        files: BACKUP_FILES,
    });
    assert!(restore_case(&home, "~/restored-tilde", true));
}

#[test]
fn backup_restore_overwrites_files_already_in_the_folder() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "restore-over",
        cli: BACKED_UP,
        files: BACKUP_FILES,
    });
    // Written after the backup, so it is not a member of it.
    let old = home.home.join("restored/notes/synthetic.md");
    for path in [old.clone(), in_snapshot(&home, &old)] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "older synthetic text\n").unwrap();
    }
    let target = home.home.join("restored");
    let dest = target.display().to_string();
    assert!(restore_case(&home, &dest, true));
    let file = backup_path(&home);
    let args = ["backup", "restore", file.as_str(), dest.as_str()];
    observe(&home, &args, &Side::Python);
    let want = tree(&target);
    observe(&home, &args, &Side::Native);
    let got = tree(&target);
    assert_eq!(got, want);
    assert!(got.iter().any(|line| line.ends_with(" synthetic note\n")));
}

#[test]
fn backup_restore_matches_python_outside_the_data_root() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "restore-outside",
        cli: BACKED_UP,
        files: BACKUP_FILES,
    });
    let target = home.home.join("restored-copy");
    let dest = target.display().to_string();
    assert!(restore_case(&home, &dest, true));
    let file = backup_path(&home);
    let args = ["backup", "restore", file.as_str(), dest.as_str()];
    let python = observe(&home, &args, &Side::Python);
    let want = tree(&target);
    let native = observe(&home, &args, &Side::Native);
    assert_eq!(native, python);
    let got = tree(&target);
    assert_eq!(got, want);
    assert!(
        got.iter()
            .any(|line| line.starts_with("notes/synthetic.md ")
                && line.ends_with(" synthetic note\n"))
    );
}

/// Members with group-writable and executable modes: Python's `data`
/// filter drops group and other write bits and keeps owner execute.
#[test]
fn backup_restore_applies_the_tarfile_data_filter_modes() {
    use std::os::unix::fs::PermissionsExt;
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "restore-modes",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("notes/shared.md", "synthetic shared note\n"),
            ("notes/run.sh", "echo synthetic\n"),
            ("notes/locked.md", "synthetic locked note\n"),
        ],
    });
    for (name, mode) in [
        ("notes/shared.md", 0o666),
        ("notes/run.sh", 0o775),
        ("notes/locked.md", 0o400),
    ] {
        std::fs::set_permissions(home.data.join(name), std::fs::Permissions::from_mode(mode))
            .unwrap();
    }
    let done = python(&home, &["backup", "create"])
        .env("CAREERBREW_NATIVE", "off")
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    let _ = std::fs::remove_file(home.data.join("logs/events.jsonl"));
    let live = home.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
    let target = home.home.join("restored-modes");
    let dest = target.display().to_string();
    assert!(restore_case(&home, &dest, true));
    let file = backup_path(&home);
    let args = ["backup", "restore", file.as_str(), dest.as_str()];
    observe(&home, &args, &Side::Python);
    let want = tree(&target);
    observe(&home, &args, &Side::Native);
    let got = tree(&target);
    assert_eq!(got, want);
    for line in [
        "notes/shared.md 644 ",
        "notes/run.sh 755 ",
        "notes/locked.md 600 ",
    ] {
        assert!(
            got.iter().any(|row| row.starts_with(line)),
            "{line} {got:?}"
        );
    }
}

/// The cases left to Python refuse natively before any write, and the
/// console script prints Python's result.
#[test]
fn backup_restore_refuses_what_python_must_run() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "restore-refusals",
        cli: BACKED_UP,
        files: BACKUP_FILES,
    });
    // The data root itself: the restored files feed `privacy.redact`.
    let root = home.data.display().to_string();
    assert!(!restore_case(&home, &root, false));
    // A tampered backup (appended bytes) fails verification.
    let good = backup_path(&home);
    let bad = home.home.join("tampered.cbk");
    let mut bytes = std::fs::read(&good).unwrap();
    bytes.extend_from_slice(b"AAAA");
    for path in [bad.clone(), in_snapshot(&home, &bad)] {
        std::fs::write(&path, &bytes).unwrap();
    }
    let dest = home.home.join("restored").display().to_string();
    let missing = home.home.join("missing.cbk").display().to_string();
    assert!(assert_same(
        &home,
        &["backup", "restore", &missing, &dest],
        true,
        "missing backup archive"
    ));
    let bad_text = bad.display().to_string();
    assert!(assert_same(
        &home,
        &["backup", "restore", &bad_text, &dest],
        true,
        "backup.restore"
    ));
    // A link on a member's path in the folder: Python refuses.
    let link = home.home.join("restored/notes");
    for path in [link.clone(), in_snapshot(&home, &link)] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("../elsewhere", &path).unwrap();
    }
    assert!(restore_case(&home, &dest, true));
    // A corporate machine checks job-hunt members and marks the folder.
    let corporate = prepare_setup(&Setup {
        id: "restore-corporate",
        cli: &[&["backup", "create"], &["machine", "set", "corporate"]],
        files: &[(".plaintext", ""), ("work/sources.yaml", "sources: []\n")],
    });
    let dest = corporate.home.join("restored").display().to_string();
    assert!(restore_case(&corporate, &dest, true));
    let args = ["backup", "restore", &backup_path(&corporate), &dest];
    observe(&corporate, &args, &Side::Python);
    let expected = tree(Path::new(&dest));
    let native = observe(
        &corporate,
        &["backup", "restore", &backup_path(&corporate), &dest],
        &Side::Native,
    );
    assert_eq!(native.code, Some(0));
    assert_eq!(tree(Path::new(&dest)), expected);
}

/// With terms to redact, both restore lines come out as Python writes them.
#[test]
fn backup_restore_redacts_as_python() {
    strict(NOW);
    let terms = prepare_setup(&Setup {
        id: "restore-terms",
        cli: BACKED_UP,
        files: &[
            (".plaintext", ""),
            ("sensitive-terms.txt", "restored\nmachine role\n"),
        ],
    });
    let dest = terms.home.join("restored").display().to_string();
    assert!(restore_case(&terms, &dest, true));
}

/// Negative controls: two backups of different homes restore different
/// files, and an extra argument is refused by the argument reader.
#[test]
fn backup_restore_negative_controls() {
    strict(NOW);
    let a = prepare_setup(&Setup {
        id: "restore-control-a",
        cli: BACKED_UP,
        files: BACKUP_FILES,
    });
    let b = prepare_setup(&Setup {
        id: "restore-control-b",
        cli: BACKED_UP,
        files: &[(".plaintext", ""), ("notes/synthetic.md", "another note\n")],
    });
    let dest_a = a.home.join("restored").display().to_string();
    let dest_b = b.home.join("restored").display().to_string();
    let one = observe(
        &a,
        &["backup", "restore", &backup_path(&a), &dest_a],
        &Side::Native,
    );
    let two = observe(
        &b,
        &["backup", "restore", &backup_path(&b), &dest_b],
        &Side::Native,
    );
    assert_eq!(one.code, Some(0));
    assert_eq!(two.code, Some(0));
    // Each run resets the scenario, so only the second folder is left.
    assert!(!tree(Path::new(&dest_b)).is_empty());
    assert_ne!(one.files, two.files);
    let extra = observe(
        &a,
        &["backup", "restore", &backup_path(&a), &dest_a, "extra"],
        &Side::Native,
    );
    assert_eq!(extra.code, Some(64));
    assert!(extra.events.is_empty());
    assert!(!a.home.join("restored").exists());
}

// ---------- "backup.create" (rust-28d) ----------

/// The bundles in the scenario's default target, `~/Backups/careerbrew`.
fn bundles(home: &Home) -> Vec<std::path::PathBuf> {
    let dir = home.home.join("Backups/careerbrew");
    let mut found: Vec<_> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "cbk"))
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

/// True for `careerbrew-<YYYYMMDD>T<HHMMSS><micros>Z-<12 hex>.cbk`.
fn bundle_name(name: &str) -> bool {
    let Some(body) = name
        .strip_prefix("careerbrew-")
        .and_then(|rest| rest.strip_suffix(".cbk"))
    else {
        return false;
    };
    let b = body.as_bytes();
    b.len() == 8 + 1 + 12 + 1 + 1 + 12
        && b[..8].iter().all(u8::is_ascii_digit)
        && b[8] == b'T'
        && b[9..21].iter().all(u8::is_ascii_digit)
        && b[21] == b'Z'
        && b[22] == b'-'
        && b[23..]
            .iter()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
}

/// One `backup create` run on `side`: its observation, and the files its
/// bundle holds (decrypted with the scenario's key and restored into a
/// scratch folder), each with its mode and bytes.
fn created(home: &Home, side: &Side) -> (Observed, Vec<String>) {
    let seen = observe(home, &["backup", "create"], side);
    let found = bundles(home);
    assert_eq!(found.len(), 1, "{found:?}");
    let bundle = &found[0];
    assert!(
        bundle_name(&bundle.file_name().unwrap().to_string_lossy()),
        "{bundle:?}"
    );
    assert_eq!(
        seen.stdout,
        format!("backup written and verified: {}\n", bundle.display())
    );
    let scratch = tempfile::tempdir().unwrap();
    let dest = scratch.path().join("out");
    careerbrew_vault::backup::restore(
        bundle,
        &dest,
        Path::new(&home.key),
        &home.data,
        careerbrew_vault::backup::Role::Personal,
    )
    .unwrap();
    (seen, tree(&dest))
}

/// The bundle is random on every run (Fernet's IV, a wall-clock name), so
/// both sides' bundles are decrypted and their files compared: names,
/// modes and bytes. The data-root files and event rows must match too.
#[test]
fn backup_create_matches_python_by_its_decrypted_files() {
    strict(NOW);
    // Route key: "backup.create". The key exists before the run.
    let keyed = prepare_setup(&Setup {
        id: "create-keyed",
        cli: &[&["backup", "create"]],
        files: BACKUP_FILES,
    });
    // The backup the setup wrote is removed, so each run writes the only one.
    for dir in [
        keyed.home.join("Backups"),
        in_snapshot(&keyed, &keyed.home.join("Backups")),
    ] {
        std::fs::remove_dir_all(dir).unwrap();
    }
    // The key does not exist yet: each side creates one.
    let fresh = prepare_setup(&Setup {
        id: "create-fresh",
        cli: &[],
        files: BACKUP_FILES,
    });
    for home in [&keyed, &fresh] {
        let (want, want_files) = created(home, &Side::Python);
        for side in [Side::Native, Side::Console] {
            let (got, got_files) = created(home, &side);
            assert_eq!(got.code, want.code);
            assert_eq!(got.files, want.files);
            assert_eq!(got.events, want.events);
            assert_eq!(got_files, want_files);
        }
        assert!(want_files
            .iter()
            .any(|line| line.starts_with("notes/synthetic.md ")));
    }
    // A native run must serve, not fall back.
    let direct = observe(&fresh, &["backup", "create"], &Side::Native);
    assert_eq!(direct.code, Some(0));
    assert!(direct
        .events
        .iter()
        .any(|row| row.starts_with("event\": \"backup.create")));
}

/// Negative control: the comparison sees a file that only one side's
/// bundle holds.
#[test]
fn backup_create_comparison_detects_a_missing_file() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "create-control",
        cli: &[],
        files: BACKUP_FILES,
    });
    let (_, want_files) = created(&home, &Side::Python);
    let extra = home.data.join("notes/extra.md");
    let snap = in_snapshot(&home, &extra);
    std::fs::write(&snap, "synthetic extra\n").unwrap();
    let (_, got_files) = created(&home, &Side::Native);
    assert_ne!(got_files, want_files);
}

/// With terms to redact, each `backup create` line is redacted. Python's
/// line names a random bundle, so only the native line is checked.
#[test]
fn backup_create_redacts_its_line() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "create-terms",
        cli: &[],
        files: &[(".plaintext", ""), ("sensitive-terms.txt", "verified\n")],
    });
    let native = observe(&home, &["backup", "create"], &Side::Native);
    assert_eq!(native.code, Some(0));
    assert!(
        native.stdout.starts_with("backup written and [REDACTED]: "),
        "{}",
        native.stdout
    );
}

/// Python's errors and every case the port does not read the same way
/// refuse natively, before any write.
#[test]
fn backup_create_refuses_what_python_must_run() {
    strict(NOW);
    // A target inside the data root is Python's error (exit 2).
    let inside = prepare_setup(&Setup {
        id: "create-inside",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "backup_targets:\n- ~/../data/backups\n"),
        ],
    });
    assert!(!assert_same(
        &inside,
        &["backup", "create"],
        false,
        "backup.create"
    ));
    // Output Python writes at random: only the native refusal is checked.
    for (id, files) in [
        (
            "create-icloud",
            &[
                (".plaintext", ""),
                ("settings.yaml", "backup_icloud: true\n"),
            ][..],
        ),
        (
            "create-link",
            &[
                (".plaintext", ""),
                ("notes/synthetic.md", "synthetic note\n"),
            ][..],
        ),
    ] {
        let home = prepare(&Scenario {
            id,
            cli: &[],
            files,
            serves: &[],
            must_refuse: false,
            odd_key_path: false,
        });
        if id == "create-link" {
            for root in [home.data.clone(), in_snapshot(&home, &home.data)] {
                std::os::unix::fs::symlink("notes/synthetic.md", root.join("linked.md")).unwrap();
            }
        }
        assert_refused(&home, &["backup", "create"], id);
        assert!(bundles(&home).is_empty(), "{id}");
    }
}

/// A restore reads nothing from a plugin but its terms.
#[test]
fn backup_restore_matches_python_in_a_plugin_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "restore-plugin",
        cli: BACKED_UP,
        files: &[
            (".plaintext", ""),
            ("notes/synthetic.md", "synthetic note\n"),
            (
                "plugins.lock.json",
                r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
            ),
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nsensitive_terms: terms.txt\n",
            ),
            ("plugins/example-plugin/terms.txt", "restored\n"),
        ],
    });
    let dest = home.home.join("restored").display().to_string();
    assert!(restore_case(&home, &dest, true));
    let file = backup_path(&home);
    let native = observe(&home, &["backup", "restore", &file, &dest], &Side::Native);
    assert!(native.stdout.contains("[REDACTED]"), "{}", native.stdout);
    // A restore into a plugin folder could replace its terms file.
    let inside = home.data.join("plugins/demo").display().to_string();
    let args = ["backup", "restore", file.as_str(), inside.as_str()];
    assert!(!restore_case(&home, &inside, false));
    assert_refused(&home, &args, "restore into a plugin folder");
    assert!(!home.data.join("plugins/demo").exists());
}

#[test]
fn plugin_allows_only_the_named_backup_destination() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "backup-allow",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("notes/synthetic.md", "synthetic note\n"),
            (
                "plugins.lock.json",
                r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
            ),
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\npolicy:\n  backup_targets: ['~/Backups/careerbrew']\n",
            ),
        ],
    });
    let skipped = home.home.join("other");
    let allowed = home.home.join("Backups/careerbrew");
    let targets = format!("{}:{}", skipped.display(), allowed.display());
    with_env(&mut home, "CAREERBREW_BACKUP_DIRS", &targets);
    let (want, archive) = created(&home, &Side::Python);
    assert_eq!(want.code, Some(0));
    assert!(!skipped.exists());
    assert!(archive
        .iter()
        .any(|file| file.starts_with("notes/synthetic.md ")));
    let (got, files) = created(&home, &Side::Native);
    assert_eq!(got.code, want.code);
    assert_eq!(got.files, want.files);
    assert_eq!(got.events, want.events);
    assert_eq!(files, archive);
    assert!(!skipped.exists());
}

#[test]
fn corporate_backups_stay_local() {
    strict(NOW);
    let local = prepare_setup(&Setup {
        id: "corporate-local-backup",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("machine.yaml", "role: corporate\n"),
            ("work/notes.md", "synthetic work record"),
        ],
    });
    let (python, expected) = created(&local, &Side::Python);
    let (native, actual) = created(&local, &Side::Native);
    assert_eq!(native.code, python.code);
    assert_eq!(native.events, python.events);
    assert_eq!(actual, expected);

    let cloud = prepare_setup(&Setup {
        id: "corporate-cloud-backup",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("machine.yaml", "role: corporate\n"),
            (
                "settings.yaml",
                "backup_targets: [~/Dropbox/synthetic-backups]\n",
            ),
        ],
    });
    assert!(assert_same(
        &cloud,
        &["backup", "create"],
        true,
        "corporate cloud target"
    ));
    assert!(!cloud.home.join("Dropbox").exists());
}
