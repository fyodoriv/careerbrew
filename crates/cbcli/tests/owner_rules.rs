// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! Teacher, interview and teammate rules (#1812). One test for each rule.
//! Each test sets the environment, so it holds one lock: a runner with one
//! process for each test runs them at the same time.
use careerbrew_career::promo;
use careerbrew_feed::feed;
use careerbrew_projects::team;
use careerbrew_teacher::{
    goals, interview,
    seams::{self, Seams},
    teacher, Ctx,
};
use careerbrew_tutor::cards;
use careerbrew_vault::{canon::Canon, transfer::Context};
use chrono::DateTime;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, MutexGuard, PoisonError},
};

/// A new plaintext data root under `home`, made the current one.
fn root_in(home: &Path, name: &str) -> PathBuf {
    let root = home.join(name);
    fs::create_dir(&root).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    root
}

/// The environment of one test, held until it ends.
struct Fixture {
    _lock: MutexGuard<'static, ()>,
    _tmp: tempfile::TempDir,
    home: PathBuf,
    repo: PathBuf,
}

fn fixture() -> Fixture {
    static ENV: Mutex<()> = Mutex::new(());
    let lock = ENV.lock().unwrap_or_else(PoisonError::into_inner);
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    env::set_var("HOME", &home);
    env::set_var("CAREERBREW_KEY_FILE", home.join("keys/backup.key"));
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("CAREERBREW_EXTRA_KNOWLEDGE", "0");
    env::set_var("CAREERBREW_NOW", "2026-10-21T09:00:00+00:00");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Fixture {
        _lock: lock,
        _tmp: tmp,
        home,
        repo,
    }
}

/// A teach context on a new data root with one upcoming goal.
fn teach(f: &Fixture, kind: &str, topics: &[&str]) -> (PathBuf, Ctx) {
    let root = root_in(&f.home, "teach");
    let ctx = Ctx::from_env(&f.repo, Seams::synthetic(&f.repo).unwrap()).unwrap();
    goal(&ctx, kind, topics);
    (root, ctx)
}

fn goal(ctx: &Ctx, kind: &str, topics: &[&str]) {
    let goal = json!({"kind": kind, "title": "Practice", "topics": topics, "minutes_per_day": 90});
    goals::set_upcoming(ctx, Some(&goal)).unwrap();
}

