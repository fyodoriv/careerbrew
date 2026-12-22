//! The live feed redacts every private term Python would (#1290).
use std::fs;

#[test]
fn a_map_shaped_sensitive_value_gives_its_keys_as_terms() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // One test in this binary, so no other thread reads the environment.
    std::env::set_var("CAREERBREW_HOME", root);
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("absent"));
    std::env::set_var("CAREERBREW_ENCRYPT", "off");
    fs::write(
        root.join("profile.yaml"),
        "sensitive:\n  Quillfeather: a made-up client\n  Brindlemoss: null\n",
    )
    .unwrap();

    let shown = careerbrew_live::redact(root, "call Quillfeather about Brindlemoss").unwrap();

    assert!(!shown.contains("Quillfeather"), "{shown}");
    assert!(!shown.contains("Brindlemoss"), "{shown}");
}
