//! `work review-ask waiting` (issues #142, #171) and the live cycle's one review session.
//! These live only in Rust, so the cases check the native output against
//! synthetic GitHub answers.
//! Route keys: "work.review-ask".
mod common;
use common::{observe_current, prepare_setup, strict, with_env, Home, Observed, Setup, Side};
use serde_json::{json, Value};
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, UNIX_EPOCH};

const NOW: &str = "2026-10-25T16:00:00+00:00";
// One second before `NOW`: a later inbox file is from the future and not healthy.
const PULLED: u64 = 1_792_943_999;
const SHOP: &str = "https://github.com/example-shop/api/pull";
const SETTINGS: &str = "timezone: Etc/UTC\nreview_teams: [example-shop/web]\n\
    review_scope: ['web/**']\nlive_review_queue: true\n";
// A plugin that lets an agent see pull request links.
const PLUGIN: &str = "name: acme\nversion: 0.1.0\npolicy:\n  agent_may_read_business: true\n";
const TREE: &str = "11ac8f1c619944e0103f18ddf3b0dbd4aa7050f4505205f77cc2d1ccd64de659";

/// One pull request as the GraphQL answer holds it.
fn pr(number: u64, change: Value) -> Value {
    let mut pr = json!({
        "url": format!("{SHOP}/{number}"), "number": number, "isDraft": false,
        "updatedAt": "2026-10-24T09:00:00Z", "headRefOid": "new",
        "author": {"login": "peer", "__typename": "User"},
        "repository": {"nameWithOwner": "example-shop/api"},
        "reviewRequests": {"nodes": [
            {"requestedReviewer": {"slug": "web", "organization": {"login": "example-shop"}}}]},
        "viewerLatestReview": null,
        "files": {"pageInfo": {"hasNextPage": false}, "nodes": [{"path": "web/cart.ts"}]},
    });
    for (key, value) in change.as_object().unwrap() {
        pr[key] = value.clone();
    }
    pr
}

fn answer(requested: Vec<Value>) -> Value {
    let page = |nodes: Vec<Value>| json!({"pageInfo": {"hasNextPage": false}, "nodes": nodes});
    json!({"data": {"viewer": {"login": "owner"}, "requested": page(requested),
        "involved": page(Vec::new()), "reviewed": page(Vec::new())}})
}

fn home(id: &'static str, reply: &Value) -> Home {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[],
    });
    let lock = json!({"plugins": {"acme": {"commands": [], "exec_allowed": false,
        "extends": null, "first_installed_at": "2026-10-01T09:00:00+00:00",
        "installed_at": "2026-10-01T09:00:00+00:00", "local_path": "/synthetic/p",
        "name": "acme", "origin": "plugin:acme", "source": "local-folder",
        "tree_sha256": TREE, "version": "0.1.0"}}})
    .to_string();
    let replies = home.data.parent().unwrap().join("replies");
    let inbox = home.data.join("inbox/chat.json");
    let sources = format!(
        "sources:\n- {{name: chat, kind: chat, required: true, adapter: file, inbox: '{}'}}\n",
        inbox.display()
    );
    for (path, text) in [
        (home.data.join("settings.yaml"), SETTINGS),
        (
            home.data.join("plugins/acme/careerbrew-plugin.yaml"),
            PLUGIN,
        ),
        (home.data.join("plugins.lock.json"), lock.as_str()),
        (
            home.data.join("work/connectors.yaml"),
            "connectors: [{kind: github, token: 'env:CB_SYNTH_REVIEW'}]\n",
        ),
        (home.data.join("sources.yaml"), sources.as_str()),
        (inbox, r#"{"ok": true, "messages": []}"#),
        (
            replies.join("api.github.com/graphql.json"),
            &reply.to_string(),
        ),
    ] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    with_env(&mut home, "CB_SYNTH_REVIEW", "synthetic");
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        &replies.display().to_string(),
    );
    home
}