#[test]
fn every_seeded_loop_renders_with_tips_and_one_source_list() {
    let f = fixture();
    let (home, repo) = (&f.home, &f.repo);
    let root = root_in(home, "interview");
    let base = repo.join("knowledge");
    let vault = Context::from_env().unwrap();
    let companies = interview::companies(&vault, &base).unwrap();
    let ids: Vec<&str> = companies.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["amazon", "datadog", "gitlab", "google", "stripe"]);
    assert_eq!(interview::patterns(&vault, &base).unwrap().companies, 5);
    let count = |step: &[(Canon, Canon)], key: &str| match interview::get(step, key) {
        Some(Canon::List(items)) => items.len(),
        _ => 0,
    };
    let run_with = |args: &[&str], extra: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .env_clear()
            .current_dir(repo)
            .env("HOME", home)
            .env("PATH", "/usr/bin:/bin")
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&root),
            )
            .env("CAREERBREW_EXTRA_KNOWLEDGE", extra)
            .env("CAREERBREW_EVENTS", "off")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let run = |args: &[&str]| run_with(args, "0");
    for id in &ids {
        let (_, known, steps) = interview::loop_for(&vault, &base, id, 3).unwrap();
        assert!(known && !steps.is_empty(), "{id}");
        for step in &steps {
            assert!(count(step, "tips") >= 3, "{id}: {step:?}");
            assert!(count(step, "traps") >= 3, "{id}: {step:?}");
        }
        let text = run(&["interview", id, "--show"]);
        let (body, sources) = text.split_once("## Sources").expect("a source list");
        assert!(!body.contains("https://"), "{id}: a link outside the list");
        let links: Vec<&str> = sources
            .split_whitespace()
            .filter(|word| word.contains("https://"))
            .collect();
        let unique: std::collections::BTreeSet<&&str> = links.iter().collect();
        assert!(
            !links.is_empty() && links.len() == unique.len(),
            "{id}: {links:?}"
        );
    }
    assert!(run(&["interview", "stripe", "--show"]).contains("Loop checked: "));
    let unknown = "Nobody Inc";
    let ctx = Ctx::from_env(repo, Seams::synthetic(repo).unwrap()).unwrap();
    let goal =
        json!({"kind":"interview","company":unknown,"title":"Practice","minutes_per_day":90});
    goals::set_upcoming(&ctx, Some(&goal)).unwrap();
    let shown = run(&["goals", "show"]);
    assert!(
        shown.contains("focus: shared default loop for Nobody Inc."),
        "{shown}"
    );
    let cited = run(&["interview", unknown, "--show"]);
    let uncited = run(&["interview", unknown, "--show", "--no-sources"]);
    let marker = regex::Regex::new(r" \[\d+(,\d+)*\]$").unwrap();
    for advice in [
        "Prepare a specific answer to 'Why this company?'.",
        "Giving a specific salary number or your pay history early.",
    ] {
        for (text, has_marker) in [(&cited, true), (&uncited, false)] {
            let line = text
                .lines()
                .find(|line| line.contains(advice))
                .expect(advice);
            assert_eq!(marker.is_match(line), has_marker, "{line}");
        }
    }
    let detail = careerbrew_web::jobs_views::read(
        &vault,
        &repo.join("web/dist"),
        "/api/interviews/Nobody%20Inc",
    )
    .expect("native interview detail")
    .unwrap();
    let detail: Value = serde_json::from_str(&careerbrew_web::json::dumps(&detail)).unwrap();
    assert_eq!(
        detail["source_list"]["handbook-gitlab-candidate-handbook-scree"]["title"],
        "GitLab Candidate Handbook (Screening Call)"
    );
    // Names match whatever the case; the default loop depends on the level.
    for (query, key, value) in [("DATADOG", "name", "Datadog"), ("GitLab", "id", "gitlab")] {
        let hit = interview::find_company(&companies, query).unwrap().unwrap();
        assert_eq!(interview::get(hit, key), Some(&Canon::Str(value.into())));
    }
    assert!(interview::find_company(&companies, "nobody")
        .unwrap()
        .is_none());
    for (level, design) in [(3, true), (1, false)] {
        let (_, known, steps) = interview::loop_for(&vault, &base, "Nobody Inc", level).unwrap();
        let has = steps.iter().any(|step| {
            matches!(interview::get(step, "id"), Some(Canon::Str(id)) if id == "system-design")
        });
        assert!(!known && has == design, "level {level}");
    }
    env::remove_var("CAREERBREW_EXTRA_KNOWLEDGE");
    let defaults = interview::companies(&vault, &base).unwrap();
    for id in ids {
        assert!(defaults.iter().any(|(key, _)| key == id), "{id}");
    }
    env::set_var("CAREERBREW_EXTRA_KNOWLEDGE", "1");
    let batch = base.join("companies-extra");
    if batch.exists() {
        for file in fs::read_dir(batch).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_none_or(|ext| ext != "yaml") {
                continue;
            }
            let id = path.file_stem().unwrap().to_str().unwrap();
            let (name, known, steps) = interview::loop_for(&vault, &base, id, 3).unwrap();
            assert!(known && !steps.is_empty(), "{id}");
            let got = careerbrew_web::jobs_views::read(
                &vault,
                &repo.join("web/dist"),
                &format!("/api/interviews/{id}"),
            )
            .unwrap()
            .unwrap();
            let detail: Value = serde_json::from_str(&careerbrew_web::json::dumps(&got)).unwrap();
            let company = interview::yaml_map(&vault, &path).unwrap();
            let declared = interview::maps(interview::get(&company, "loop")).unwrap();
            assert_eq!(declared.len(), steps.len(), "{id}");
            assert_eq!(
                detail["loop"].as_array().unwrap().len(),
                steps.len(),
                "{id}"
            );
            for (i, (round, step)) in declared.iter().zip(&steps).enumerate() {
                let expected = interview::texts(interview::get(round, "sources")).unwrap();
                assert_eq!(
                    interview::get(round, "step"),
                    interview::get(step, "id"),
                    "{id} round {i}"
                );
                assert_eq!(
                    interview::texts(interview::get(step, "company_sources")).unwrap(),
                    expected,
                    "{id} round {i}"
                );
                assert_eq!(
                    detail["loop"][i]["company_sources"],
                    json!(expected),
                    "{id} round {i}"
                );
            }
            let refs = std::iter::once(interview::get(&company, "sources")).chain(
                steps
                    .iter()
                    .map(|step| interview::get(step, "company_sources")),
            );
            for list in refs {
                for key in interview::texts(list).unwrap() {
                    assert!(detail["source_list"].get(&key).is_some(), "{id}: {key}");
                }
            }
            assert!(
                run_with(&["interview", id, "--show"], "1").contains(&name),
                "{id}"
            );
        }
    }
}

