//! Compare the public guide and study focus for the same synthetic loops.
#[path = "common/interview_text.rs"]
mod interview_text;
use careerbrew_teacher::{
    goals,
    interview::{self, KnowledgeLoops},
    seams::Seams,
    Ctx,
};
use careerbrew_vault::{canon::Canon, transfer::Context};
use serde_json::{json, Value};
use std::{env, fs, path::Path, process::Command};

fn guide(root: &Path, id: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .env_clear()
        .env("HOME", root.parent().unwrap())
        .env("CAREERBREW_HOME", root)
        .env("CAREERBREW_EXTRA_KNOWLEDGE", "0")
        .env("CAREERBREW_EVENTS", "off")
        .env("DO_NOT_TRACK", "1")
        .env("PATH", root.join("empty-bin"))
        .args(["interview", id, "--show"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{id}");
    String::from_utf8(output.stdout).unwrap()
}

fn focus(ctx: &Ctx, id: &str) -> Value {
    goals::focus(
        ctx,
        Some(&json!({"kind":"interview","title":"Onsite","company":id})),
    )
    .unwrap()
}

fn shared_text_mentions(value: &Canon, names: &regex::Regex) -> bool {
    match value {
        Canon::Str(text) => names.is_match(text),
        Canon::List(items) => items.iter().any(|item| shared_text_mentions(item, names)),
        Canon::Map(fields) => fields.iter().any(|(key, value)| {
            let metadata = matches!(key, Canon::Str(k) if matches!(
                k.as_str(), "id" | "sources" | "source" | "url" | "link"
            ));
            !metadata && shared_text_mentions(value, names)
        }),
        _ => false,
    }
}

fn check_catalog(vault: &Context, base: &Path) {
    let mut names = Vec::new();
    let mut lengths = Vec::new();
    for file in interview::company_files(base).unwrap() {
        let row = interview::yaml_map(vault, &file).unwrap();
        let name = interview::text_or(&row, "name", "").unwrap();
        assert!(!name.is_empty());
        names.push(name);
        if let Some(steps) = interview::loop_steps(&row) {
            if !steps.is_empty() {
                lengths.push(steps.len());
            }
        }
    }
    let bad = format!("Ask {} about this round.", names[0]);
    let names = regex::Regex::new(&format!(
        r"(?i)\b(?:{})\b",
        names
            .iter()
            .map(|s| regex::escape(s))
            .collect::<Vec<_>>()
            .join("|")
    ))
    .unwrap();
    let catalog = interview::yaml_map(vault, &base.join("interview/steps.yaml")).unwrap();
    let Some(Canon::Map(steps)) = interview::get(&catalog, "steps") else {
        panic!("missing shared steps")
    };
    assert!(!steps.is_empty());
    // Positive control: the same check must catch a planted company in a nested tip.
    let planted = Canon::List(vec![Canon::Map(vec![(
        Canon::Str("text".into()),
        Canon::Str(bad),
    )])]);
    assert!(shared_text_mentions(&planted, &names));
    for (id, step) in steps {
        assert!(
            !shared_text_mentions(step, &names),
            "company in shared step {id:?}"
        );
    }
    lengths.sort_unstable();
    let n = lengths.len();
    let middle_sum = lengths[(n - 1) / 2] + lengths[n / 2];
    let patterns = interview::patterns(vault, base).unwrap();
    let default = interview::default_loop(&patterns, 3);
    assert!(
        2 * default.len() <= middle_sum,
        "{default:?} exceeds median of {lengths:?}"
    );
}

// A short catalog must not cost a candidate a whole kind of practice (#784).
fn check_short_loops(vault: &Context, base: &Path) {
    let companies = base.join("companies");
    fs::create_dir_all(&companies).unwrap();
    fs::write(base.join("strategy.yaml"), "{}\n").unwrap();
    for (i, extra) in [
        "",
        "",
        "",
        "  - step: recruiter-screen\n",
        "  - step: system-design\n",
    ]
    .iter()
    .enumerate()
    {
        fs::write(
            companies.join(format!("sample-{i}.yaml")),
            format!("id: sample-{i}\ncomplete: true\nloop:\n  - step: coding-onsite\n  - step: behavioral\n{extra}"),
        ).unwrap();
    }
    let pt = interview::patterns(vault, base).unwrap();
    assert_eq!(pt.median_length, Some(2));
    assert_eq!(
        interview::default_loop(&pt, 3),
        [
            "coding-onsite",
            "system-design",
            "behavioral",
            "offer-negotiation"
        ]
    );
    assert_eq!(
        interview::default_loop(&pt, 2),
        ["coding-onsite", "behavioral", "offer-negotiation"]
    );
    let partial = ["recruiter-screen".to_owned(), "system-design".to_owned()];
    assert_eq!(
        interview::uncovered(&pt, &partial, 3),
        ["coding-onsite", "behavioral"]
    );
    assert_eq!(
        interview::uncovered(&pt, &["pair-programming".to_owned()], 3),
        ["system-design", "behavioral"]
    );
    // Partial research still contributes to step frequencies, but a lone
    // recruiter call must not reduce the median of the five complete loops.
    for i in 0..6 {
        fs::write(
            companies.join(format!("partial-{i}.yaml")),
            format!("id: partial-{i}\nloop:\n  - step: recruiter-screen\n"),
        )
        .unwrap();
    }
    assert_eq!(
        interview::patterns(vault, base).unwrap().median_length,
        Some(2)
    );
}

// One test owns this binary's environment for the plugin and goal readers.
#[test]
fn only_study_focus_fills_the_gaps_in_a_partial_loop() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("records");
    let plugin = home.join("rounds");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&plugin).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    env::set_var("HOME", &home);
    env::set_var("CAREERBREW_HOME", &root);
    env::set_var("CAREERBREW_KEY_FILE", home.join("keys/backup.key"));
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("CAREERBREW_EXTRA_KNOWLEDGE", "0");
    fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: sample-rounds\nversion: 1.0.0\nprovides: {knowledge: company-rounds.yaml}\n",
    )
    .unwrap();
    // Each original case adds one company to the base catalog. Pooling all
    // three would change the frequencies used to build the default loop.
    let install = |id: &str, name: &str, extra: &str| {
        let contents = format!("id: {id}\nname: {name}\nloop:\n  - step: recruiter-screen\n  - step: system-design\n{extra}");
        fs::write(plugin.join("company-rounds.yaml"), contents).unwrap();
        careerbrew_setup::plugins::add(&plugin, false).unwrap();
    };
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let base = repo.join("knowledge");
    let mut seams = Seams::synthetic(&repo).unwrap();
    seams.loops = Box::new(KnowledgeLoops { base: base.clone() });
    let ctx = Ctx::from_env(&repo, seams).unwrap();
    let vault = Context::from_env().unwrap();
    check_catalog(&vault, &base);
    check_short_loops(&vault, &home.join("short-loops"));
    let partial = "sample-partial";
    install(partial, partial, "");
    let sourced = ["recruiter-screen", "system-design"];
    let (_, known, steps) = interview::loop_for(&vault, &base, partial, 3).unwrap();
    assert!(known);
    assert_eq!(steps.len(), 2);
    let rounds = interview::rounds(&vault, &base, partial).unwrap();
    assert_eq!(rounds.steps, sourced);
    assert!(!rounds.uncovered.is_empty());
    let plan = focus(&ctx, partial);
    assert_eq!(plan["loop"], json!(sourced));
    for activity in ["exercise", "system-design", "behavioural"] {
        assert!(plan["activities"]
            .as_array()
            .unwrap()
            .contains(&json!(activity)));
    }
    let text = guide(&root, partial);
    assert!(text.contains("Partial loop: the sources name no coding or behavioral round."));
    assert_eq!(
        text.lines()
            .filter(|line| line.starts_with("## ")
                && line[3..].starts_with(|c: char| c.is_ascii_digit()))
            .count(),
        2
    );

    for (id, extra, activities) in [
        (
            "sample-complete",
            "complete: true\n",
            json!(["system-design", "cards", "mistakes"]),
        ),
        (
            "sample-full",
            "  - step: coding-onsite\n  - step: behavioral\n",
            json!([
                "exercise",
                "system-design",
                "behavioural",
                "cards",
                "mistakes"
            ]),
        ),
    ] {
        install(id, id, extra);
        let rounds = interview::rounds(&vault, &base, id).unwrap();
        assert!(rounds.uncovered.is_empty());
        assert!(!guide(&root, id).contains("Partial loop"));
        assert_eq!(focus(&ctx, id)["activities"], activities);
    }
    let patterns = interview::patterns(&vault, &base).unwrap();
    let steps = ["recruiter-screen", "coding-onsite", "behavioral"].map(String::from);
    assert!(interview::uncovered(&patterns, &steps, 2).is_empty());
    assert_eq!(
        interview::uncovered(&patterns, &steps, 3),
        ["system-design"]
    );

    install(
        "sample-web",
        "sample-web",
        "complete: true\naliases: [Sample Relay Ltd.]\n",
    );
    let state = careerbrew_web::server::State::new(
        vault,
        8765,
        Some("synthetic".into()),
        repo.join("web/dist"),
    );
    let recorded_detail = |route: &str| -> Value {
        let now = detail(&state, route);
        serde_json::from_str(&interview_text::recorded(&now.to_string())).unwrap()
    };
    let expected = include_str!("fixtures/web_interview_alias.json");
    assert_eq!(
        recorded_detail("/api/interviews/Sample-Relay"),
        serde_json::from_str::<Value>(expected).unwrap()
    );

    install(
        "équipe-relay",
        "Équipe Relay",
        "complete: true\naliases: [Équipe des Routes Ltd.]\n",
    );
    fs::create_dir_all(root.join("prep")).unwrap();
    fs::write(
        root.join("prep/stale.json"),
        r#"{"équipe relay":{"reason":"Synthetic loop changed"}}"#,
    )
    .unwrap();
    fs::write(
        root.join("prep/équipe-relay.json"),
        r#"{"runs":[{"score":73}]}"#,
    )
    .unwrap();
    let expected: Value =
        serde_json::from_str(include_str!("fixtures/web_interview_unicode.json")).unwrap();
    for (route, body) in expected.as_object().unwrap() {
        let mut body = body.clone();
        // Intentional difference (#784): a step that half of the companies or
        // fewer use is not in the typical order.
        if route == "/api/interviews" {
            let share = body["patterns"]["step_share"].clone();
            let order = body["patterns"]["typical_order"].as_array_mut().unwrap();
            order.retain(|step| share[step.as_str().unwrap()].as_f64().unwrap() > 0.5);
        }
        assert_eq!(recorded_detail(route), body, "{route}");
    }
    let case: Value =
        serde_json::from_str(include_str!("fixtures/web_interview_ambiguous.json")).unwrap();
    for (name, content) in case["files"].as_object().unwrap() {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content.as_str().unwrap()).unwrap();
    }
    env::set_var("CAREERBREW_EVENTS", "on");
    let (status, answer) = detail_response(&state, case["route"].as_str().unwrap());
    assert_eq!(json!(status), case["status"]);
    assert_eq!(answer, case["answer"]);
    let text = fs::read_to_string(root.join("logs/events.jsonl")).unwrap();
    let mut event: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    for key in ["ts", "ms", "v"] {
        event.as_object_mut().unwrap().remove(key);
    }
    assert_eq!(event, case["event"]);
    for (name, content) in case["files"].as_object().unwrap() {
        assert_eq!(
            fs::read_to_string(root.join(name)).unwrap(),
            content.as_str().unwrap()
        );
    }
}

fn detail(state: &careerbrew_web::server::State, path: &str) -> Value {
    let (status, answer) = detail_response(state, path);
    assert_eq!(status, 200, "{answer}");
    answer
}

fn detail_response(state: &careerbrew_web::server::State, path: &str) -> (u16, Value) {
    let request = careerbrew_web::http::Request {
        method: "GET".into(),
        target: path.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:8765".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
        ],
        http09: false,
    };
    let careerbrew_web::server::Outcome::Answer(answer) = state.handle(&request, b"") else {
        panic!("{path} handed over");
    };
    (answer.status, serde_json::from_slice(&answer.body).unwrap())
}