fn native(home: &Home, args: &[&str]) -> Observed {
    // `observe` puts the home of the setup back first, without the files of `home`.
    let got = observe_current(home, args, &Side::Native);
    assert_eq!(got.code, Some(0), "{args:?}: {}", got.stdout);
    got
}

#[test]
fn every_waiting_review_has_a_state_and_the_rest_are_counted() {
    let reviewed = |oid: &str| json!({"state": "COMMENTED", "commit": {"oid": oid}});
    let reply = answer(vec![
        pr(1, json!({})),
        pr(2, json!({"viewerLatestReview": reviewed("old")})),
        pr(3, json!({"updatedAt": "2026-09-01T09:00:00Z"})),
        pr(4, json!({"headRefOid": null})),
        pr(5, json!({"viewerLatestReview": reviewed("new")})),
        pr(6, json!({"isDraft": true})),
        pr(
            7,
            json!({"author": {"login": "renovate", "__typename": "Bot"}}),
        ),
        pr(
            8,
            json!({"reviewRequests": {"nodes": [
            {"requestedReviewer": {"slug": "data", "organization": {"login": "example-shop"}}}]}}),
        ),
        pr(
            9,
            json!({"files": {"pageInfo": {"hasNextPage": false},
            "nodes": [{"path": "data/load.py"}]}}),
        ),
        pr(
            10,
            json!({"viewerLatestReview": reviewed("new"),
            "reviewRequests": {"nodes": [{"requestedReviewer": {"login": "owner"}}]}}),
        ),
    ]);
    let home = home("reviews-states", &reply);
    let out = native(&home, &["work", "review-ask", "waiting"]).stdout;
    for (number, state) in [
        (1, "never reviewed"),
        (2, "new commits since your review"),
        (3, "stale"),
        (4, "could not read"),
        (10, "asked again"),
    ] {
        let line = out
            .lines()
            .find(|line| line.ends_with(&format!("/pull/{number}")))
            .unwrap_or_else(|| panic!("no line for {number}: {out}"));
        assert!(line.starts_with(state), "{line}");
    }
    for number in 5..=9 {
        assert!(!out.contains(&format!("/pull/{number}")), "{out}");
    }
    assert!(
        out.contains("left out: 1 draft, 1 from a bot, 1 outside your scope, 1 outside your teams"),
        "{out}"
    );
    assert!(out.contains("1 reviewed, no new commits"), "{out}");
}

#[test]
fn drafts_and_quiet_repositories_need_your_name() {
    let named = json!({"nodes": [{"requestedReviewer": {"login": "owner"}}]});
    let tools = json!({"nameWithOwner": "Example-Shop/Tools"});
    let reply = answer(vec![
        pr(1, json!({"isDraft": true})),
        pr(2, json!({"isDraft": true, "reviewRequests": named.clone()})),
        pr(3, json!({"repository": tools.clone()})),
        pr(4, json!({"repository": tools, "reviewRequests": named})),
    ]);
    let home = home("reviews-by-name", &reply);
    let settings = format!("{SETTINGS}review_skip_unless_asked: [example-shop/tools]\n");
    fs::write(home.data.join("settings.yaml"), settings).unwrap();
    let out = native(&home, &["work", "review-ask", "waiting"]).stdout;
    for (number, listed) in [(1, false), (2, true), (3, false), (4, true)] {
        let found = out.contains(&format!("/pull/{number}"));
        assert_eq!(found, listed, "pull {number}: {out}");
    }
    assert!(
        out.contains("left out: 1 draft, 1 repository skipped unless asked"),
        "{out}"
    );
    assert!(!out.contains("scope not set"), "{out}");
}

#[test]
fn an_empty_scope_is_said_once() {
    let home = home("reviews-no-scope", &answer(vec![pr(1, json!({}))]));
    let settings = SETTINGS.replace("review_scope: ['web/**']\n", "");
    fs::write(home.data.join("settings.yaml"), settings).unwrap();
    let out = native(&home, &["work", "review-ask", "waiting"]).stdout;
    assert_eq!(out.matches("scope not set").count(), 1, "{out}");
    assert!(out.contains("/pull/1"), "{out}");
}

