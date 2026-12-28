//! The meeting deck template has each part issue 13 asks for, and the check
//! names a part that is gone.

use careerbrew_reports::deck::problems;

const TEMPLATE: &str = include_str!("../../../skills/careerbrew-meeting-deck/references/deck.html");

#[test]
fn the_template_has_every_part() {
    assert_eq!(problems(TEMPLATE), Vec::<String>::new());
}

#[test]
fn each_lost_part_is_named() {
    for (from, to, want) in [
        ("aspect-ratio: 16 / 9", "aspect-ratio: auto", "page: needs 16:9 slides"),
        ("prefers-reduced-motion", "screen", "page: needs reduced-motion support"),
        ("id=\"exit\"", "id=\"leave\"", "page: needs an Exit button"),
        ("\"Escape\"", "\"q\"", "page: needs the Esc key"),
        ("<style>", "<link rel=\"stylesheet\" href=\"a.css\"><style>", "page: loads a second file (<link )"),
        ("href=\"#s3\"", "href=\"#none\"", "slide 3: needs a table-of-contents link to its id"),
        (
            "id=\"s3\"",
            "id=\"s2\"",
            "slide 3: has the same id as a slide before it",
        ),
        (
            "<h2>2 teams hold up 19 of our days.</h2>",
            "<h2>Dependencies</h2>",
            "slide 11: needs an action title: one sentence with its numbers, ending with a full stop",
        ),
        ("<span>12 / 12</span>", "<span>11 / 12</span>", "slide 12: needs its place \"n / N\" in the footer"),
        (
            "<span>Draft for review · 2030-04-01</span><span>2 / 12</span>",
            "<span>2 / 12</span>",
            "slide 2: needs a footer \"Draft for review · YYYY-MM-DD\"",
        ),
        (
            "2030-04-01</span><span>3 / 12</span>",
            "2030-03-01</span><span>3 / 12</span>",
            "slide 3: has a different data date from the slides before it",
        ),
        (
            "<h3>Open items for you</h3>",
            "<h3>Later</h3>",
            "review panel: needs \"Open items for you\" with at least one line (say when there is none)",
        ),
    ] {
        assert!(TEMPLATE.contains(from), "{from}");
        let found = problems(&TEMPLATE.replacen(from, to, 1));
        assert_eq!(found, [want], "{from}");
    }
}

#[test]
fn a_slide_without_notes_or_eyebrow_is_named() {
    let bare = TEMPLATE
        .replacen("<aside class=\"notes\">", "<aside>", 2)
        .replacen(
            "<p class=\"eyebrow\">Planning review · Sample Team</p>\n    <h2>",
            "<h2>",
            1,
        );
    assert_eq!(
        problems(&bare),
        [
            "slide 1: needs a speaker notes block",
            "slide 2: needs a speaker notes block",
            "slide 2: needs an eyebrow (deck name · team)",
        ]
    );
}
