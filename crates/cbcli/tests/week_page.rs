//! Issue #11: the items of the last sent update reach the week page of the
//! one-to-one once, and a draft that claims more than the record is corrected
//! before it is sent. New in Rust, so no recorded Python answer exists.
//! Synthetic work and links only.

use std::path::Path;
use std::process::Command;

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join("data").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn read(home: &Path, name: &str) -> String {
    std::fs::read_to_string(home.join("data").join(name)).unwrap()
}

/// The exit code and everything the command said.
fn run(home: &Path, args: &[&str]) -> (Option<i32>, String) {
    // A Friday; its week starts on 2026-11-16.
    run_at(home, args, "2026-11-20T09:00:00+00:00")
}

fn run_at(home: &Path, args: &[&str], now: &str) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("CAREERBREW_HOME", home.join("data"))
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", now)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), said)
}

const PAGE: &str = "work/one-to-one/week-2026-11-16.md";

/// A led, shipped item and an item still in review.
const PROOFS: &str = r#"[
 {"claim":"synthetic importer","date":"2026-11-10","status":"shipped","role":"led",
  "co_owners":["Sam Example"],"url":"https://example.com/pull/1",
  "fetched_at":"2026-11-10","snapshot":"synthetic","verdict":"pass"},
 {"claim":"synthetic search","date":"2026-11-11","status":"in-review","role":"executed",
  "url":"https://example.com/pull/2","fetched_at":"2026-11-11","snapshot":"synthetic",
  "verdict":"pass"}
]"#;

const SENT: &str = "Today
- importer: shipped the synthetic importer https://example.com/pull/1
- search: In draft: synthetic search change https://example.com/pull/2
- notes: wrote synthetic notes
Tomorrow
- next: synthetic later item https://example.com/pull/3
";

const DRAFT: &str = "Today
- search: Shipped the synthetic search change https://example.com/pull/2
- importer: released the synthetic importer https://example.com/pull/1
Tomorrow
- search: launched next https://example.com/pull/2
";

fn home(on: bool) -> tempfile::TempDir {
    home_with(&format!("one_to_one_week_page: {on}\n"))
}

fn home_with(extra: &str) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    put(temp.path(), ".plaintext", "");
    // Without this mark the program drops `CAREERBREW_NOW` (#1577).
    std::fs::write(temp.path().join(".data.careerbrew-test-owner"), "").unwrap();
    let settings = format!("timezone: Etc/UTC\nrun_pages: false\n{extra}");
    put(temp.path(), "settings.yaml", &settings);
    let file = temp.path().join("proofs.json");
    std::fs::write(&file, PROOFS).unwrap();
    let (code, said) = run(
        temp.path(),
        &["work", "proofs", "save", "--file", file.to_str().unwrap()],
    );
    assert_eq!(code, Some(0), "{said}");
    temp
}

fn sync(home: &Path) -> String {
    let (code, said) = run(home, &["work", "proofs", "list", "--week-page"]);
    assert_eq!(code, Some(0), "{said}");
    said
}

#[test]
fn the_step_is_off_by_default() {
    let home = home_with("");
    put(home.path(), "day/pm-2026-11-20.md", DRAFT);
    let (code, said) = run(home.path(), &["work", "proofs", "list", "--week-page"]);
    assert_eq!(code, Some(2), "{said}");
    assert!(
        said.contains("config set one_to_one_week_page true"),
        "{said}"
    );
    assert!(!home.path().join("data").join(PAGE).exists());
    assert_eq!(read(home.path(), "day/pm-2026-11-20.md"), DRAFT);
}

