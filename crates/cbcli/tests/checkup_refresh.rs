//! The source refresh of `checkup` without Python (#2129): synthetic homes,
//! no network.
mod port_home;
use port_home::Home;

const NOW: &str = "2026-10-20T09:00:00";
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
const LEDGER: &str = "work/projects.yaml";
const OUTLOOK: &str = "https://outlook.office.com/mail/inbox/id/AAQkSYNTH";
const APP: &str = "https://app.example.net/board/1";

/// Install a synthetic plugin that lets an agent read business data.
fn plugin(home: &Home, extra: &str) {
    let dir = home.base.join("policy-plugin");
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = format!(
        "name: test-policy\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic policy.\n{extra}"
    );
    std::fs::write(dir.join("careerbrew-plugin.yaml"), manifest).unwrap();
    home.ok(NOW, &["plugin", "add", dir.to_str().unwrap()]);
}

fn checkup(home: &Home, args: &[&str]) -> String {
    let (code, out, err) = home.run(NOW, args);
    assert!(code == 0 || code == 1, "{args:?} exit {code}: {out}{err}");
    out
}

fn sources(home: &Home, project: &str) -> Vec<serde_json::Value> {
    let text = home.read(LEDGER);
    let canon = careerbrew_vault::json_yaml::yaml_read(&text).unwrap();
    let every = careerbrew_setup::value::from_canon(&canon);
    every["projects"][project]["sources"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn a_refresh_repairs_old_refs_and_keeps_the_reference_choice() {
    let old = "projects:
  billing:
    sources:
    - {kind: tracker, ref: 'https://jira.example.com/browse/PROJ-7', checked_at: null, status: '', reference: true}
    - {kind: tracker, ref: PROJ-7, checked_at: null, status: ''}
    - {kind: chat, ref: '#C0123', checked_at: null, status: ''}
    - {kind: chat, ref: C0123, checked_at: null, status: ''}
    - {kind: repo, ref: 'https://github.com/acme/billing/tree/main/src', checked_at: null, status: ''}
    - {kind: repo, ref: acme/billing, checked_at: null, status: ''}
";
    let home = Home::new(&[SETTINGS, (LEDGER, old)]);
    let out = checkup(&home, &["checkup"]);
    assert!(
        out.contains("refreshed 0, proposed 0 new source(s)"),
        "{out}"
    );
    let rows = sources(&home, "billing");
    let refs: Vec<(&str, &str)> = rows
        .iter()
        .map(|row| (row["kind"].as_str().unwrap(), row["ref"].as_str().unwrap()))
        .collect();
    assert_eq!(
        refs,
        [
            ("tracker", "PROJ-7"),
            ("chat", "C0123"),
            ("repo", "acme/billing")
        ]
    );
    assert_eq!(rows[0]["reference"].as_bool(), Some(true));
    let saved = home.read(LEDGER);
    checkup(&home, &["checkup"]);
    assert_eq!(home.read(LEDGER), saved);
}

#[test]
fn a_tracked_sign_in_link_stays_stale_and_is_never_fetched() {
    let home = Home::new(&[SETTINGS]);
    plugin(&home, "policy:\n  agent_may_read_business: true\n");
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(NOW, &["work", "project", "absorb", "billing", OUTLOOK]);
    let out = checkup(&home, &["checkup"]);
    assert!(out.contains("project sources fresh (0 stale)"), "{out}");
    home.ok(
        NOW,
        &["work", "project", "reference", "billing", OUTLOOK, "--off"],
    );
    // Absorb stamped it today, and a refresh skips what was checked today.
    let later = "2026-10-30T09:00:00";
    let (_, out, _) = home.run(later, &["checkup"]);
    assert!(out.contains("1 stale; stalest: billing url"), "{out}");
    let rows = sources(&home, "billing");
    let reason = rows[0]["stale_reason"].as_str().unwrap();
    assert!(reason.contains("sign-in"), "{reason}");
}

#[test]
fn a_url_outside_allowed_hosts_is_one_you_read_not_a_failure() {
    let home = Home::new(&[SETTINGS]);
    plugin(
        &home,
        "agent_reads: [slack, gdocs]\npolicy:\n  agent_may_read_business: true\n  allowed_hosts: [example.org]\n",
    );
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(NOW, &["work", "project", "source", "billing", "url", APP]);
    let saved = home.read(LEDGER);
    let out = checkup(&home, &["checkup"]);
    assert!(
        out.contains("pass  project sources fresh (0 stale)"),
        "{out}"
    );
    assert_eq!(home.read(LEDGER), saved, "nothing is read or marked");
    let show = home.ok(NOW, &["work", "project", "show", "billing"]);
    assert!(show.contains("allowed_hosts"), "{show}");
}

#[test]
fn a_url_the_agent_reads_passes_checkup_and_is_never_fetched() {
    let home = Home::new(&[SETTINGS]);
    plugin(
        &home,
        "agent_reads: [slack, gdocs, url]\npolicy:\n  agent_may_read_business: true\n  allowed_hosts: [example.org]\n",
    );
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(NOW, &["work", "project", "source", "billing", "url", APP]);
    let out = checkup(&home, &["checkup"]);
    assert!(out.contains("1 more the agent reads itself"), "{out}");
    assert!(
        out.contains("pass  project sources fresh (0 stale"),
        "{out}"
    );
    let rows = sources(&home, "billing");
    let reason = rows[0]["stale_reason"].as_str().unwrap();
    assert!(reason.contains("the agent reads url sources"), "{reason}");
    assert_ne!(rows[0]["reference"].as_bool(), Some(true));
}
