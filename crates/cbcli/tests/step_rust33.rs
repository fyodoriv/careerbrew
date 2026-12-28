//! `work review-ask waiting` (issues #142, #171) and the live cycle's one review session.
//! These live only in Rust, so the cases check the native output against
//! synthetic GitHub answers.
//! Route keys: "work.review-ask".
mod common;
use common::{observe_current, prepare_setup, strict, with_env, Home, Observed, Setup, Side};
use serde_json::{json, Value};
use std::fs;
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
    ]);
    let home = home("reviews-states", &reply);
    let out = native(&home, &["work", "review-ask", "waiting"]).stdout;
    for (number, state) in [
        (1, "never reviewed"),
        (2, "new commits since your review"),
        (3, "stale"),
        (4, "could not read"),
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
    let sources = home.data.join("sources.yaml").display().to_string();
    let ask = |number: u64| {
        json!({"ts": format!("1792937999.00000{number}"),
            "text": format!("@owner can you review {SHOP}/{number}"),
            "actor": "other", "kind": "mention", "to_me": true,
            "channel": "team-alpha", "thread": format!("chat:r{number}"), "from": "Bo Chen"})
    };
    native(&home, &["work", "live", "start", "--sources", &sources]);
    let messages = json!({"ok": true, "messages": [ask(1), ask(2)]});
    let inbox = home.data.join("inbox/chat.json");
    fs::write(&inbox, messages.to_string()).unwrap();
    let file = fs::File::options().write(true).open(&inbox).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(PULLED))
        .unwrap();
    let out = native(&home, &["work", "live", "cycle"]).stdout;
    assert!(
        out.contains("1 review session for every review that waits"),
        "{out}"
    );
    assert!(!out.contains("new review session(s)"), "{out}");
    assert!(out.contains(" 1 review note(s) saved"), "{out}");
}
