//! The installed plugin reader fails closed on a damaged lock.
use careerbrew_setup::plugins::installed_in;
use careerbrew_vault::transfer::Context;

#[test]
fn installed_plugins_reject_a_damaged_lock() {
    let temp = tempfile::tempdir().unwrap();
    std::env::set_var("CAREERBREW_HOME", temp.path());
    let ctx = Context::from_env().unwrap();
    std::fs::write(ctx.root.join(".plaintext"), "").unwrap();
    let lock = ctx.root.join("plugins.lock.json");
    assert!(installed_in(&ctx, true).unwrap().is_empty());
    std::fs::write(&lock, r#"{"plugins": {}}"#).unwrap();
    assert!(installed_in(&ctx, true).unwrap().is_empty());

    let mut accepted = Vec::new();
    for text in [
        "{}",
        r#"{"plugins": null}"#,
        r#"{"plugins": []}"#,
        r#"{"plugins": {"x": 5}}"#,
    ] {
        std::fs::write(&lock, text).unwrap();
        for check in [true, false] {
            if installed_in(&ctx, check).is_ok() {
                accepted.push((text, check));
            }
        }
    }
    assert!(accepted.is_empty(), "accepted damaged locks: {accepted:?}");
}