#[test]
fn an_update_line_and_its_page_item_stay_one_claim() {
    let home = home(true);
    put(home.path(), "day/pm-sent-2026-11-19.md", SENT);
    put(home.path(), "work/rating.json", "synthetic rating stays");
    let said = sync(home.path());
    assert!(
        said.contains("3 added, 0 changed, from the update of 2026-11-19"),
        "{said}"
    );
    assert!(
        !said.contains("synthetic"),
        "no titles in the answer: {said}"
    );
    let page = read(home.path(), PAGE);
    assert_eq!(
        page,
        "# One-to-one, week of 2026-11-16\n\n## How I led\n\
         - [done, led] importer: shipped the synthetic importer https://example.com/pull/1\n\n\
         ## Done\n\
         - [in progress, helped] search: In draft: synthetic search change https://example.com/pull/2\n\
         - [self-reported] notes: wrote synthetic notes\n"
    );

    // The same update again changes nothing, and a user's line stays.
    put(home.path(), PAGE, &format!("{page}My own synthetic note\n"));
    let said = sync(home.path());
    assert!(said.contains("0 added, 0 changed"), "{said}");
    assert_eq!(
        read(home.path(), PAGE),
        format!("{page}My own synthetic note\n")
    );

    // A newer update changes the item and never repeats it.
    put(
        home.path(),
        "day/pm-sent-2026-11-20.md",
        "Today\n- search: synthetic search change, reviewed https://example.com/pull/2\n",
    );
    let said = sync(home.path());
    assert!(said.contains("0 added, 1 changed"), "{said}");
    let page = read(home.path(), PAGE);
    assert_eq!(
        page.matches("https://example.com/pull/2").count(),
        1,
        "{page}"
    );
    assert!(page.contains("synthetic search change, reviewed"), "{page}");
    assert_eq!(
        read(home.path(), "work/rating.json"),
        "synthetic rating stays"
    );
}

#[test]
fn a_draft_that_claims_more_than_the_record_is_corrected() {
    let home = home(true);
    put(home.path(), "day/pm-sent-2026-11-19.md", SENT);
    put(home.path(), "day/pm-2026-11-20.md", DRAFT);
    let said = sync(home.path());
    assert!(said.contains("corrected lines 2 "), "{said}");
    assert_eq!(
        read(home.path(), "day/pm-2026-11-20.md"),
        DRAFT.replace("- search: Shipped the", "- In draft: search: worked on the")
    );
    let said = sync(home.path());
    assert!(said.contains("nothing to correct"), "{said}");
}

#[test]
fn a_checklist_line_of_a_person_stays() {
    let home = home(true);
    let own = "- [ ] Ask about https://example.com/pull/2\n\
               - [x] Told Sam about https://example.com/pull/1\n";
    put(home.path(), "day/pm-sent-2026-11-19.md", SENT);
    put(
        home.path(),
        PAGE,
        &format!("# One-to-one, week of 2026-11-16\n\n## How I led\n\n## Done\n{own}"),
    );
    let said = sync(home.path());
    assert!(said.contains("3 added, 0 changed"), "{said}");
    let page = read(home.path(), PAGE);
    assert!(page.contains(own), "{page}");
}

#[test]
fn a_line_that_names_two_pieces_of_work_is_left_and_reported() {
    let home = home(true);
    let draft = "Today\n\
        - Shipped the importer, still reviewing search https://example.com/pull/2\n\
        - Shipped the importer https://example.com/pull/1, search https://example.com/pull/2\n\
        - search: Shipped the change and the notes https://example.com/pull/2\n\
        - search: Shipped the synthetic search change (https://example.com/pull/2).\n\
        - Shipped the importer;still reviewing search https://example.com/pull/2\n";
    put(home.path(), "day/pm-sent-2026-11-19.md", SENT);
    put(home.path(), "day/pm-2026-11-20.md", draft);
    let said = sync(home.path());
    assert!(said.contains("corrected lines 5 "), "{said}");
    assert!(said.contains("check lines 2, 3, 4, 6 by hand"), "{said}");
    assert_eq!(
        read(home.path(), "day/pm-2026-11-20.md"),
        draft.replace(
            "- search: Shipped the synthetic",
            "- In draft: search: worked on the synthetic"
        )
    );
}

/// Issue #9: the person's own directions, in the order of their priority.
const DIRECTIONS: &str = "- name: Zyqx reliability
  words: [notes]
- name: Zyqx growth
  projects: [importer]
";
const DIRECTIONS_FILE: &str = "work/one-to-one/directions.yaml";
const INDEX: &str = "work/one-to-one/index.md";

