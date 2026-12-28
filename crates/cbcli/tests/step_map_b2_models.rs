//! Model redirects with disposable local HTTP and HTTPS endpoints.
use std::path::Path;
use std::process::Command;

use careerbrew_voice::http::{Fixture, Reply};
use careerbrew_voice::models::{HttpTransport, Transport, TransportError};
use serde_json::json;

fn redirect(location: &str) -> Reply {
    Reply::Raw(
        format!("HTTP/1.0 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n")
            .into_bytes(),
    )
}

fn ok() -> Reply {
    Reply::Json(
        200,
        br#"{"choices":[{"message":{"content":"ok"}}]}"#.to_vec(),
    )
}

fn certificates(dir: &Path) {
    let openssl = |args: &[&str]| {
        let ran = Command::new("openssl")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
    };
    std::fs::write(
        dir.join("ca.cnf"),
        "[req]\ndistinguished_name=name\n[name]\n[ca]\nbasicConstraints=critical,CA:TRUE\n",
    )
    .unwrap();
    openssl(&[
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-days",
        "2",
        "-subj",
        "/CN=Fixture CA",
        "-config",
        "ca.cnf",
        "-extensions",
        "ca",
        "-keyout",
        "ca.key",
        "-out",
        "ca.pem",
    ]);
    openssl(&[
        "req",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-subj",
        "/CN=localhost",
        "-keyout",
        "leaf.key",
        "-out",
        "leaf.csr",
    ]);
    std::fs::write(
        dir.join("leaf.ext"),
        "subjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\n",
    )
    .unwrap();
    openssl(&[
        "x509",
        "-req",
        "-in",
        "leaf.csr",
        "-CA",
        "ca.pem",
        "-CAkey",
        "ca.key",
        "-CAcreateserial",
        "-days",
        "2",
        "-extfile",
        "leaf.ext",
        "-out",
        "leaf.pem",
    ]);
}

#[test]
fn model_calls_recheck_the_policy_on_every_hop() {
    // This binary has one test. Its fixture environment lasts for this process.
    let home = tempfile::tempdir().unwrap();
    let role = home.path().join("machine.yaml");
    std::fs::write(&role, "role: personal\n").unwrap();
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(home.path()),
    );
    std::env::set_var("CAREERBREW_MAP_TEST_MODEL_KEY", "fixture");
    certificates(home.path());
    std::env::set_var("SSL_CERT_FILE", home.path().join("ca.pem"));

    let other = Fixture::start(vec![ok()]).unwrap();
    let http = Fixture::start(vec![
        redirect("/end"),
        ok(),
        redirect(&other.url()),
        redirect("/other"),
        redirect(&other.url()),
        redirect("http://model.example.invalid/end"),
        redirect("/next"),
        redirect("http://model.example.invalid/end"),
    ])
    .unwrap();
    let https = Fixture::start_tls(
        vec![redirect("/end"), ok(), redirect(&other.url())],
        &home.path().join("leaf.pem"),
        &home.path().join("leaf.key"),
    )
    .unwrap();
    std::env::set_var(
        "CAREERBREW_MODEL_SERVERS",
        format!(
            "127.0.0.1:{},127.0.0.1:{},127.0.0.1:{}",
            http.port, https.port, other.port,
        ),
    );

    let mut transport = HttpTransport;
    let keyed = json!({"_api_key_env": "CAREERBREW_MAP_TEST_MODEL_KEY"});
    let unkeyed = json!({});
    for base in [http.url(), https.url()] {
        assert_eq!(
            transport.call(&keyed, &format!("{base}/same")).unwrap(),
            "ok"
        );
    }
    let refuse = |transport: &mut HttpTransport, payload: &serde_json::Value, url: &str, words| {
        let error = transport.call(payload, url).unwrap_err();
        assert!(
            matches!(error, TransportError::Url { ref reason, .. } if reason.contains(words)),
            "{error:?}"
        );
    };
    for path in ["direct", "chain"] {
        refuse(
            &mut transport,
            &keyed,
            &format!("{}/{path}", http.url()),
            "carries a token",
        );
    }
    refuse(
        &mut transport,
        &unkeyed,
        &format!("{}/downgrade", https.url()),
        "HTTPS to plain HTTP",
    );
    std::fs::write(&role, "role: corporate\n").unwrap();
    for path in ["direct", "chain"] {
        refuse(
            &mut transport,
            &unkeyed,
            &format!("{}/{path}", http.url()),
            "must stay on this machine",
        );
    }

    let seen = http.seen();
    let paths: Vec<_> = seen.iter().map(|request| request.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "/v1/same",
            "/end",
            "/v1/direct",
            "/v1/chain",
            "/other",
            "/v1/direct",
            "/v1/chain",
            "/next"
        ]
    );
    assert!(seen[..5]
        .iter()
        .all(|request| request.authorization.as_deref() == Some("Bearer fixture")));
    assert_eq!(
        https.seen()[1].authorization.as_deref(),
        Some("Bearer fixture")
    );
    assert!(other.seen().is_empty());
}
