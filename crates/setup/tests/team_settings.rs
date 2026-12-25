//! Plugin manifest acceptance for the optional team settings file.
use careerbrew_setup::plugins::{manifest_facts, validate_manifest_data};
use serde_json::json;

#[test]
fn team_file_must_be_an_owned_mapping_of_teams_to_settings() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("source");
    std::fs::create_dir(&root).unwrap();
    let validate = |rel: &str| {
        let data = json!({"name": "example-plugin", "version": "1", "team_settings": rel});
        let facts = manifest_facts(&data, &root).unwrap();
        validate_manifest_data(&data, &facts, "1", &|_, _| None).is_ok()
    };
    let file = root.join("teams.yaml");
    std::fs::write(&file, "team-a: {work_start: '08:30'}\nteam-b: {}").unwrap();
    assert!(validate("teams.yaml"));
    std::fs::copy(&file, temp.path().join("outside.yaml")).unwrap();
    for rel in [
        "../outside.yaml",
        "missing.yaml",
        ".",
        file.to_str().unwrap(),
    ] {
        assert!(!validate(rel));
    }
    for rel in [json!(null), json!([]), json!("")] {
        let data = json!({"name": "example-plugin", "version": "1", "team_settings": rel});
        let facts = manifest_facts(&data, &root).unwrap();
        assert!(validate_manifest_data(&data, &facts, "1", &|_, _| None).is_err());
    }
    for body in [
        "null",
        "[team-a]",
        "team-a: 3",
        "1: {}",
        "team-a: {1: true}",
        "team-a: [",
    ] {
        std::fs::write(&file, body).unwrap();
        assert!(!validate("teams.yaml"));
    }
}