#[test]
fn with_no_directions_file_there_is_no_index_next_or_notes() {
    let home = home(true);
    put(home.path(), "day/pm-sent-2026-11-19.md", SENT);
    put(
        home.path(),
        "work/one-to-one/log.jsonl",
        "{\"kind\":\"prediction\",\"meeting\":\"2026-11-18\"}\n",
    );
    sync(home.path());
    let page = read(home.path(), PAGE);
    assert!(!page.contains("Notes"), "{page}");
    assert!(!page.contains("Next"), "{page}");
    assert!(!home.path().join("data").join(INDEX).exists());
}

#[test]
fn items_sit_under_their_direction_in_the_order_of_the_file() {
    let home = home(true);
    put(home.path(), DIRECTIONS_FILE, DIRECTIONS);
    put(home.path(), "day/pm-sent-2026-11-19.md", SENT);
    let said = sync(home.path());
    assert!(said.contains("3 added, 0 changed"), "{said}");
    private(&said);
    let page = read(home.path(), PAGE);
    assert_eq!(
        page,
        "# One-to-one, week of 2026-11-16\n\n\
         ## Zyqx reliability\n\n### How I led\n\n### Done\n\
         - [self-reported] notes: wrote synthetic notes\n\n### Next\n\n\
         ## Zyqx growth\n\n### How I led\n\
         - [done, led] importer: shipped the synthetic importer https://example.com/pull/1\n\n\
         ### Done\n\n### Next\n\n\
         ## Other\n\n### How I led\n\n### Done\n\
         - [in progress, helped] search: In draft: synthetic search change https://example.com/pull/2\n\n\
         ### Next\n- [next] next: synthetic later item https://example.com/pull/3\n"
    );
    assert_eq!(read(home.path(), DIRECTIONS_FILE), DIRECTIONS);

    // The lines of a person stay, and a second run changes nothing.
    let own = page.replace(
        "### Next\n\n## Zyqx growth",
        "### Next\nMy own synthetic plan\n\n## Zyqx growth",
    );
    put(home.path(), PAGE, &own);
    sync(home.path());
    assert_eq!(read(home.path(), PAGE), own);

    // A newer update replaces the planned line and only that.
    put(
        home.path(),
        "day/pm-sent-2026-11-20.md",
        "Tomorrow\n- importer: write the synthetic importer guide\nBlockers\n- synthetic blocker\n",
    );
    sync(home.path());
    let page = read(home.path(), PAGE);
    assert_eq!(page.matches("- [next] ").count(), 1, "{page}");
    assert!(
        page.contains("### Next\n- [next] importer: write the synthetic importer guide"),
        "{page}"
    );
    assert!(!page.contains("synthetic blocker"), "{page}");
    assert!(page.contains("My own synthetic plan"), "{page}");
}

#[test]
fn the_index_links_each_week_newest_first() {
    let home = home(true);
    put(home.path(), DIRECTIONS_FILE, DIRECTIONS);
    put(home.path(), "work/one-to-one/week-2026-11-02.md", "# old\n");
    put(home.path(), "work/one-to-one/week-2026-11-09.md", "# old\n");
    put(home.path(), INDEX, "My own synthetic line\n");
    sync(home.path());
    assert_eq!(
        read(home.path(), INDEX),
        "# One-to-one weeks\n\n\
         - [Week of 2026-11-16](week-2026-11-16.md)\n\
         - [Week of 2026-11-09](week-2026-11-09.md)\n\
         - [Week of 2026-11-02](week-2026-11-02.md)\n\
         My own synthetic line\n"
    );
}