#[test]
fn interview_knowledge_separates_the_base_and_extra_folders() {
    let f = fixture();
    root_in(&f.home, "interview-data");
    let ctx = Context::from_env().unwrap();
    let base = f.home.join("knowledge");
    let steps = f.repo.join("knowledge/interview/steps.yaml");
    fs::create_dir_all(base.join("interview")).unwrap();
    fs::copy(steps, base.join("interview/steps.yaml")).unwrap();
    for (dir, company, sources) in [
        ("companies", "base-co", "base, batch"),
        ("companies-extra", "batch-co", "batch"),
    ] {
        fs::create_dir(base.join(dir)).unwrap();
        fs::write(base.join(dir).join(format!("{company}.yaml")), format!("id: {company}\nname: {company}\ncomplete: true\nloop: [{{step: behavioral, sources: [{sources}]}}]\nsources: [{sources}]\n")).unwrap();
    }
    for (file, id) in [("sources.yaml", "base"), ("sources-extra.yaml", "batch")] {
        fs::write(
            base.join(file),
            format!("sources:\n  {id}: {{title: {id}, url: 'https://example.com/{id}'}}\n"),
        )
        .unwrap();
    }
    let detail = |id: &str| {
        let got = careerbrew_web::jobs_views::read(
            &ctx,
            &f.home.join("web/dist"),
            &format!("/api/interviews/{id}"),
        )
        .expect("native interview detail")
        .unwrap();
        serde_json::from_str::<Value>(&careerbrew_web::json::dumps(&got)).unwrap()
    };
    for (flag, known) in [("0", false), ("1", true), ("unset", true)] {
        if flag == "unset" {
            env::remove_var("CAREERBREW_EXTRA_KNOWLEDGE");
        } else {
            env::set_var("CAREERBREW_EXTRA_KNOWLEDGE", flag);
        }
        let sources = &detail("base-co")["source_list"];
        assert_eq!(sources["base"]["title"], "base");
        assert_eq!(
            sources.get("batch").is_some(),
            known,
            "flag {flag}: {sources}"
        );
        if known {
            assert_eq!(sources["batch"]["title"], "batch");
        }
        let batch = detail("batch-co");
        assert_eq!(batch["known"], known);
        assert_eq!(
            interview::companies(&ctx, &base).unwrap().len(),
            1 + usize::from(known)
        );
        if known {
            assert_eq!(batch["company"], "batch-co");
            assert_eq!(batch["loop"][0]["company_sources"], json!(["batch"]));
            assert_eq!(batch["source_list"]["batch"]["title"], "batch");
        }
    }
    // Ask for every base source in one loop while the flag is unset.
    let catalog = f.repo.join("knowledge/sources.yaml");
    fs::copy(&catalog, base.join("sources.yaml")).unwrap();
    let data = interview::yaml_map(&ctx, &catalog).unwrap();
    let Some(Canon::Map(entries)) = interview::get(&data, "sources") else {
        panic!("missing base sources");
    };
    let keys: Vec<_> = entries
        .iter()
        .map(|(key, _)| {
            let Canon::Str(id) = key else {
                panic!("source id")
            };
            id.as_str()
        })
        .collect();
    assert!(!keys.is_empty());
    fs::write(
        base.join("companies/base-co.yaml"),
        format!(
        "id: base-co\nname: base-co\ncomplete: true\nloop: [{{step: behavioral}}]\nsources: {}\n",
        json!(keys)
    ),
    )
    .unwrap();
    let all = detail("base-co");
    for key in keys {
        assert!(all["source_list"].get(key).is_some(), "{key}");
    }
}

