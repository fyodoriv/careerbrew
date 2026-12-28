//! Native proofs for sign-in and network cases of the unit test map (#2088):
//! one token refresh per process, the setup step after an expiry, the free
//! calendar event and the device sign-in mail refusal. Synthetic data only.

mod port_home;

use careerbrew_day::loader::DayPlan;
use careerbrew_sources::calendar;
use careerbrew_sources::transport::{kept_for_process, outlook_bearer, Transport};
use careerbrew_sources::SourceError;
use port_home::Home;
#[cfg(target_os = "linux")]
use port_home::{assert_reads, watch_reads};
use std::cell::Cell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

const NOW: &str = "2026-10-19T10:00:00+00:00";

/// The recorded HTTP answers of the Python tests.
fn recorded() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/http")
}

#[test]
fn one_process_refreshes_the_token_once() {
    let calls = Cell::new(0);
    let read = |transport: &Transport, reference: &str| {
        kept_for_process(
            transport,
            reference,
            || {
                calls.set(calls.get() + 1);
                Ok((format!("synthetic-access-{}", calls.get()), 3600.0))
            },
            || Ok(()),
        )
        .unwrap()
    };
    let network = Transport::Network { deadline: None };
    assert_eq!(read(&network, "keychain:synthetic"), "synthetic-access-1");
    assert_eq!(read(&network, "keychain:synthetic"), "synthetic-access-1");
    assert_eq!(calls.get(), 1);
    // Another sign-in has a token of its own, and recorded answers keep none.
    assert_eq!(read(&network, "keychain:other"), "synthetic-access-2");
    let fixtures = Transport::Recorded(recorded());
    read(&fixtures, "keychain:synthetic");
    read(&fixtures, "keychain:synthetic");
    assert_eq!(calls.get(), 4);
    // The reader of a device sign-in takes the kept token. The reference names
    // no secret, so a read that skipped the store would fail, with no request.
    let seeded = read(&network, "env:CB_SYNTH_SEEDED_ONLY");
    let config = serde_json::json!({"auth": "device", "client_id": "synthetic-client",
        "token": "env:CB_SYNTH_SEEDED_ONLY"});
    assert_eq!(outlook_bearer(&network, &config, None).unwrap(), seeded);
    assert_eq!(calls.get(), 5);
}

#[test]
fn a_failure_after_the_refresh_keeps_the_new_token() {
    let network = Transport::Network { deadline: None };
    let first = kept_for_process(
        &network,
        "keychain:synthetic-unsaved",
        || Ok(("synthetic-access".to_owned(), 3600.0)),
        || Err(SourceError::connector("synthetic: the flag is not saved")),
    );
    assert!(first.is_err());
    let second = kept_for_process(
        &network,
        "keychain:synthetic-unsaved",
        || panic!("a second refresh"),
        || panic!("nothing new to save"),
    );
    assert_eq!(second.unwrap(), "synthetic-access");
}

#[test]
fn the_free_event_is_read_and_is_not_busy() {
    let fixtures = Transport::Recorded(recorded());
    let mut fetch = |url: &str| fixtures.get_json(url, &[], None);
    let mut events = calendar::graph_calendar(
        chrono::NaiveDate::from_ymd_opt(2026, 10, 19).unwrap(),
        calendar::zone("UTC").unwrap(),
        "https://graph.microsoft.com/v1.0",
        &mut fetch,
    )
    .unwrap();
    // The reader keeps the server's order; each caller sorts by start.
    events.sort_by_key(|event| event.start);
    let seen = events
        .iter()
        .map(|event| (event.title.as_str(), event.busy))
        .collect::<Vec<_>>();
    assert_eq!(seen, [("Focus time", false), ("Design review", true)]);
}

/// A home whose stand-in Keychain keeps what is stored in `stored`, with
/// recorded sign-in answers and a mailbox that refuses the token.
fn refused_mail(device: bool) -> (Home, String) {
    let account = if device {
        "auth: device, client_id: synthetic-client, token: 'keychain:careerbrew.graph'"
    } else {
        "token: 'env:CB_TEST_TOKEN'"
    };
    let accounts =
        format!("accounts:\n- {{name: work, kind: graph, me: [self@example.com], {account}}}\n");
    let home = Home::new(&[("mail.yaml", &accounts)]);
    let tool = home.base.join("security");
    fs::write(
        &tool,
        "#!/bin/sh\nif [ \"$1\" = -i ]; then cat >> \"$(dirname \"$0\")/stored\"; exit 0; fi\necho synthetic-refresh-token-1\n",
    )
    .unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
    let login = "login.microsoftonline.com/organizations_oauth2_v2.0_token.json";
    let fixtures = home.base.join("http");
    for host in ["login.microsoftonline.com", "graph.microsoft.com"] {
        fs::create_dir_all(fixtures.join(host)).unwrap();
    }
    fs::copy(recorded().join(login), fixtures.join(login)).unwrap();
    for leaf in [
        "v1.0_me_messages.json",
        "v1.0_me_mailFolders_inbox_messages.json",
    ] {
        fs::write(
            fixtures.join("graph.microsoft.com").join(leaf),
            r#"{"__status":401,"__reason":"Synthetic provider detail zq-mail-private"}"#,
        )
        .unwrap();
    }
    let path = format!("{}:/usr/bin:/bin", home.base.display());
    (home, path)
}