#[test]
fn a_read_that_fails_is_shown() {
    let home = home("reviews-failed", &json!({"__status": 502}));
    let out = native(&home, &["work", "review-ask", "waiting"]).stdout;
    assert!(
        out.starts_with("could not read") && out.contains("GitHub: the read failed"),
        "{out}"
    );
    assert!(!out.contains("no review waits"), "{out}");
}

#[test]
fn the_live_cycle_keeps_one_session_and_leaves_drafts_out() {
    let reply = json!({"data": {"viewer": {"login": "owner"},
        "requested": {"pageInfo": {"hasNextPage": false}, "nodes": [
            pr(1, json!({})), pr(2, json!({"isDraft": true}))]},
        "involved": {"pageInfo": {"hasNextPage": false}, "nodes": []},
        "reviewed": {"pageInfo": {"hasNextPage": false}, "nodes": []},
        "p0": {"pullRequest": pr(1, json!({"state": "OPEN"}))},
        "p1": {"pullRequest": pr(2, json!({"state": "OPEN", "isDraft": true}))}}});
    let home = home("reviews-cycle", &reply);
    start(&home);
    let out = cycle(&home, &[1, 2]);
    assert!(
        out.contains("1 review session for every review that waits"),
        "{out}"
    );
    assert!(!out.contains("new review session(s)"), "{out}");
    assert!(out.contains(" 1 review note(s) saved"), "{out}");
}

#[test]
fn only_a_waiting_link_gets_notes() {
    let open = |number: u64, change: Value| {
        let mut change = change;
        change["state"] = json!("OPEN");
        json!({"pullRequest": pr(number, change)})
    };
    let mut reply = answer(vec![pr(1, json!({}))]);
    let data = &mut reply["data"];
    data["p0"] = open(1, json!({}));
    data["p1"] = open(2, json!({"isDraft": true}));
    data["p2"] = json!({"pullRequest": pr(3, json!({"state": "MERGED"}))});
    data["p3"] = open(4, json!({"updatedAt": "2026-09-01T09:00:00Z"}));
    data["p4"] = open(
        5,
        json!({"viewerLatestReview": {"state": "COMMENTED", "commit": {"oid": "new"}}}),
    );
    data["p5"] = json!({"pullRequest": null});
    let home = home("reviews-excluded", &reply);
    start(&home);
    let out = cycle(&home, &[1, 2, 3, 4, 5, 6]);
    for (number, action) in [
        (1, "review queued for the review session"),
        (2, "review left out: draft"),
        (3, "review left out: closed or merged"),
        (4, "review left out: stale"),
        (5, "review left out: already reviewed"),
        (6, "review not checked"),
    ] {
        let line = out
            .lines()
            .find(|line| line.ends_with(&format!("/pull/{number})")))
            .unwrap_or_else(|| panic!("no line for {number}: {out}"));
        assert!(line.contains(action), "{line}");
        assert_eq!(line.contains("review notes"), number == 1, "{line}");
    }
    assert!(out.contains(" 1 review note(s) saved"), "{out}");
}

#[test]
fn the_list_keeps_a_request_that_only_the_chat_holds() {
    let mut reply = answer(Vec::new());
    reply["data"]["p0"] = json!({"pullRequest": pr(1, json!({"state": "OPEN",
        "reviewRequests": {"nodes": []}}))});
    let home = home("reviews-chat-only", &reply);
    start(&home);
    let out = cycle(&home, &[1]);
    assert!(out.contains("review session opened"), "{out}");
    let list = native(&home, &["work", "review-ask", "waiting"]).stdout;
    assert!(
        list.lines()
            .any(|line| line.starts_with("never reviewed") && line.ends_with("/pull/1")),
        "{list}"
    );
    // The same day keeps its one session.
    let again = cycle(&home, &[1]);
    assert!(!again.contains("review session opened"), "{again}");
}