#[test]
fn a_one_to_one_week_gets_notes_that_are_never_overwritten() {
    let home = home(true);
    put(home.path(), DIRECTIONS_FILE, DIRECTIONS);
    put(
        home.path(),
        "work/one-to-one/log.jsonl",
        "{\"kind\":\"prediction\",\"meeting\":\"2026-11-18\"}\n",
    );
    sync(home.path());
    let page = read(home.path(), PAGE);
    assert!(page.ends_with("## Notes\n\n## Action items\n"), "{page}");
    let own = page.replace("## Notes\n", "## Notes\nsynthetic note of a person\n");
    put(home.path(), PAGE, &own);
    put(home.path(), "day/pm-sent-2026-11-19.md", SENT);
    sync(home.path());
    let page = read(home.path(), PAGE);
    assert!(
        page.ends_with("## Notes\nsynthetic note of a person\n\n## Action items\n"),
        "{page}"
    );
    assert_eq!(page.matches("## Notes").count(), 1, "{page}");
    let other = page.find("## Other").unwrap();
    assert!(other < page.find("## Notes").unwrap(), "{page}");
}

#[test]
fn a_directions_file_that_is_not_a_list_of_names_is_refused() {
    let home = home(true);
    put(home.path(), DIRECTIONS_FILE, "- words: [zyqxword]\n");
    put(home.path(), "day/pm-sent-2026-11-19.md", SENT);
    let (code, said) = run(home.path(), &["work", "proofs", "list", "--week-page"]);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("directions.yaml"), "{said}");
    private(&said);
    assert!(!home.path().join("data").join(PAGE).exists());
}

/// No direction name, word or item text in what the command says. `run`
/// joins both output streams.
fn private(said: &str) {
    let said = said.to_lowercase();
    for marker in ["zyqx", "synthetic", "importer"] {
        assert!(!said.contains(marker), "{marker} in: {said}");
    }
}

#[test]
fn a_line_in_notes_or_action_items_is_never_moved_changed_or_removed() {
    let kept = "## Notes\n\
        - [in progress] copied synthetic importer https://example.com/pull/1\n\n\
        ### Next\n- [next] my own synthetic step\n\n\
        ## Action items\n\
        - [self-reported] notes: wrote synthetic notes\n";
    for directions in [false, true] {
        let home = home(true);
        if directions {
            put(home.path(), DIRECTIONS_FILE, DIRECTIONS);
        }
        put(home.path(), "day/pm-sent-2026-11-19.md", SENT);
        put(
            home.path(),
            PAGE,
            &format!("# One-to-one, week of 2026-11-16\n\n{kept}"),
        );
        let said = sync(home.path());
        assert!(said.contains("3 added, 0 changed"), "{said}");
        private(&said);
        sync(home.path());
        let page = read(home.path(), PAGE);
        assert!(page.contains(kept), "directions {directions}: {page}");
    }
}

#[test]
fn an_annotated_link_and_blank_lines_of_the_index_stay_across_two_syncs() {
    let home = home(true);
    put(home.path(), DIRECTIONS_FILE, DIRECTIONS);
    put(home.path(), "work/one-to-one/week-2026-11-09.md", "# old\n");
    let own = "# One-to-one weeks\n\n\
        - [Week of 2026-11-09](week-2026-11-09.md) a synthetic remark\n\n\n\
        My own synthetic line\n";
    put(home.path(), INDEX, own);
    let wanted = own.replace(
        "- [Week of 2026-11-09]",
        "- [Week of 2026-11-16](week-2026-11-16.md)\n- [Week of 2026-11-09]",
    );
    for _ in 0..2 {
        sync(home.path());
        assert_eq!(read(home.path(), INDEX), wanted);
    }
}

/// The week pages after one sync at `now`, in the given time zone.
fn weeks_at(zone: &str, now: &str) -> Vec<String> {
    let home = home(true);
    put(home.path(), DIRECTIONS_FILE, DIRECTIONS);
    put(
        home.path(),
        "settings.yaml",
        &format!("timezone: {zone}\nrun_pages: false\none_to_one_week_page: true\n"),
    );
    let args = ["work", "proofs", "list", "--week-page"];
    let (code, said) = run_at(home.path(), &args, now);
    assert_eq!(code, Some(0), "{said}");
    private(&said);
    let folder = home.path().join("data/work/one-to-one");
    let mut weeks: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .filter_map(|entry| entry.unwrap().file_name().into_string().ok())
        .filter(|name| name.starts_with("week-") && name.ends_with(".md"))
        .collect();
    weeks.sort();
    weeks
}