#[test]
fn only_a_static_token_refusal_shows_how_to_connect() {
    for device in [false, true] {
        let (home, path) = refused_mail(device);
        let fixtures = home.base.join("http");
        let env = [
            ("PATH", path.as_str()),
            ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
            ("CB_TEST_TOKEN", "test-token-not-real"),
        ];
        let (code, out, err) = home.run_with(NOW, &env, &["mail", "scan"]);
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains("(partial scan)"), "{out}");
        assert!(out.contains("account error work:"), "{out}");
        assert_eq!(
            out.contains("run `careerbrew connect outlook`"),
            !device,
            "{out}"
        );
        // The device sign-in got its token, so the refusal is the mailbox's.
        let stored = fs::read_to_string(home.base.join("stored")).unwrap_or_default();
        assert_eq!(
            stored.contains("synthetic-refresh-token-2"),
            device,
            "{stored}"
        );
        if device {
            assert!(out.contains("account error work: HTTPError"), "{out}");
            assert!(!out.contains("zq-mail-private"), "{out}");
            assert!(!err.contains("zq-mail-private"), "{err}");
        }
    }
}

#[test]
fn legacy_mail_looks_up_one_device_credential_and_skips_the_legacy_one() {
    let (home, path) = refused_mail(true);
    home.write("mail.yaml", "accounts:\n- {name: work, kind: graph, token: 'keychain:careerbrew.graph', me: [self@example.com]}\n");
    home.write("work/connectors.yaml",
        "connectors:\n- {kind: outlook, auth: device, client_id: synthetic-client, token: 'keychain:careerbrew.outlook.refresh'}\n");
    fs::write(
        home.base.join("security"),
        r#"#!/bin/sh
case "$*" in
  *careerbrew.outlook.refresh*) echo device >> "$HOME/lookups"; echo synthetic-refresh;;
  *) echo legacy >> "$HOME/lookups"; exit 1;;
esac
"#,
    )
    .unwrap();
    let fixtures = home.base.join("http");
    fs::write(
        fixtures.join("login.microsoftonline.com/organizations_oauth2_v2.0_token.json"),
        r#"{"access_token":"synthetic-access","expires_in":3600}"#,
    )
    .unwrap();
    fs::write(
        fixtures.join("graph.microsoft.com/v1.0_me_mailFolders_inbox_messages.json"),
        r#"{"value":[{"id":"invite","subject":"Synthetic invite"}]}"#,
    )
    .unwrap();
    let env = [
        ("PATH", path.as_str()),
        ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
    ];
    let (code, out, err) = home.run_with(NOW, &env, &["mail", "scan"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("1 message(s) from 1 of 1 account(s)"),
        "{out}{err}"
    );
    assert_eq!(
        fs::read_to_string(home.base.join("lookups")).unwrap(),
        "device\n"
    );
}

#[test]