#[test]
fn a_dropped_promise_stays_closed_when_the_message_returns() {
    use careerbrew_projects::{projects, promises};
    let f = fixture();
    let root = root_in(&f.home, "promises");
    let id = "slack:D1:2";
    let rows = [json!({"id":id, "source":"slack", "kind":"dm", "actor":"me",
        "at":"2026-10-21T08:05:00Z", "thread":"slack:D1", "title":"You wrote in a DM"})];
    let originals = json!({(id): {"text":"I'll look into the timeout"}});
    let scan = || promises::scan(&root, &rows, originals.as_object().unwrap()).unwrap();
    assert_eq!(scan(), json!({"events":1,"new":1}));
    let name = promises::name_for(id);
    let invalid = promises::step(&root, &name, "send", "x").unwrap_err();
    assert_eq!(
        invalid.message,
        "a promise step is one of research, draft, status"
    );
    assert_eq!(
        promises::open_list(&root, true, false).unwrap()[0]["name"],
        name
    );
    for list in [projects::watch_list(&root), projects::tree(&root)] {
        assert!(list.unwrap().iter().all(|row| row["name"] != name));
    }
    promises::close(&root, &name, "dropped").unwrap();
    assert_eq!(scan(), json!({"events":1,"new":0}));
    assert!(promises::open_list(&root, true, false).unwrap().is_empty());
    let all = promises::open_list(&root, true, true).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["name"], name);
}

#[test]
fn ambiguous_legal_names_do_not_choose_a_company() {
    let f = fixture();
    root_in(&f.home, "ambiguous");
    let dir = f.home.join("knowledge/companies");
    fs::create_dir_all(&dir).unwrap();
    for (id, name) in [("one", "Test Inc"), ("two", "Test LLC")] {
        fs::write(
            dir.join(format!("{id}.yaml")),
            format!("id: {id}\nname: {name}\nloop: [{{step: behavioral}}]\n"),
        )
        .unwrap();
    }
    let reply = careerbrew_web::jobs_views::read(
        &Context::from_env().unwrap(),
        &f.home.join("web/dist"),
        "/api/interviews/Test%20Ltd",
    )
    .expect("native interview lookup");
    let Err((status, message)) = reply else {
        panic!("ambiguous alias resolved to one company");
    };
    assert_eq!(status, 500);
    assert!(message.contains("one, two"), "{message}");
    let company = |id: &str, name: &str| {
        let fields = vec![(Canon::Str("name".into()), Canon::Str(name.into()))];
        (id.to_owned(), fields)
    };
    let both = [company("one", "Test Inc"), company("two", "Test LLC")];
    assert!(interview::find_company(&both, "Test Ltd").is_none());
    for (id, expected) in &both {
        assert_eq!(interview::find_company(&both, id), Some(Some(expected)));
    }
}

