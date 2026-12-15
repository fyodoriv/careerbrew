//! This test process owns one synthetic vault.
use careerbrew_tutor::cards;
use std::fs;

#[test]
fn deck_order_keeps_the_first_position_and_latest_value() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::env::set_var("CAREERBREW_HOME", root);
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("synthetic.key"));
    let decks = root.join("tutor/decks");
    let public = root.join("public");
    fs::create_dir_all(&decks).unwrap();
    fs::create_dir(&public).unwrap();
    fs::write(
        decks.join("mine.yaml"),
        "cards:\n- {id: zeta, question: First}\n- {id: alpha, question: Second}\n",
    )
    .unwrap();
    fs::write(
        decks.join("notion.yaml"),
        "cards:\n- {id: zeta, question: Updated}\n",
    )
    .unwrap();
    fs::write(public.join("examples.yaml"), "cards:\n- {id: duplicate, question: Updated}\n- {id: west, question: West}\n- {id: east, question: East}\n").unwrap();
    let ordered = cards::ordered_cards(root, &public).unwrap();
    assert_eq!(
        ordered
            .iter()
            .map(|card| card["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["zeta", "alpha", "west", "east"]
    );
    assert_eq!(ordered[0]["deck"], "notion");
    assert_eq!(ordered[0]["question"], "Updated");
}