#[test]
fn a_queued_ask_gets_a_status_reaction_and_a_draft_does_not() {
    let open = |number: u64, draft: bool| {
        let change = json!({"state": "OPEN", "isDraft": draft});
        json!({"pullRequest": pr(number, change)})
    };
    let mut reply = answer(vec![pr(1, json!({}))]);
    reply["data"]["p0"] = open(1, false);
    reply["data"]["p1"] = open(2, true);
    let home = home("reviews-reactions", &reply);
    let settings = format!("{SETTINGS}review_status_reactions: 'on'\n");
    fs::write(home.data.join("settings.yaml"), settings).unwrap();
    start(&home);
    cycle(&home, &[1, 2]);
    let sealed = fs::read(home.data.join("work/live/reactions.json")).unwrap();
    let key = fs::read_to_string(&home.key).unwrap();
    let plain = careerbrew_vault::open(Some(key.trim()), &sealed).unwrap();
    let kept = String::from_utf8(plain).unwrap();
    assert!(kept.contains("/pull/1"), "{kept}");
    assert!(!kept.contains("/pull/2"), "{kept}");
}

#[test]
fn a_saved_reply_that_names_its_link_permalink_gets_a_status_reaction() {
    let mut reply = answer(vec![pr(1, json!({}))]);
    reply["data"]["p0"] = json!({"pullRequest": pr(1, json!({"state": "OPEN"}))});
    let home = home("reviews-permalink", &reply);
    let settings = format!("{SETTINGS}review_status_reactions: 'on'\n");
    fs::write(home.data.join("settings.yaml"), settings).unwrap();
    start(&home);
    let thread = "?thread_ts=1792937000.000100&cid=C1";
    cycle_with(&home, &[1], "permalink", thread);
    let sealed = fs::read(home.data.join("work/live/reactions.json")).unwrap();
    let key = fs::read_to_string(&home.key).unwrap();
    let plain = careerbrew_vault::open(Some(key.trim()), &sealed).unwrap();
    let kept = String::from_utf8(plain).unwrap();
    // The reaction goes to the message and the thread that the link names.
    assert!(kept.contains("/pull/1"), "{kept}");
    assert!(kept.contains("1792937000.000100"), "{kept}");
}

fn start(home: &Home) {
    let sources = home.data.join("sources.yaml").display().to_string();
    native(home, &["work", "live", "start", "--sources", &sources]);
}

/// One live cycle whose chat holds a new review ask for each number.
fn cycle(home: &Home, numbers: &[u64]) -> String {
    cycle_with(home, numbers, "url", "")
}

/// The same cycle; the chat holds each link under `link_name`, ending in `query`.
fn cycle_with(home: &Home, numbers: &[u64], link_name: &str, query: &str) -> String {
    static SENT: AtomicU64 = AtomicU64::new(0);
    let asks: Vec<Value> = numbers
        .iter()
        .map(|number| {
            let sent = SENT.fetch_add(1, Ordering::Relaxed);
            json!({"ts": format!("1792937999.{sent:06}"),
                "text": format!("@owner can you review {SHOP}/{number}"),
                link_name: format!("https://chat.example.com/archives/C1/p1792937999{sent:06}{query}"),
                "actor": "other", "kind": "mention", "to_me": true,
                "channel": "team-alpha", "thread": format!("chat:r{sent}"), "from": "Bo Chen"})
        })
        .collect();
    let inbox = home.data.join("inbox/chat.json");
    let messages = json!({"ok": true, "messages": asks});
    fs::write(&inbox, messages.to_string()).unwrap();
    let file = fs::File::options().write(true).open(&inbox).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(PULLED))
        .unwrap();
    native(home, &["work", "live", "cycle"]).stdout
}
