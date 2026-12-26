//! Recorded Python answers for the Part D unit test map (#2088).
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
mod port_home;

use common::{base, repo, Setup};
use serde_json::{json, Value};
use std::process::Command;

const NOW: &str = "2026-12-07T10:00:00";
const SWITCH: &str = "out/reports/job-switch-2026-12-02.json";
const CENTER: &str = "/api/jobs/search";

#[test]
fn switch_checks_keep_bad_rows_and_name_each_problem() {
    common::strict_here(NOW);
    let fit = json!({"pay": 2, "ai": 2, "dev": 1, "world": 1, "remote": 2});
    let clean = json!({
        "version": 1,
        "companies": [
            {"company":"Fabrikam","fit":fit,"canada":"yes","canada_url":"https://jobs.example.com/f"},
            {"company":"Contoso","fit":fit,"canada":"region","canada_url":"https://jobs.example.com/c"},
            {"company":"Litware","fit":fit,"canada":"ask"},
            {"company":"Proseware","fit":fit,"canada":"no"}
        ],
        "weeks": [{"week":1,"date":"2026-12-07","hours":5},{"week":2,"date":"2026-12-14","hours":5}],
        "loop_coverage":{"system_design":[1],"behavioral":[2],"deep_dive":[1,2]},
        "learning_rules":[{"rule":"Space each topic","cite":"A cited study","source":"https://rules.example.com/spacing"}],
        "measures":[
            {"metric":"Study hours per week","baseline":"0 h","target":"5 h","pivot":"under 3 h","command":"careerbrew jobs metric hours-week"},
            {"metric":"Weekly page","baseline":"none","target":"read weekly","pivot":"missed 2 weeks","command":"careerbrew jobs week --json"}
        ]
    });
    let mut proof = clean.clone();
    proof["companies"][0]["canada_url"] = json!("http://jobs.example.com/CANARYPROOF");
    proof["companies"][1]
        .as_object_mut()
        .unwrap()
        .remove("canada_url");
    proof["companies"].as_array_mut().unwrap().push(json!({
        "company":"Northwind","fit":fit,"canada":"yes","canada_url":"javascript:alert(1)"
    }));
    let mut weeks = clean.clone();
    weeks["loop_coverage"] =
        json!({"system_design":[1,"2"],"behavioral":["1","2"],"deep_dive":[1.5,true,2]});
    let mut measures = clean.clone();
    measures["measures"] = [
        ("careerbrew jobs metric hours-week", "under 2"),
        ("careerbrew jobs week --json", "missed 2 weeks"),
        ("outside-command", "change the drill"),
        ("careerbrew jobs metric not-a-metric", "under 2"),
        ("careerbrew jobs metric hours-week; outside-command", "under 2"),
        ("careerbrew jobs not-a-command", "under 2"),
        ("careerbrew jobs", "under 2"),
        ("careerbrew jobs metric --help", "under 2"),
        ("careerbrew 'unclosed", "under 2"),
        ("careerbrewx jobs metric hours-week", "under 2"),
        ("careerbrew jobs metric mock-score", "under 2"),
        ("careerbrew jobs metric design-docs --json", "under 2"),
        ("careerbrew jobs metric drill-score --json", "under 2"),
    ]
    .into_iter()
    .map(|(command, pivot)| json!({"metric":"m","baseline":"0","target":"3","pivot":pivot,"command":command}))
    .collect();

    for (id, file) in [
        ("clean", clean),
        ("proof", proof),
        ("weeks", weeks),
        ("measures", measures),
    ] {
        let raw = file.to_string();
        let home = oracle::prepare_setup(&Setup {
            id,
            cli: &[],
            files: vec![(".plaintext", ""), (SWITCH, &*raw.clone().leak())].leak(),
        });
        let fields = |body: &Value| {
            let switch = &body["switch"];
            json!({
                "problems": switch["problems"],
                "plan_problems": switch["plan_problems"],
                "ranked": port_home::column(&switch["ranked"], "company"),
                "excluded": port_home::column(&switch["excluded"], "company"),
                "coverage_weeks": switch["loop_coverage"].as_array().unwrap().iter()
                    .map(|row| row["weeks"].clone()).collect::<Vec<_>>(),
                "measure_commands": port_home::column(&switch["measures"], "command"),
            })
        };
        let expected = oracle::answer(id, oracle::start(&home, &["GET", CENTER]), || {
            let mut cmd = Command::new(repo().join(".venv/bin/python"));
            base(&mut cmd, &home);
            let output = cmd.args(["-c", "import json; from careerbrew.server import job_search; print(json.dumps(job_search()))"]).output().unwrap();
            assert!(output.status.success(), "{id}: {output:?}");
            fields(&serde_json::from_slice(&output.stdout).unwrap())
        });
        let native =
            port_home::Home::new(&[("settings.yaml", "timezone: Etc/UTC\n"), (SWITCH, &raw)]);
        let (status, body) = native.get(NOW, CENTER).expect("served natively");
        assert_eq!(status, 200, "{id}: {body}");
        assert_eq!(fields(&body), expected, "{id}");
    }
}

