//! Fixed directory errors, routing and draft checks for synthetic channels.
use super::{access, draft_judge, load, Out, Rules};
use serde_json::{json, Value};
use std::fs;

fn channel() -> Value {
    json!({"id":"C1","owns":["vpn"],"members":["U1"]})
}

#[test]
fn directory_errors_never_reveal_the_bad_value() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("directory.json");
    let draft = tmp.path().join("draft.txt");
    fs::write(&draft, "vpn please").unwrap();
    let file = path.to_str().unwrap();
    let registry = crate::registry::Registry::load().unwrap();
    let args = crate::args::parse(
        &registry,
        "draft.judge",
        &[
            "--draft".into(),
            draft.to_str().unwrap().into(),
            "--channel".into(),
            "C1".into(),
            "--directory".into(),
            file.into(),
        ],
    )
    .unwrap();
    let rules = Rules::python();
    let canary = format!("synthetic-{}", std::process::id());
    let channels = |rows: Value| json!({"channels":rows,"threads":[{"channel":"C1","url":"https://chat.example.com/C1/p1","text":"need vpn"}]});
    let threads = |rows: Value| json!({"channels":[channel()],"threads":rows});
    let replace = |key: &str, value: Value| {
        let mut row = channel();
        row[key] = value;
        row
    };
    let owns = "directory channel 0: owns is not a list of strings";
    let members = "directory channel 0: members is not a list of strings";
    let cases = [
        (
            json!({"channels":canary,"threads":[]}),
            "directory: channels is not a list",
        ),
        (threads(Value::Null), "directory: threads is not a list"),
        (threads(json!(canary)), "directory: threads is not a list"),
        (
            channels(json!([canary])),
            "directory channel 0: not an object",
        ),
        (
            channels(json!([{"owns":[canary]}])),
            "directory channel 0: missing id",
        ),
        (channels(json!([replace("owns", json!(canary))])), owns),
        (channels(json!([replace("owns", json!([1]))])), owns),
        (
            channels(json!([replace("members", json!(canary))])),
            members,
        ),
        (
            channels(json!([replace("members", json!([null]))])),
            members,
        ),
        (
            channels(json!([channel(), replace("owns", json!([canary]))])),
            "directory channel 1: duplicate id",
        ),
        (
            threads(json!([canary])),
            "directory thread 0: not an object",
        ),
    ];
    for (input, message) in cases {
        fs::write(&path, input.to_string()).unwrap();
        assert_eq!(load(file).unwrap().unwrap_err(), message);
        let dir = Out::from_value(&input);
        for error in [
            access::validate_directory(&dir).unwrap_err(),
            access::route(&rules, "blocked: missing vpn permission", &dir, "").unwrap_err(),
            access::judge(&rules, "vpn please", "C1", &dir, false).unwrap_err(),
        ] {
            assert_eq!(error.class, "AccessError");
            assert_eq!(error.message, message);
            assert!(!error.message.contains(&canary));
        }
        let result = draft_judge(&args).unwrap();
        assert_eq!(result.code, 2);
        assert_eq!(result.stdout, format!("error: {message} (breaks US-98)\n"));
        assert!(result.stderr.is_empty());
    }
    let error = access::validate_directory(&Out::from_value(&json!([canary]))).unwrap_err();
    assert_eq!(error.class, "AccessError");
    assert_eq!(error.message, "directory: not an object");
}

fn check_fields(route: &Out, fields: &[(&str, &str)]) {
    for &(name, expected) in fields {
        assert_eq!(
            access::get(route, name),
            Some(&Out::Str(expected.into())),
            "{name}"
        );
    }
}

#[test]
fn absent_threads_default_to_empty_and_an_open_thread_is_reused() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("directory.json");
    fs::write(&path, json!({"channels":[channel()]}).to_string()).unwrap();
    assert_eq!(
        load(path.to_str().unwrap()).unwrap().unwrap(),
        Out::from_value(&json!({"channels":[channel()],"threads":[]}))
    );
    let rules = Rules::python();
    let url = "https://chat.example.com/C1/p1";
    let dir = Out::from_value(
        &json!({"channels":[channel()],"threads":[{"channel":"C1","url":url,"text":"need vpn"}]}),
    );
    let ask = "blocked: missing vpn permission";
    let answer = access::route(&rules, ask, &dir, "U1").unwrap();
    let Out::Dict(ref items) = answer else {
        panic!("expected route fields")
    };
    assert_eq!(items.len(), 6);
    check_fields(
        &answer,
        &[
            ("channel", "C1"),
            ("topic", "vpn"),
            ("action", "link"),
            ("thread", url),
            (
                "reason",
                "an open thread already asks this: link it, never open a second one",
            ),
            ("tag", "in thread"),
        ],
    );
    assert!(access::judge(&rules, "vpn please", "C1", &dir, false)
        .unwrap()
        .is_empty());
    let minimal = Out::from_value(&json!({"channels":[{"id":"C2"}]}));
    access::validate_directory(&minimal).unwrap();
    check_fields(
        &access::route(&rules, ask, &minimal, "").unwrap(),
        &[("action", "unknown")],
    );
}

#[test]
fn routing_and_draft_checks_respect_ownership_membership_and_open_threads() {
    let url = "https://chat.example.com/C1/p1";
    let dir = Out::from_value(&json!({"channels":[
        {"id":"C1","owns":["vpn","sso group"],"members":["U1","U2"]},
        {"id":"C2","owns":["github org"],"members":["U3"]}],
        "threads":[{"channel":"C1","url":url,"text":"Need the sso group for the data team"}]}));
    let rules = Rules::python();
    let route = |text, member| access::route(&rules, text, &dir, member).unwrap();
    let judge = |text, channel, new| access::judge(&rules, text, channel, &dir, new).unwrap();
    check_fields(
        &route(
            "Bo is blocked: missing the sso group, permission denied on the dashboard",
            "U2",
        ),
        &[
            ("action", "link"),
            ("channel", "C1"),
            ("thread", url),
            ("tag", "in thread"),
        ],
    );
    assert_eq!(
        judge("Same here for <@U2>: we need the sso group too", "C1", true),
        [format!("duplicates the open thread {url}: link it instead")]
    );
    check_fields(
        &route(
            "Request: I need access to the github org, permission denied",
            "U1",
        ),
        &[
            ("action", "open"),
            ("channel", "C2"),
            ("tag", "link from the original thread"),
        ],
    );
    assert!(judge("Could someone grant the github org to me?", "C2", true).is_empty());
    assert_eq!(
        judge(
            "<@U3> can you approve the vpn request? cc @carol",
            "C1",
            false
        ),
        [
            "mentions U3, who is not a member of C1",
            "mentions carol, who is not a member of C1"
        ]
    );
    assert_eq!(
        judge("Please add me to the github org", "C1", false),
        ["channel C1 does not own the draft's topic"]
    );
    assert_eq!(
        judge("vpn please", "C9", false),
        ["channel C9 is not in the directory"]
    );
    check_fields(&route("Lunch at noon?", ""), &[("action", "none")]);
    check_fields(
        &route("Missing permission for the payroll tool", ""),
        &[("action", "unknown")],
    );
}