// A pinned time keeps its own offset, so each pin carries the local one.
// The same instant is already Monday in UTC.
#[test]
fn a_local_sunday_stays_in_its_week_when_utc_is_on_monday() {
    assert_eq!(
        weeks_at("America/Los_Angeles", "2026-11-22T21:00:00-08:00"),
        ["week-2026-11-16.md"]
    );
}

#[test]
fn the_week_follows_the_clock_change() {
    // Clocks went back on 2026-11-01: 07:30 UTC is still Sunday 23:30.
    assert_eq!(
        weeks_at("America/Los_Angeles", "2026-11-01T23:30:00-08:00"),
        ["week-2026-10-26.md"]
    );
}

#[test]
fn the_first_use_needs_no_proofs_and_no_sent_update() {
    for directions in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        put(temp.path(), ".plaintext", "");
        std::fs::write(temp.path().join(".data.careerbrew-test-owner"), "").unwrap();
        put(
            temp.path(),
            "settings.yaml",
            "timezone: Etc/UTC\nrun_pages: false\none_to_one_week_page: true\n",
        );
        if directions {
            put(temp.path(), DIRECTIONS_FILE, DIRECTIONS);
        }
        let said = sync(temp.path());
        assert!(said.contains("no sent update"), "{said}");
        private(&said);
        assert_eq!(temp.path().join("data").join(PAGE).exists(), directions);
        assert_eq!(temp.path().join("data").join(INDEX).exists(), directions);
    }
}

/// #3141: the person's words on an item are theirs.
#[test]
fn a_refresh_keeps_what_a_person_added_to_an_item() {
    let note = " — ask Sam about rollout";
    for directions in [false, true] {
        let home = home(true);
        if directions {
            put(home.path(), DIRECTIONS_FILE, DIRECTIONS);
        }
        put(home.path(), "day/pm-sent-2026-11-19.md", SENT);
        sync(home.path());

        // Words changed inside the generated text stay as the person left them.
        let own = read(home.path(), PAGE)
            .replace("shipped the synthetic", "shipped (with Sam) the synthetic")
            .replace("/pull/1\n", &format!("/pull/1{note}\n"))
            .replace("/pull/3\n", &format!("/pull/3{note}\n"));
        put(home.path(), PAGE, &own);
        sync(home.path());
        let page = read(home.path(), PAGE);
        assert!(page.contains("shipped (with Sam) the synthetic"), "{page}");
        assert!(page.contains(&format!("/pull/1{note}\n")), "{page}");

        // Words added after the generated text go with the newer words.
        let own = page.replace("shipped (with Sam) the synthetic", "shipped the synthetic");
        put(home.path(), PAGE, &own);
        let said = sync(home.path());
        assert!(said.contains("0 changed"), "{said}");
        assert_eq!(read(home.path(), PAGE), own);
        put(
            home.path(),
            "day/pm-sent-2026-11-20.md",
            "Today\n- importer: the synthetic importer, now with retries https://example.com/pull/1\n",
        );
        for _ in 0..2 {
            sync(home.path());
            let page = read(home.path(), PAGE);
            assert!(
                page.contains(&format!(
                    "now with retries https://example.com/pull/1{note}\n"
                )),
                "{page}"
            );
            assert_eq!(page.matches("/pull/1").count(), 1, "{page}");
            // A planned line with a note stays when its plan is gone.
            assert_eq!(
                page.contains(&format!("/pull/3{note}\n")),
                directions,
                "{page}"
            );
        }
    }
}

/// The #3127 review: only the headings that this step writes are its own.
#[test]
fn a_copied_line_under_a_heading_of_a_person_stays() {
    let kept = "## Reflections\n\
        - [in progress] copied synthetic importer https://example.com/pull/1\n\n\
        ### Next\n- [next] my own synthetic step\n";
    for directions in [false, true] {
        let home = home(true);
        if directions {
            put(home.path(), DIRECTIONS_FILE, DIRECTIONS);
        }
        put(home.path(), "day/pm-sent-2026-11-19.md", SENT);
        put(
            home.path(),
            PAGE,
            &format!("# One-to-one, week of 2026-11-16\n\n{kept}"),
        );
        let said = sync(home.path());
        assert!(said.contains("3 added, 0 changed"), "{said}");
        sync(home.path());
        let page = read(home.path(), PAGE);
        assert!(page.contains(kept), "directions {directions}: {page}");
    }
}