#[test]
fn base_interview_research_cites_each_company_round_and_tip() {
    let f = fixture();
    root_in(&f.home, "research");
    let data = interview::yaml_map(
        &Context::from_env().unwrap(),
        &f.repo.join("knowledge/research/interview-research.yaml"),
    )
    .unwrap();
    let map = |key| match interview::get(&data, key) {
        Some(Canon::Map(fields)) => fields,
        _ => panic!("missing research {key}"),
    };
    let date = &Canon::Str("2026-10-18".into());
    assert_eq!(interview::get(map("meta"), "researched_on"), Some(date));
    let companies = map("companies");
    assert!(!companies.is_empty());
    for (id, company) in companies {
        let Canon::Map(company) = company else {
            panic!("{id:?}: company record")
        };
        let rounds = interview::maps(interview::get(company, "loop")).unwrap();
        let tips = interview::maps(interview::get(company, "company_tips")).unwrap();
        assert!(!rounds.is_empty(), "{id:?}");
        for item in rounds.into_iter().chain(tips) {
            let sources = interview::maps(interview::get(item, "sources")).unwrap();
            assert!(!sources.is_empty(), "{id:?}: {item:?}");
        }
    }
}

#[test]
fn goal_topics_come_first_among_new_cards() {
    let f = fixture();
    let (root, ctx) = teach(&f, "promotion", &[]);

    // The goal's topics reach the card queue: its new card comes first.
    let deck: Vec<Value> = ["otters", "herons", "badgers"]
        .iter()
        .flat_map(|t| {
            (0..3).map(move |n| {
                json!({"id": format!("syn-{t}-{n}"), "question": format!("{t} {n}?"),
                       "answer": "a", "topic": t, "tags": [t]})
            })
        })
        .collect();
    cards::write_deck(&root, "test", &deck).unwrap();
    for topic in ["badgers", "herons"] {
        goal(&ctx, "promotion", &[topic]);
        let step = teacher::next_step(&ctx).unwrap();
        assert_eq!(step["kind"], "card", "{step}");
        assert_eq!(step["card"]["topic"], topic, "{step}");
    }

    let topics = ["herons".to_owned()];
    for (wanted, only) in [(&topics[..], true), (&[][..], false)] {
        let at = careerbrew_tutor::now();
        let rows = cards::queue(&root, &ctx.public, at, Some(3), 100, wanted).unwrap();
        let herons = rows.iter().filter(|row| row["topic"] == "herons").count();
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert_eq!(herons == rows.len(), only, "{rows:?}");
    }
}

#[test]
fn a_dropped_card_leaves_the_review() {
    let f = fixture();
    let (root, ctx) = teach(&f, "custom", &[]);
    let tags = ["cs".to_owned()];
    let card = cards::add(&root, "What is a heap?", "A tree.", &tags, "mine").unwrap();
    let queued = || {
        let at = careerbrew_tutor::now();
        let rows = cards::queue(&root, &ctx.public, at, Some(100_000), 100_000, &[]).unwrap();
        rows.iter().any(|row| row["id"] == card["id"])
    };
    assert!(queued());
    let step = json!({"kind": "validate", "card": card});
    teacher::complete(&ctx, &step, &json!({"decision": "drop"})).unwrap();
    assert!(!queued());
}

