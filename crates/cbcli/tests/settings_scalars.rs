//! Frozen PyYAML answers for settings with one string or a list of strings.
use careerbrew_cli::pyyaml::safe_dump;
use careerbrew_vault::canon::Canon;

#[test]
fn settings_strings_match_pyyaml() {
    let cases: Vec<[String; 3]> =
        serde_json::from_str(include_str!("common/settings_scalars.json")).unwrap();
    assert_eq!(cases.len(), 200);
    let mut misses = Vec::new();
    for [text, list, scalar] in cases {
        let value = Canon::Str(text.clone());
        let dump = |key: &str, v| safe_dump(&Canon::Map(vec![(Canon::Str(key.into()), v)]));
        if dump("backup_targets", Canon::List(vec![value.clone()])).as_ref() != Some(&list)
            || dump("setting", value).as_ref() != Some(&scalar)
        {
            misses.push(text);
        }
    }
    assert!(
        misses.is_empty(),
        "{} strings differ: {misses:?}",
        misses.len()
    );
}
