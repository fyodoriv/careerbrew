//! A request the native server cannot read gets a repair in the usual JSON.
use careerbrew_vault::transfer::Context;
use careerbrew_web::server::{bind, serve_one, State, NO_PYTHON};
use std::io::{Read, Write};
use std::net::TcpStream;

#[test]
fn unreadable_settings_get_a_repair_without_an_interpreter() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    std::env::set_var("HOME", root);
    std::env::set_var("CAREERBREW_HOME", root);
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("key"));
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::fs::write(root.join("settings.yaml"), "broken: [").unwrap();
    let listener = bind(0).unwrap();
    let address = listener.local_addr().unwrap();
    let state = State::new(
        Context::from_env().unwrap(),
        address.port(),
        Some("synthetic".into()),
        root.join("dist"),
    );
    let mut client = TcpStream::connect(address).unwrap();
    write!(
        client,
        "GET /api/config HTTP/1.0\r\nHost: {address}\r\nX-Careerbrew-Token: synthetic\r\n\r\n"
    )
    .unwrap();
    serve_one(&state, listener.accept().unwrap().0);
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    let (header, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(header.contains("502"), "{response}");
    let json: serde_json::Value = serde_json::from_str(body).unwrap();
    let message = json["error"].as_str().unwrap();
    assert!(message.starts_with(NO_PYTHON), "{message}");
    assert!(
        message.contains("careerbrew data edit settings.yaml"),
        "{message}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("settings.yaml")).unwrap(),
        "broken: ["
    );
}
