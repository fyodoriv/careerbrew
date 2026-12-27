//! Part C of the unit test map (#2088): corporate setup and connector policy.
//! All data is made up. No Python runs.

mod port_home;

use port_home::Home;
use serde_json::Value;

const NOW: &str = "2026-10-19T09:00:00+00:00";

#[test]
fn a_corporate_switch_refuses_prep_data_and_clears_job_outputs() {
    let home = Home::new(&[]);
    home.ok(NOW, &["init"]);
    home.ok(NOW, &["interview", "Stripe"]);
    assert!(home.data.join("out/interview-stripe.md").exists());
    home.ok(NOW, &["prep", "story", "s", "--competencies", "leadership"]);
    let (code, out, err) = home.run(NOW, &["machine", "set", "corporate"]);
    assert_eq!(code, 2, "{out}{err}");
    assert!((out + &err).contains("job-hunt data found in prep/"));
    std::fs::remove_file(home.data.join("prep/stories.yaml")).unwrap();
    home.ok(NOW, &["machine", "set", "corporate"]);
    assert!(!home.data.join("out/interview-stripe.md").exists());
    assert!(!home.data.join("prep").exists());
}

#[test]
fn a_new_company_plugin_keeps_the_mail_and_calendar_hosts() {
    let home = Home::new(&[]);
    let plugin = home.base.join("p");
    home.ok(
        NOW,
        &[
            "plugin",
            "new",
            "AcmeCo",
            "--dir",
            plugin.to_str().unwrap(),
            "--connect",
            "jira",
            "--jira-url",
            "https://jira.acme.example.com",
            "--no-prompt",
        ],
    );
    let list = home.ok(NOW, &["plugin", "list"]);
    let text = std::fs::read_to_string(plugin.join("careerbrew-plugin.yaml")).unwrap();
    let manifest = careerbrew_setup::value::yaml_read(&text).unwrap();
    let policy = careerbrew_setup::plugins::merge_policy(&[manifest], &Default::default());
    let allowed = careerbrew_setup::value::strings(policy.get("allowed_hosts"));
    assert!(!allowed.is_empty());
    for host in [
        "graph.microsoft.com",
        "api.fastmail.com",
        "calendar.google.com",
    ] {
        assert!(list.contains(host), "{host}: {list}");
        assert!(
            careerbrew_sources::http::host_allowed(host, Some(&allowed)),
            "{host}"
        );
    }
}

#[test]
fn a_calendar_link_and_an_imap_host_obey_the_host_policy() {
    let home = Home::new(&[
        ("day/calendars.yaml", "calendars:\n- {kind: ics, url: env:CB_ICS}\n"),
        (
            "mail.yaml",
            "accounts:\n- {name: m, kind: imap, host: imap.evil.example.net, port: 993, user: env:X, password: env:X}\n",
        ),
    ]);
    let plugin = home.base.join("acme");
    std::fs::create_dir(&plugin).unwrap();
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: acme\nversion: 1.0.0\npolicy:\n  allowed_routes: [local]\n  allowed_hosts: [jira.example.com]\n",
    )
    .unwrap();
    home.ok(NOW, &["plugin", "add", plugin.to_str().unwrap()]);
    let envs = [
        ("CB_ICS", "https://calendar.evil.example.net/x.ics"),
        ("X", "synthetic"),
    ];
    let (code, out, err) = home.run_with(NOW, &envs, &["day", "plan"]);
    assert_eq!(code, 0, "{out}{err}");
    let plan: Value = serde_json::from_str(&home.read("day/plan-2026-10-19.json")).unwrap();
    assert_eq!(
        plan["calendar_errors"],
        serde_json::json!(["ics: ConnectorError"])
    );
    let (code, out, err) = home.run_with(NOW, &envs, &["mail", "scan"]);
    assert_ne!(code, 64, "{out}{err}");
    assert!(
        (out.clone() + &err).contains("account error m: ConnectorError"),
        "{out}{err}"
    );

    let hosts = ["jira.example.com".to_owned()];
    for denied in ["calendar.evil.example.net", "imap.evil.example.net"] {
        assert!(!careerbrew_sources::http::host_allowed(
            denied,
            Some(&hosts)
        ));
    }
    let bridge = careerbrew_sources::http::host_allowed("127.0.0.1", Some(&hosts));
    assert!(bridge, "a mail bridge on this machine is always allowed");
}