#[test]
fn an_item_still_moves_out_of_a_renamed_direction() {
    let home = home(true);
    put(home.path(), DIRECTIONS_FILE, DIRECTIONS);
    put(home.path(), "day/pm-sent-2026-11-19.md", SENT);
    sync(home.path());
    let renamed = DIRECTIONS.replace("Zyqx growth", "Zyqx scale");
    put(home.path(), DIRECTIONS_FILE, &renamed);
    let said = sync(home.path());
    assert!(said.contains("0 added, 1 changed"), "{said}");
    let page = read(home.path(), PAGE);
    assert_eq!(page.matches("/pull/1").count(), 1, "{page}");
    assert!(
        page.find("## Zyqx scale").unwrap() < page.find("/pull/1").unwrap(),
        "{page}"
    );
}

/// #3141: a status under a heading of the person says nothing about the draft.
#[test]
fn a_status_copied_under_a_heading_of_a_person_does_not_judge_the_draft() {
    let said = "Shipped the synthetic change https://example.com/pull/9";
    let draft = format!("Today\n- {said}\n");
    for (copied, ours, softened) in [
        ("in progress", "self-reported", false),
        ("self-reported", "in progress", true),
    ] {
        let home = home(true);
        put(
            home.path(),
            PAGE,
            &format!(
                "# One-to-one, week of 2026-11-16\n\n## Reflections\n- [{copied}] {said}\n\n\
                 ## Done\n- [{ours}] {said}\n"
            ),
        );
        put(home.path(), "day/pm-2026-11-20.md", &draft);
        sync(home.path());
        let now = read(home.path(), "day/pm-2026-11-20.md");
        assert_eq!(now != draft, softened, "{copied} over {ours}: {now}");
    }
}

/// #3141: the refresh copies no blocker to a done line, so a blocker says
/// nothing about which words of a done line it wrote.
#[test]
fn a_blocker_does_not_claim_the_words_of_a_done_line() {
    let url = "https://example.com/pull/9";
    let home = home(true);
    put(
        home.path(),
        "day/pm-sent-2026-11-19.md",
        &format!("Today\n- Fix {url}\n"),
    );
    sync(home.path());
    let own = read(home.path(), PAGE).replace("/pull/9\n", "/pull/9 — ask Sam\n");
    put(home.path(), PAGE, &own);
    put(
        home.path(),
        "day/pm-sent-2026-11-20.md",
        &format!("Today\n- Fix again {url}\nBlockers\n- Fix {url} — ask Sam\n"),
    );
    sync(home.path());
    let page = read(home.path(), PAGE);
    assert!(
        page.contains("Fix again https://example.com/pull/9 — ask Sam\n"),
        "{page}"
    );
}

/// #3141: a planned line comes from the planned part only.
#[test]
fn a_blocker_does_not_claim_the_words_of_a_planned_line() {
    let home = home(true);
    put(home.path(), DIRECTIONS_FILE, DIRECTIONS);
    put(
        home.path(),
        "day/pm-sent-2026-11-19.md",
        "Tomorrow\n- Review synthetic change\n",
    );
    sync(home.path());
    let own = read(home.path(), PAGE).replace("synthetic change\n", "synthetic change with Sam\n");
    put(home.path(), PAGE, &own);
    put(
        home.path(),
        "day/pm-sent-2026-11-20.md",
        "Tomorrow\n- other synthetic step\nBlockers\n- Review synthetic change with Sam\n",
    );
    sync(home.path());
    let page = read(home.path(), PAGE);
    assert!(
        page.contains("- [next] Review synthetic change with Sam\n"),
        "{page}"
    );
}