/// Equal due times use ID order within each topic. The first private match
/// wins, then the last explicit public match, then the first question match.
#[test]
fn queued_explanations_match_single_card_reads_even_on_ties() {
    use careerbrew_tutor::{fsrs::CardState, public::qhash};
    let f = fixture();
    let root = root_in(&f.home, "queue");
    let public = f.home.join("public");
    fs::create_dir(&public).unwrap();
    fs::create_dir_all(root.join("tutor/decks")).unwrap();
    let at = careerbrew_tutor::now();
    let deck = json!({"cards": [
        {"id":"c","question":"Two","topic":"alpha"},
        {"id":"b","question":"One","topic":"beta"},
        {"id":"a","question":"One","topic":"alpha"},
        {"id":"d","question":"Missing","topic":"alpha"}
    ]});
    fs::write(root.join("tutor/decks/sample.yaml"), deck.to_string()).unwrap();
    let state = CardState::new(1, at).to_json();
    fs::write(
        root.join("tutor/card-state.json"),
        json!({"c":state,"b":state,"a":state}).to_string(),
    )
    .unwrap();
    let private = json!({"cards":[
        {"id":"first","match":[qhash("One")],"explanation":"first private"},
        {"id":"second","match":[qhash("One")],"explanation":"second private"}
    ]});
    fs::write(
        root.join("tutor/private-explanations.yaml"),
        private.to_string(),
    )
    .unwrap();
    for (file, id) in [("b.yaml", "z"), ("a.yaml", "y")] {
        let rows = json!({"cards":[
            {"id":format!("match-{id}"),"question":"Alias","match":[qhash("One"),qhash("Two")],"explanation":id},
            {"id":id,"topic":"beta","question":"Three","explanation":id}
        ]});
        fs::write(public.join(file), rows.to_string()).unwrap();
    }
    let all = cards::all_cards(&root, &public).unwrap();
    let ids = ["a", "b", "c", "d", "y", "z"];
    let expected: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let mut card = all[*id].clone();
            card["mode"] = json!(if i < 3 { "review" } else { "new" });
            cards::with_explanation(&root, &public, card).unwrap()
        })
        .collect();
    let rows = cards::queue(&root, &public, at, Some(10), 10, &[]).unwrap();
    assert_eq!(rows, expected);
    assert_eq!(
        rows.iter()
            .map(|row| row["explanation_id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["first", "first", "match-z", "", "y", "y"]
    );
}

/// A retry waits three days, and reading it does not use it up.
#[test]
fn a_retry_comes_back_after_three_days_and_leaves_once_tried() {
    let f = fixture();
    let (root, ctx) = teach(&f, "custom", &[]);
    let skip = ["contains-duplicate".to_owned()];
    let next = seams::next_exercise(&ctx, &[], &skip).unwrap().unwrap();
    assert_ne!(next["id"], "contains-duplicate", "{next}");
    let mut state = teacher::state(&ctx).unwrap();
    state["retry_later"] = json!(["contains-duplicate"]);
    teacher::save_state(&ctx, &state).unwrap();
    // With no attempt on file it waits: it is not handed back at once.
    let step = teacher::next_step(&ctx).unwrap();
    assert_ne!(step["exercise"]["id"], "contains-duplicate", "{step}");
    fs::create_dir_all(root.join("tutor")).unwrap();
    fs::write(
        root.join("tutor/exercise-attempts.jsonl"),
        "{\"exercise\": \"contains-duplicate\", \"at\": \"2026-10-21T09:00:00+00:00\", \"correct\": false}\n",
    )
    .unwrap();
    for (now, due) in [
        ("2026-10-23T09:00:00+00:00", false),
        ("2026-10-24T10:00:00+00:00", true),
        ("2026-10-24T10:00:00+00:00", true),
    ] {
        env::set_var("CAREERBREW_NOW", now);
        let step = teacher::next_step(&ctx).unwrap();
        assert_eq!(step["retry"] == true, due, "{now}: {step}");
        let same = step["exercise"]["id"] == "contains-duplicate";
        assert_eq!(same, due, "{now}: {step}");
    }
    // A tried retry leaves the list and is remembered.
    let step = teacher::next_step(&ctx).unwrap();
    assert_eq!(step["retry"], true, "{step}");
    teacher::complete(&ctx, &step, &json!({"code": "fail-wrong"})).unwrap();
    let state = teacher::state(&ctx).unwrap();
    let later = state["retry_later"].as_array().unwrap();
    assert!(!later.contains(&json!("contains-duplicate")), "{state}");
    assert!(
        state["retry_since"]["contains-duplicate"].is_string(),
        "{state}"
    );
}

#[test]
fn two_low_ratings_move_due_cards_later() {
    let f = fixture();
    let (root, ctx) = teach(&f, "custom", &[]);
    let tags = ["cs".to_owned()];
    let card = cards::add(&root, "What is a queue?", "A line.", &tags, "mine").unwrap();
    let past = DateTime::parse_from_rfc3339("2026-09-01T09:00:00+00:00").unwrap();
    let id = card["id"].as_str().unwrap();
    cards::review(&root, &ctx.public, id, "good", past, None).unwrap();
    let kind = || teacher::next_step(&ctx).unwrap()["kind"].clone();
    assert_eq!(kind(), "card", "a due card comes first");
    teacher::feedback(&ctx, "too many cards", "card", Some(1)).unwrap();
    assert_eq!(kind(), "card", "one low rating is not enough");
    teacher::feedback(&ctx, "cards again", "card", Some(2)).unwrap();
    let after = kind();
    assert!(after == "lesson" || after == "exercise", "{after}");
}

#[test]
fn goal_words_match_by_stem_and_skip_generic_words() {
    for (id, name, words, named) in [
        (
            "mentoring",
            "Mentoring and growing others",
            &["mentor", "juniors"][..],
            true,
        ),
        ("code-quality", "Code quality", &["code"][..], false),
    ] {
        let words = words.iter().map(|word| (*word).to_owned()).collect();
        let competency = json!({"id": id, "name": name});
        let found = promo::named_by_goal(&competency, &words);
        assert_eq!(found, named, "{id}");
    }
}

#[test]
fn an_owner_rule_that_names_team_wins() {
    let f = fixture();
    let root = root_in(&f.home, "team-rule");
    fs::create_dir_all(root.join("work")).unwrap();
    let path = root.join("work/feed-rules.yaml");
    fs::write(
        &path,
        // A teammate only lifts an event out of noise, so the noise rule stays.
        "rules:\n  - {name: mute-sam, when: {team: true, channel: random}, triage: noise}\n  \
         - {name: chatter, when: {source: slack, kind: message}, triage: noise}\n",
    )
    .unwrap();
    team::add(&root, "Sam Lee", "U0SAM", "", "").unwrap();
    let rules = feed::rules(&root).unwrap();
    let roster = feed::roster(&root).unwrap();
    for (channel, actor, triage, rule) in [
        ("random", "U0SAM", "noise", "mute-sam"),
        ("eng", "U0SAM", "fyi", "teammate"),
    ] {
        let item = json!({"id": "slack:C1:1", "source": "slack", "kind": "message",
                          "at": "2026-10-21T14:00:00Z", "title": "message", "actor": "other",
                          "actor_id": actor, "channel": channel, "text": "cat pics"});
        let row = feed::analyze(&item, &rules, "", None, &roster);
        assert_eq!(
            (&row["triage"], &row["rule"]),
            (&json!(triage), &json!(rule)),
            "{channel}"
        );
    }
    let bad = "rules:\n  - {name: bad, when: {team: yes-please}, triage: fyi}\n";
    fs::write(&path, bad).unwrap();
    let Err(error) = feed::rules(&root) else {
        panic!("a bad team value is accepted");
    };
    assert!(
        format!("{error:?}").contains("team is true or false"),
        "{error:?}"
    );
}

#[test]
fn teammate_events_are_never_noise() {
    let f = fixture();
    let root = root_in(&f.home, "team");
    fs::create_dir_all(root.join("work/feed")).unwrap();
    fs::write(
        root.join("work/feed-rules.yaml"),
        "rules:\n  - {name: chatter, when: {source: slack, kind: message}, triage: noise}\n",
    )
    .unwrap();
    team::add(&root, "Sam Lee", "U0SAM", "Sam@Example.com", "samlee").unwrap();
    team::add(&root, "Max", "U0MAX", "", "").unwrap();
    let rules = feed::rules(&root).unwrap();
    let roster = feed::roster(&root).unwrap();
    let event = |extra: Value| {
        let mut item = json!({"id": "slack:C1:1", "source": "slack", "kind": "message",
                              "at": "2026-10-21T14:00:00Z", "title": "message", "actor": "other"});
        for (key, value) in extra.as_object().unwrap() {
            item[key] = value.clone();
        }
        feed::analyze(&item, &rules, "", None, &roster)
    };
    for (extra, mates) in [
        (
            json!({"actor_id": "U0SAM", "text": "shipping today"}),
            json!(["Sam Lee"]),
        ),
        (
            json!({"actor_id": "U0ANA", "text": "ping <@U0SAM>"}),
            json!(["Sam Lee"]),
        ),
        (
            json!({"text": "@samlee can you review?"}),
            json!(["Sam Lee"]),
        ),
        (json!({"text": "ask Sam Lee"}), json!(["Sam Lee"])),
        (json!({"text": "ask Max"}), json!(["Max"])),
        (
            json!({"actor": "bot", "actor_id": "U0MAX", "text": "deploy"}),
            json!(["Max"]),
        ),
        (
            json!({"actor": "bot", "text": "Max merged a PR"}),
            json!([]),
        ),
        (json!({"text": "Sam Leeds called"}), json!([])),
        (json!({"text": "raise max retries"}), json!([])),
        (json!({"text": "mail sam@example.com"}), json!([])),
        (json!({"text": "lunch?"}), json!([])),
    ] {
        let row = event(extra.clone());
        let named = mates != json!([]);
        assert_eq!(row["team"], mates, "{extra}");
        let triage = if named { "fyi" } else { "noise" };
        assert_eq!(row["triage"], triage, "{extra}");
        let rule = if named { "teammate" } else { "chatter" };
        assert_eq!(row["rule"], rule, "{extra}");
    }

    // A roster edit re-reads the kept events.
    let kept = event(json!({"actor_id": "U0ANA", "text": "the plan is in the doc"}));
    fs::write(root.join("work/feed/events.jsonl"), format!("{kept}\n")).unwrap();
    fs::write(
        root.join("work/feed/originals.jsonl"),
        "{\"id\": \"slack:C1:1\", \"at\": \"2026-10-21T14:00:00Z\", \"text\": \"the plan is in the doc\"}\n",
    )
    .unwrap();
    let triage = || {
        feed::retriage(&root).unwrap();
        feed::load(&root).unwrap()[0]["triage"].clone()
    };
    assert_eq!(triage(), "noise");
    team::add(&root, "Ana Ruiz", "U0ANA", "", "").unwrap();
    assert_eq!(triage(), "fyi");
    team::remove(&root, "ana ruiz").unwrap();
    assert_eq!(triage(), "noise");
}

#[test]
fn a_long_term_goal_raises_only_the_gaps_it_names() {
    let f = fixture();
    let root = root_in(&f.home, "gaps");
    let at = DateTime::parse_from_rfc3339("2026-10-21T09:00:00+00:00").unwrap();
    let gaps = || -> BTreeMap<String, (f64, bool)> {
        let found = promo::assess("generic-swe", "senior", &at).unwrap();
        promo::gaps(&found)
            .into_iter()
            .map(|gap| (gap.id, (gap.priority, gap.goal)))
            .collect()
    };
    let before = gaps();
    let goal = "long_term:\n- {text: \"Lead the platform's technical design reviews this year\"}\n";
    fs::write(root.join("goals.yaml"), goal).unwrap();
    let after = gaps();
    assert!(after["design"].1, "a goal that names design raises it");
    assert!(
        after.values().any(|(_, named)| !named),
        "the goal names all"
    );
    assert_eq!(after.len(), before.len());
    for (id, (priority, named)) in &after {
        let boost = if *named { promo::GOAL_BOOST } else { 1.0 };
        let want = (before[id].0 * boost * 1000.0).round() / 1000.0;
        assert!((priority - want).abs() < 1e-9, "{id}: {priority} != {want}");
    }
}