fn legacy_mail_refreshes_the_short_lived_device_token_once() {
    let (home, path) = refused_mail(true);
    home.write(
        "mail.yaml",
        "accounts:\n- {name: work, kind: graph, token: 'keychain:careerbrew.graph'}\n",
    );
    home.write("work/connectors.yaml", "connectors:\n- {kind: outlook, auth: device, client_id: synthetic-client, token: 'keychain:careerbrew.outlook.refresh'}\n");
    fs::write(
        home.base.join("security"),
        "#!/bin/sh\ncase \"$*\" in\n *careerbrew.outlook.refresh*) echo device >> \"$HOME/lookups\"; echo synthetic-refresh;;\n *) echo legacy >> \"$HOME/lookups\"; exit 1;;\nesac\n",
    ).unwrap();
    let fixtures = home.base.join("http");
    let refresh = fixtures.join("login.microsoftonline.com/organizations_oauth2_v2.0_token.json");
    fs::write(
        &refresh,
        r#"{"access_token":"synthetic-access","expires_in":30}"#,
    )
    .unwrap();
    fs::write(
        fixtures.join("graph.microsoft.com/v1.0_me_mailFolders_inbox_messages.json"),
        r#"{"value":[{"id":"fixture","subject":"Synthetic invite"}]}"#,
    )
    .unwrap();
    #[cfg(target_os = "linux")]
    let opened = watch_reads(&refresh);
    let env = [
        ("PATH", path.as_str()),
        ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
    ];
    let (code, out, err) = home.run_with(NOW, &env, &["mail", "scan"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("1 message(s) from 1 of 1 account(s)"),
        "{out}{err}"
    );
    assert_eq!(
        fs::read_to_string(home.base.join("lookups")).unwrap(),
        "device\n"
    );
    #[cfg(target_os = "linux")]
    assert_reads(opened, 1);
}

static CALENDAR_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn outlook_counts_the_busy_event_once_with_or_without_a_calendar_file() {
    let _guard = CALENDAR_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let home = Home::new(&[(
        "work/connectors.yaml",
        "connectors:\n- {kind: outlook, token: 'env:CB_SYNTH_MEETINGS'}\n",
    )]);
    let _state = home.front(NOW);
    std::env::set_var("CB_SYNTH_MEETINGS", "synthetic");
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", recorded());
    let ctx = careerbrew_vault::transfer::Context::from_env().unwrap();
    let mut plan = DayPlan::new(
        careerbrew_vault::clock::aware_at(NOW)
            .unwrap()
            .timestamp_micros(),
    );
    plan.days = 1;
    plan.remote_calendars = true;
    plan.refresh_outlook = true;
    for explicit in [false, true] {
        if explicit {
            home.write(
                "day/calendars.yaml",
                "calendars:\n- {kind: graph, token: 'env:CB_SYNTH_MEETINGS'}\n",
            );
        }
        let read = careerbrew_day::loader::calendar(&ctx.root, &ctx.store(), &plan).unwrap();
        assert!(read.errors_on(plan.day.0).is_empty());
        // Intentional difference from the raw Graph reader: planning excludes free time.
        let meetings = read.day(plan.day.0);
        assert_eq!(meetings.len(), 1);
        assert_eq!(meetings[0].title, "Design review");
    }
}

#[test]
fn an_expired_sign_in_shows_one_reconnect_step_on_the_setup_page() {
    let _guard = CALENDAR_ENV.lock().unwrap_or_else(|e| e.into_inner());
    const STEP: &str = "Reconnect Outlook: run `careerbrew connect outlook` in your terminal.";
    let home = Home::new(&[(
        "work/connectors.yaml",
        "connectors:\n- {kind: outlook, auth: device, client_id: synthetic-client, tenant: synthetic-expired-tenant, token: 'env:CB_SYNTH_SIGN_IN'}\n",
    )]);
    std::env::set_var("CB_SYNTH_SIGN_IN", "synthetic-refresh-token");
    let _ = home.front(NOW);
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", recorded());
    // The calendar read gives the reconnect note, not an empty day without one.
    let ctx = careerbrew_vault::transfer::Context::from_env().unwrap();
    // `NOW` as local wall-clock time.
    let wall = chrono::NaiveDate::from_ymd_opt(2026, 10, 19)
        .and_then(|day| day.and_hms_opt(10, 0, 0))
        .unwrap();
    let mut plan = DayPlan::new(wall.and_utc().timestamp_micros());
    plan.days = 1;
    plan.remote_calendars = true;
    plan.refresh_outlook = true;
    let read = careerbrew_day::loader::calendar(&ctx.root, &ctx.store(), &plan).unwrap();
    assert_eq!(
        read.errors_on(plan.day.0),
        [careerbrew_day::meetings::RECONNECT]
    );
    assert!(read.day(plan.day.0).is_empty());
    // The read itself saved the flag that the setup page reads.
    assert!(home.read("work/outlook-auth.json").contains("true"));
    let state = |reconnect: bool| {
        home.write(
            "work/outlook-auth.json",
            &format!("{{\"reconnect\": {reconnect}}}"),
        );
        let ctx = careerbrew_vault::transfer::Context::from_env().unwrap();
        let answer = careerbrew_web::setup_views::setup(&ctx).unwrap().unwrap();
        let body: serde_json::Value =
            serde_json::from_str(&careerbrew_web::json::dumps(&answer)).unwrap();
        body["connectors"][0].clone()
    };
    let ctx = careerbrew_vault::transfer::Context::from_env().unwrap();
    let answer = careerbrew_web::setup_views::setup(&ctx).unwrap().unwrap();
    assert!(careerbrew_web::json::dumps(&answer).contains(STEP));
    let expired = state(true);
    assert_eq!(expired["ready"], false, "{expired}");
    assert_eq!(expired["steps"], serde_json::json!([STEP]));
    let signed_in = state(false);
    assert_eq!(signed_in["ready"], true, "{signed_in}");
}
