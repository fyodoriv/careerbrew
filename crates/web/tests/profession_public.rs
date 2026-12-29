//! Native public-read parity with a synthetic posting reader and recorded public facts.
use careerbrew_vault::transfer::Context;
use careerbrew_web::{
    http::Request,
    server::{Outcome, State},
};
use serde_json::Value;
use std::{fs, os::unix::fs::PermissionsExt, path::Path};

fn write(root: &Path, rel: &str, value: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, value).unwrap();
}

#[test]
fn the_public_report_matches_python_and_keeps_the_posting_reader_isolated() {
    let path = std::env::var_os("PATH").unwrap();
    for fixture in [
        include_str!("fixtures/profession-public.json"),
        include_str!("fixtures/profession-public-populated.json"),
    ] {
        // Intentional difference from Python: identify the fallback on both surfaces.
        let expected = serde_json::from_str(&fixture.replace("Company job boards",
            "You follow no boards. The example list (portals.example.yml) has 1 board, so counts are a lower bound.")).unwrap();
        compare_public_report(&expected, &path);
    }
}

fn compare_public_report(expected: &Value, path: &std::ffi::OsStr) {
    let top = tempfile::tempdir().unwrap();
    let data = top.path().join("data");
    let home = top.path().join("home");
    let checkout = top.path().join("checkout");
    let tools = top.path().join("bin");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    fs::create_dir_all(&home).unwrap();
    for (name, content) in expected["files"].as_object().unwrap() {
        write(&data, name, content.as_str().unwrap());
    }
    write(
        &checkout,
        "templates/portals.example.yml",
        "tracked_companies:\n- {name: Sample board, provider: sample}\n",
    );
    write(&tools, "node", expected["script"].as_str().unwrap());
    fs::set_permissions(tools.join("node"), fs::Permissions::from_mode(0o700)).unwrap();
    write(&tools, "postings.json", &expected["postings"].to_string());
    std::env::set_var(
        "PATH",
        std::env::join_paths(std::iter::once(tools.clone()).chain(std::env::split_paths(path)))
            .unwrap(),
    );
    std::env::set_var("HOME", home);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&data),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", top.path().join("key"));
    std::env::set_var("CAREERBREW_CAREER_OPS_DIR", &checkout);
    let owner_ops = top.path().join("owner-ops-root");
    fs::create_dir(&owner_ops).unwrap();
    std::env::set_var("CAREER_OPS_ROOT", owner_ops.canonicalize().unwrap());
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", repo.join("tests/fixtures/http"));
    std::env::set_var("CAREERBREW_NATIVE_REPO", &repo);
    std::env::set_var("CAREERBREW_NOW", "2026-12-21T10:00");
    std::env::set_var("SYNTHETIC_OWNER_MARKER", "synthetic-environment");
    std::env::set_var("TZ", "America/Toronto");
    std::env::set_var("DO_NOT_TRACK", "1");
    let context = Context::from_env().unwrap();
    let state = State::new(
        context,
        4173,
        Some("synthetic".into()),
        repo.join("web/dist"),
    );
    let words = expected["input"].to_string();
    let req = Request {
        method: "POST".into(),
        target: "/api/jobs/profession".into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
            ("Content-Length".into(), words.len().to_string()),
        ],
        http09: false,
    };
    let Outcome::Answer(missing) = state.handle(&req, words.as_bytes()) else {
        panic!("a missing posting reader handed over");
    };
    assert_eq!(missing.status, 400);
    let reply: Value = serde_json::from_slice(&missing.body).unwrap();
    assert_eq!(
        reply["error"],
        "career-ops is not installed; run `careerbrew ops install`"
    );
    assert!(!tools.join("request.json").exists());
    write(&checkout, "package.json", "{}\n");
    for attempt in 0..2 {
        let Outcome::Answer(answer) = state.handle(&req, words.as_bytes()) else {
            panic!("the public read handed over on attempt {attempt}");
        };
        assert_eq!(
            answer.status,
            200,
            "attempt {attempt}: {}",
            String::from_utf8_lossy(&answer.body)
        );
        assert_eq!(
            String::from_utf8_lossy(&answer.body),
            expected["answer"].as_str().unwrap()
        );
    }
    let request: Value =
        serde_json::from_slice(&fs::read(tools.join("request.json")).unwrap()).unwrap();
    assert_eq!(request, expected["request"]);
    let report: Value =
        serde_json::from_slice(&fs::read(data.join(expected["path"].as_str().unwrap())).unwrap())
            .unwrap();
    assert_eq!(report, expected["report"]);
    assert_eq!(fs::read_dir(data.join("cache")).unwrap().count(), 3);
}