#[test]
fn a_saved_impact_answers_the_question_about_shipped_work() {
    common::strict_here(NOW);
    let result = (
        "day/2026-12-07.jsonl",
        concat!(
            r#"{"id":"pr:1","at":"2026-12-07T09:00:00","kind":"pr","title":"Retry failed synthetic exports","url":"https://example.com/pr/1"}"#,
            "\n"
        ),
    );
    for (id, evidence, answered) in [
        ("impact-asked", "https://example.com/pr/2", false),
        ("impact-answered", "https://example.com/pr/1", true),
    ] {
        let task = format!("tasks:\n- id: t001\n  title: Cut synthetic support workload\n  status: open\n  impact: 3\n  urgency: 3\n  estimate_h: 1\n  measured_impact: {{result: failed exports 40 to 3 per day, evidence: ['{evidence}']}}\n");
        let files = vec![
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nquestions_per_day: 10\n",
            ),
            result,
            ("work/tasks.yaml", &*task.leak()),
        ];
        let mut home = oracle::prepare_setup(&Setup {
            id,
            cli: &[],
            files: files.leak(),
        });
        common::native_checkout(&mut home);
        let (got, _) = oracle::compare_live(&home, &["day", "inbox"], true, id);
        assert_eq!(got.code, Some(0), "{id}: {got:?}");
        assert_eq!(got.stdout.contains("impact-"), !answered, "{id}: {got:?}");
    }
}

#[test]
fn a_saved_question_limit_fills_by_feedback_weight() {
    common::strict_here(NOW);
    let results = concat!(
        "{\"id\":\"r1\",\"kind\":\"pr\",\"title\":\"Unanswered synthetic change\"}\n",
        "{\"id\":\"r2\",\"kind\":\"jira\",\"title\":\"Answered synthetic change\"}\n",
    );
    let decisions = r#"{"items":[
        {"id":"dismissed-1","type":"question","kind":"impact","status":"dismissed","decided_at":"2026-12-04T10:00:00Z","data":{"source":"github"}},
        {"id":"dismissed-2","type":"question","kind":"impact","status":"dismissed","decided_at":"2026-12-05T10:00:00Z","data":{"source":"github"}},
        {"id":"answered-1","type":"question","kind":"impact","status":"answered","decided_at":"2026-12-05T11:00:00Z","data":{"source":"jira"}}
    ]}"#;
    let wanted = careerbrew_vault::helpers::digest(&[
        careerbrew_vault::canon::Canon::Str("impact".into()),
        careerbrew_vault::canon::Canon::Str("r2".into()),
    ])
    .unwrap();
    for (id, count, settings) in [
        (
            "questions-negative",
            0,
            "timezone: Etc/UTC\nquestions_per_day: -1\n",
        ),
        (
            "questions-zero",
            0,
            "timezone: Etc/UTC\nquestions_per_day: 0\n",
        ),
        (
            "questions-one",
            1,
            "timezone: Etc/UTC\nquestions_per_day: 1\n",
        ),
    ] {
        let mut home = oracle::prepare_setup(&Setup {
            id,
            cli: &[],
            files: vec![
                (".plaintext", ""),
                ("settings.yaml", settings),
                ("day/2026-12-07.jsonl", results),
                ("day/inbox.json", decisions),
            ]
            .leak(),
        });
        common::native_checkout(&mut home);
        let (got, _) = oracle::compare_live(&home, &["day", "inbox"], true, id);
        assert_eq!(got.code, Some(0), "{got:?}");
        assert_eq!(got.stdout.matches("impact-").count(), count, "{got:?}");
        if count == 1 {
            assert!(
                got.stdout.contains(&format!("impact-{}", &wanted[..8])),
                "{got:?}"
            );
        }
    }
}
