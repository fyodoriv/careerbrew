#[path = "support/oracle.rs"]
mod oracle;
#[path = "support/repository_gate.rs"]
mod repository_gate;
use std::{
    fs,
    os::unix::fs::symlink,
    path::Path,
    process::{Command, Output},
};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

mod skill_descriptions {
    use super::*;
    use careerbrew_setup::{value, workflow};
    use std::collections::{BTreeMap, BTreeSet};

    fn descriptions() -> BTreeMap<String, String> {
        let inventory = workflow::repository(root()).unwrap();
        assert!(inventory.problems.is_empty(), "{:?}", inventory.problems);
        inventory
            .entries
            .into_iter()
            .filter(|entry| entry.kind == workflow::Kind::Skill)
            .map(|entry| {
                let text = fs::read_to_string(&entry.path).unwrap();
                let (front, _) = text
                    .strip_prefix("---\n")
                    .unwrap()
                    .split_once("\n---\n")
                    .unwrap();
                let header = value::yaml_read(front).unwrap();
                let name = entry
                    .path
                    .parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap();
                let description = header["description"].as_str().unwrap_or_default().trim();
                assert!(!description.is_empty(), "{name}: missing description");
                (name.to_owned(), description.to_owned())
            })
            .collect()
    }

    #[test]
    fn fit_the_host_list() {
        let skills = descriptions();
        let lengths = skills
            .iter()
            .map(|(name, text)| (text.chars().count(), name));
        let (longest, name) = lengths.clone().max().unwrap();
        let total: usize = lengths.map(|(length, _)| length).sum();
        println!(
            "{} descriptions, longest {name} ({longest}), total {total}",
            skills.len()
        );
        assert!(longest <= 250, "{name}: {longest} characters exceeds 250");
        assert!(total <= 10_000, "{total} characters exceeds 10000");
    }

    fn words(text: &str) -> BTreeSet<String> {
        const STOP: &[&str] = &[
            "a", "an", "and", "around", "at", "for", "from", "how", "i", "in", "into", "is", "me",
            "my", "of", "on", "our", "should", "the", "this", "to", "what", "when", "which",
            "with", "why", "did", "do", "could", "across", "during", "each", "using",
        ];
        text.split(|c: char| !c.is_alphanumeric())
            .map(str::to_lowercase)
            .filter(|word| !word.is_empty() && !STOP.contains(&word.as_str()))
            .collect()
    }

    #[test]
    fn match_plain_requests() {
        // Best practices loads for every request. Each other skill gets a direct request.
        let cases = [
            ("ai-lessons", "Teach me AI engineering in short lessons."),
            ("bet-options", "How could this project earn income?"),
            (
                "browser-research",
                "Check the latest interview policies in a browser.",
            ),
            (
                "card-explainer",
                "Improve the explanations on my flashcards.",
            ),
            (
                "card-refresh",
                "Clean up my deck and merge duplicate cards.",
            ),
            ("career-gains", "Did this tool get me a recruiter reply?"),
            ("career-ops", "Tailor my CV to this posting."),
            (
                "company-research",
                "Add this company to the interview guides.",
            ),
            (
                "company-shortlist",
                "Which companies match my remote and pay requirements?",
            ),
            (
                "corporate-plugin",
                "Build our company plugin with the promotion ladder.",
            ),
            ("corporate-setup", "Set up my work laptop and connect Jira."),
            (
                "day-planner",
                "Rank my tasks and plan my day around meetings.",
            ),
            ("day-watch", "Pause the background watcher during my call."),
            (
                "decision-round",
                "Help me decide what to do with stalled items.",
            ),
            (
                "inbox-triage",
                "Check my job emails for recruiter messages.",
            ),
            ("indie", "Run my indie day and measure my income bets."),
            (
                "interview-coach",
                "Prepare me for an interview at this company.",
            ),
            (
                "interview-drill",
                "Give me a mock interview and grade my answer.",
            ),
            ("job-hunt", "Find me a job and rank the openings."),
            (
                "job-market",
                "Compare pay and demand for this role across cities.",
            ),
            ("learn-project", "Teach me this project with quizzes."),
            ("linkedin-profile", "Write my LinkedIn Experience section."),
            ("linkedin-search", "Read my saved jobs on LinkedIn."),
            ("live-feed", "Run the live feed and triage new events."),
            (
                "meeting-deck",
                "Make slides for this meeting with speaker notes.",
            ),
            ("meeting-invite", "Turn this thread into a meeting invite."),
            ("notion-import", "Import my career pages from Notion."),
            ("privacy-guard", "Why did the leak check block my commit?"),
            (
                "profession-switch",
                "Is a change of profession realistic for me?",
            ),
            ("project-explainer", "Explain this project and write a PRD."),
            (
                "project-push",
                "Push this project forward and fix review comments.",
            ),
            (
                "promo-research",
                "Research promotion criteria and import our ladder.",
            ),
            ("start-session", "Start careerbrew and show what is due."),
            (
                "study-plan",
                "What should I study each week to close skill gaps?",
            ),
            (
                "switch-strategy",
                "Plan my job switch and compare strategies.",
            ),
            ("teacher", "Improve the teacher using my feedback."),
            ("weekly-review", "Run a weekly review of my outcomes."),
            ("work-companion", "Log this win as promotion evidence."),
            ("work-day", "Start my day and run the work steps."),
            ("work-plan", "Run the plan with workers across repos."),
        ];
        let skills: BTreeMap<_, _> = descriptions()
            .into_iter()
            .map(|(name, text)| (name, words(&text)))
            .collect();
        let mut misses = Vec::new();
        for (skill, sentence) in cases {
            let request = words(sentence);
            let score = |terms: &BTreeSet<String>| request.intersection(terms).count();
            let own = score(&skills[&format!("careerbrew-{skill}")]);
            let (best, name) = skills
                .iter()
                .map(|(name, terms)| (score(terms), name))
                .max()
                .unwrap();
            if own < 2 || own < best {
                misses.push(format!(
                    "{sentence} -> {skill} ({own}), best {name} ({best})"
                ));
            }
        }
        println!(
            "{}/{} requests matched",
            cases.len() - misses.len(),
            cases.len()
        );
        assert!(
            cases.len() >= 40 && misses.is_empty(),
            "{}",
            misses.join("\n")
        );
    }
}

fn compare(repo: &Path, ok: bool) {
    compare_in(repo, repo, ok);
}

/// Compare in `repo`; recorded paths are relative to `base` (the repo or a
/// folder that holds it and the files a case puts outside it).
/// On a synthetic repo the native output must equal what the retired
/// `scripts/check-stories.py` printed (`fixtures/oracle`), directly and as
/// the gate's `stories` step; on this repo the check must pass.
fn compare_in(repo: &Path, base: &Path, ok: bool) -> Output {
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_check-stories"))
            .current_dir(repo)
            .output()
            .unwrap()
    };
    if repo == root() {
        let result = run();
        assert_eq!(result.status.success(), ok, "{result:?}");
        return result;
    }
    let reference = oracle::expected("check_stories", base);
    assert_eq!(reference.status.success(), ok, "{reference:?}");
    repository_gate::compare(repo, "stories", false, &reference);
    let result = run();
    assert_eq!(
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&reference.stdout),
        "{:?}",
        result.stderr
    );
    assert_eq!(result.status, reference.status);
    assert_eq!(result.stderr, reference.stderr);
    result
}

fn write(repo: &Path, file: &str, text: &str) {
    let path = repo.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text.replace("\\x60", "\x60")).unwrap();
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    write(repo, "web/src/router.ts", r#"label: "Today""#);
    write(repo, "config/goals.yaml", "metrics: {}");
    write(repo, "tests/e2e/us-01-example.sh", "");
    write(
        repo,
        "skills/careerbrew-example/SKILL.md",
        "<!-- careerbrew:dual-host-shared-memory -->\ncareerbrew where docs/agent-hosts.md",
    );
    write(
        repo,
        "docs/user-stories.md",
        r#"## US-01: Example
- **Mode**: platform
- **Host contract**: dual-host-shared-memory
- **As** a user, **I want** an example, **so that** it helps.
- **Acceptance criteria**:
  - Given one, when two, then three.
  - Given four, when five, then six.
- **Metric**: things. **Target**: 1.
- **Skill**: \x60skills/careerbrew-example\x60
- **Web views**: Today
| tests/e2e/us-01-example.sh |
"#,
    );
    dir
}

#[test]
fn tracked_stories() {
    compare(root(), true)
}

#[test]
fn approved_widths_named_and_dynamic() {
    let dir = fixture();
    let repo = dir.path();
    compare(repo, false);
    let spec = "web/visual/us-01-example.spec.ts";
    write(repo, spec, "await shot(page, 'plan');");
    compare(repo, false);
    for width in ["desktop", "phone"] {
        write(
            repo,
            &format!("web/visual/__screenshots__/us-01-example.spec.ts/plan-{width}-linux.png"),
            "synthetic",
        );
        compare(repo, width == "phone");
    }
    write(repo, spec, "await shot(page, name);");
    compare(repo, true);
    fs::remove_file(
        repo.join("web/visual/__screenshots__/us-01-example.spec.ts/plan-phone-linux.png"),
    )
    .unwrap();
    compare(repo, false);
    fs::remove_file(repo.join(spec)).unwrap();
    compare(repo, false);
}

#[test]
fn story_requirements_and_workflow_boundary() {
    let dir = fixture();
    let repo = dir.path();
    let story = "docs/user-stories.md";
    let text = fs::read_to_string(repo.join(story)).unwrap();
    for (value, ok) in [
        ("none", true),
        ("none (web app only)", true),
        ("none\nweb app", false),
        ("Missing", false),
    ] {
        write(repo, story, &text.replace("Today", value));
        compare(repo, ok);
    }
    write(repo, story, "## US-01: Example\n");
    compare(repo, false);
    write(repo, story, &text.replace("Today", "none"));
    fs::remove_file(repo.join("tests/e2e/us-01-example.sh")).unwrap();
    compare(repo, false);
    write(
        repo,
        "Agentfile.yaml",
        "commands: [./cmd.md]\nskillDirectories: []",
    );
    write(repo, "cmd.md", "AskUserQuestion");
    compare(repo, false);
    let other = tempfile::tempdir().unwrap();
    write(other.path(), "other.md", "unreachable");
    fs::remove_file(repo.join("cmd.md")).unwrap();
    symlink(other.path().join("other.md"), repo.join("cmd.md")).unwrap();
    compare(repo, false);
}

/// The controls of the retired `tests/unit/test_check_stories.py` (US-75 and
/// the agent-host contract), on its one-story repo. A file a case puts
/// outside the repo is unreadable, so a check that read it would print
/// another line than the recorded one.
mod unit_controls {
    use super::{compare_in, symlink, write};
    use std::{fs, os::unix::fs::PermissionsExt, path::Path};

    const NONE: &str = "- **Web views**: none\n";
    const TODAY: &str = "- **Web views**: Today\n";
    const BOTH: [&str; 2] = ["plan-desktop-linux.png", "plan-phone-linux.png"];
    const BODY: &str =
        "<!-- careerbrew:dual-host-shared-memory -->\nUse careerbrew where, then docs/agent-hosts.md.\n";
    const MARKED: &str =
        "<!-- careerbrew:dual-host-shared-memory -->\ncareerbrew where; docs/agent-hosts.md\n";
    const FIX: &str = "(fix: draw it with `gh workflow run visual-pictures.yml --ref <branch>`, then `scripts/visual-pictures.sh fetch <run-id>`, and review it)";

    type Specs<'a> = &'a [(&'a str, &'a [&'a str])];

    fn story(title: &str, extra: &str, web: &str) -> String {
        format!("# User stories\n\n## US-01: {title}\n\n- **Mode**: platform\n- **Host contract**: dual-host-shared-memory\n- **As** a user, **I want** a thing, **so that** it helps.\n- **Acceptance criteria**:\n  - Given one, when two, then three.\n  - Given four, when five, then six{extra}.\n- **Metric**: things. **Target**: 1.\n- **Skill**: `skills/careerbrew-start-session`\n{web}\n| Case | Test | Log event |\n|---|---|---|\n| happy | `tests/e2e/us-01-thing.sh` | `cli.run` |\n")
    }

    fn build(dir: &Path, title: &str, extra: &str, web: &str, specs: Specs) {
        write(dir, "docs/user-stories.md", &story(title, extra, web));
        write(dir, "skills/careerbrew-start-session/SKILL.md", BODY);
        write(dir, "config/goals.yaml", "metrics: {}\n");
        write(dir, "tests/e2e/us-01-thing.sh", "# US-01\n");
        write(dir, "web/src/router.ts", "{ id: \"today\", label: \"Today\" },\n{ id: \"week\", label: \"Week\" },\n{ id: \"jobs\", label: \"Job hunt\" },\n");
        let shots = dir.join("web/visual/__screenshots__");
        fs::create_dir_all(&shots).unwrap();
        for (spec, pictures) in specs {
            let test = "test(\"x\", async () => { await shot(page, \"plan\"); });\n";
            write(dir, &format!("web/visual/{spec}"), test);
            fs::create_dir_all(shots.join(spec)).unwrap();
            for picture in *pictures {
                fs::write(shots.join(spec).join(picture), b"png").unwrap();
            }
        }
    }

    /// A fresh one-story repo in `<tmp>/repo`, changed by `edit(repo, tmp)`;
    /// returns the native stdout after the comparison.
    fn case(
        title: &str,
        extra: &str,
        web: &str,
        specs: Specs,
        ok: bool,
        edit: impl FnOnce(&Path, &Path),
    ) -> String {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        build(&repo, title, extra, web, specs);
        edit(&repo, tmp.path());
        String::from_utf8(compare_in(&repo, tmp.path(), ok).stdout).unwrap()
    }

    fn plain(ok: bool, edit: impl FnOnce(&Path, &Path)) -> String {
        case("Plan", "", NONE, &[], ok, edit)
    }

    fn line_with(out: &str, parts: &[&str]) -> bool {
        out.lines().any(|l| parts.iter().all(|p| l.contains(p)))
    }

    fn sealed(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
    }

    fn declare(repo: &Path, commands: &[&str], skills: &[&str]) {
        let skills = if skills.is_empty() {
            &["./skills"][..]
        } else {
            skills
        };
        let file = serde_json::json!({"commands": commands, "skillDirectories": skills});
        write(repo, "Agentfile.yaml", &file.to_string());
    }

    #[test]
    fn web_views_need_their_pictures() {
        let plan = [("us-01-plan.spec.ts", &BOTH[..])];
        let views = "- **Web views**: Today, Week\n";
        assert!(case("Plan", "", views, &plan, true, |_, _| {}).contains("0 problem(s)"));
        let out = case("Plan", "", TODAY, &[], false, |_, _| {});
        assert!(out.contains("US-01: web views Today but no visual test web/visual/us-01-*.spec.ts (fix: write one, then draw it"));
        for missing in BOTH {
            let kept: Vec<&str> = BOTH.into_iter().filter(|p| *p != missing).collect();
            let out = case(
                "Plan",
                "",
                TODAY,
                &[("us-01-plan.spec.ts", &kept)],
                false,
                |_, _| {},
            );
            let line = format!(
                "US-01: web/visual/us-01-plan.spec.ts has no approved picture {missing} {FIX}"
            );
            assert!(out.contains(&line), "{out}");
        }
        let darwin = ["plan-desktop-darwin.png", "plan-phone-darwin.png"];
        let out = case(
            "Plan",
            "",
            TODAY,
            &[("us-01-plan.spec.ts", &darwin)],
            false,
            |_, _| {},
        );
        for width in ["desktop", "phone"] {
            assert!(out.contains(&format!("has no approved picture plan-{width}-linux.png")));
        }
        let out = case("Plan", "", "", &[], false, |_, _| {});
        assert!(out.contains("US-01: no **Web views** (the views it shows, `all`, or `none`)"));
        let typo = "- **Web views**: Todya\n";
        let out = case("Plan", "", typo, &plan, false, |_, _| {});
        assert!(out.contains(
            "US-01: unknown web view Todya (views: Job hunt, Today, Week, Sign-in page)"
        ));
    }

    #[test]
    fn none_needs_a_reason_and_pictures_need_views() {
        let talks = ", in the web app";
        let out = case("Plan", talks, NONE, &[], false, |_, _| {});
        assert!(out.contains("US-01: says **Web views**: none but names the web app or a view; list its views, or say why in `none (...)`"));
        let reason = "- **Web views**: none (the web app only links to the CLI page)\n";
        case("Plan", talks, reason, &[], true, |_, _| {});
        plain(true, |_, _| {});
        let plan = [("us-01-plan.spec.ts", &BOTH[..])];
        let out = case("Plan", "", NONE, &plan, false, |repo, _| {
            fs::create_dir_all(repo.join("web/visual/__screenshots__/us-02-gone.spec.ts")).unwrap();
        });
        assert!(out.contains("web/visual/us-01-plan.spec.ts: US-01 says **Web views**: none (fix: list its views, or delete the spec and its pictures)"));
        assert!(out.contains("web/visual/__screenshots__/us-02-gone.spec.ts: pictures of a spec that does not exist (fix: delete the folder)"));
    }

    #[test]
    fn agent_workflows_need_the_host_contract() {
        let out = case("Future action", "", NONE, &[], false, |repo, _| {
            let path = repo.join("docs/user-stories.md");
            let text = fs::read_to_string(&path).unwrap();
            let gone = text.replace("- **Host contract**: dual-host-shared-memory\n", "");
            fs::write(path, gone).unwrap();
        });
        assert!(out.contains("Host contract"));
        for file in [
            "commands/new.md",
            "skills/careerbrew-start-session/SKILL.md",
        ] {
            let out = plain(false, |repo, _| {
                write(
                    repo,
                    file,
                    "---\ndescription: New workflow\n---\nDo work.\n",
                );
            });
            assert!(line_with(&out, &[file, "host contract"]), "{out}");
            let out = plain(false, |repo, _| {
                write(repo, file, "<!-- careerbrew:dual-host-shared-memory -->\n");
            });
            assert!(out.contains("runtime host route"), "{out}");
        }
        let long = "long".repeat(20);
        for name in ["x-reserved", long.as_str(), "MixedCase", "two--dashes"] {
            let out = plain(false, |repo, _| {
                let file = format!("commands/{name}.md");
                write(repo, &file, "<!-- careerbrew:dual-host-shared-memory -->\n");
            });
            assert!(out.contains("native-safe"), "{name}: {out}");
        }
        let out = plain(false, |repo, _| {
            write(repo, "skills/unprefixed/SKILL.md", MARKED);
        });
        assert!(out.contains("published skill namespace"));
        let out = plain(false, |repo, _| {
            let text = format!("{MARKED}Call mcp__unmapped_service__do_work.\n");
            write(repo, "commands/future.md", &text);
        });
        assert!(out.contains("unmapped host primitive"));
        for verb in ["load the", "follow the", "use the", "hand off to"] {
            let out = plain(false, |repo, _| {
                let text = format!("{MARKED}{verb} `start-session` skill.\n");
                write(repo, "commands/future.md", &text);
            });
            assert!(out.contains("unqualified sibling skill"), "{verb}: {out}");
        }
    }

    #[test]
    fn declared_sources_need_the_contract() {
        for selection in ["./entrypoints", "./entrypoints/portable.md"] {
            let out = plain(false, |repo, _| {
                write(
                    repo,
                    "entrypoints/portable.md",
                    "A workflow without the host contract.\n",
                );
                declare(repo, &[selection], &[]);
            });
            assert!(line_with(&out, &["host contract", "portable.md"]), "{out}");
        }
        for (name, body, wanted) in [
            ("unprefixed", BODY, "published skill namespace"),
            (
                "careerbrew-extra",
                "<!-- careerbrew:dual-host-shared-memory -->\nNo route.\n",
                "runtime host route",
            ),
        ] {
            let out = plain(false, |repo, _| {
                write(repo, &format!("agent-skills/{name}/SKILL.md"), body);
                declare(repo, &[], &["./skills", "./agent-skills"]);
            });
            assert!(line_with(&out, &[wanted, "agent-skills"]), "{out}");
        }
        plain(true, |repo, _| {
            write(repo, "entrypoints/selected.md", BODY);
            write(
                repo,
                "entrypoints/unselected.md",
                "Not a published workflow.\n",
            );
            declare(repo, &["./entrypoints/selected.md"], &[]);
        });
        for both_roles in [false, true] {
            let out = plain(false, |repo, _| {
                let head = "---\nname: careerbrew-role\ndescription: Synthetic role fixture\n---\n";
                let file = "custom-workflows/careerbrew-role/SKILL.md";
                write(repo, file, &format!("{head}{BODY}"));
                let skills: &[&str] = if both_roles {
                    &["./skills", "./custom-workflows"]
                } else {
                    &["./skills"]
                };
                declare(repo, &[&format!("./{file}")], skills);
            });
            assert!(
                line_with(&out, &["name is not native-safe", "SKILL.md"]),
                "{out}"
            );
        }
        for content in ["", "# comment only\n"] {
            plain(true, |repo, _| write(repo, "Agentfile.yaml", content));
        }
        for content in ["[]\n", "false\n"] {
            let out = plain(false, |repo, _| write(repo, "Agentfile.yaml", content));
            assert!(out.contains("Agentfile"), "{out}");
        }
    }

    #[test]
    fn declared_sources_never_read_outside_the_repo() {
        let out = plain(false, |repo, tmp| {
            let external = tmp.join("outside.md");
            sealed(&external, "Synthetic content that must not be read.\n");
            declare(repo, &[external.to_str().unwrap()], &[]);
        });
        assert!(out.contains("outside"), "{out}");
        let out = plain(false, |repo, tmp| {
            let source = repo.join("entrypoints/selected.md");
            sealed(&source, "Protected synthetic body without a contract.\n");
            let alias = tmp.join("outside-alias");
            symlink(repo.join("entrypoints"), &alias).unwrap();
            declare(repo, &[alias.join("selected.md").to_str().unwrap()], &[]);
        });
        assert!(out.contains("outside"), "{out}");

        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        build(&repo, "Plan", "", NONE, &[]);
        write(&repo, "actual-workflows/portable.md", BODY);
        let pointer = repo.join("current-workflows");
        symlink(repo.join("actual-workflows"), &pointer).unwrap();
        declare(&repo, &["./current-workflows"], &[]);
        compare_in(&repo, tmp.path(), true);
        sealed(
            &tmp.path().join("outside/portable.md"),
            "Synthetic external body.\n",
        );
        fs::remove_file(&pointer).unwrap();
        symlink(tmp.path().join("outside"), &pointer).unwrap();
        let out = compare_in(&repo, tmp.path(), false);
        assert!(String::from_utf8(out.stdout).unwrap().contains("outside"));
    }
}

// A refusal is still a run. The matcher checks invocation, not success.
fn invocations(stories: &str) -> Vec<&str> {
    // The web stories start the built program: `"$NATIVE" serve --port …`.
    regex::Regex::new(
        r#"(?:^|[^\w"'-])cb\s+|bin/careerbrew"?\s+|(?:"\$(?:NATIVE|native)"|careerbrew-native"?)\s+"#,
    )
        .unwrap()
        .find_iter(stories)
        .map(|m| &stories[m.end()..])
        .collect()
}

fn covered(name: &str, calls: &[&str]) -> bool {
    let words = name
        .split('.')
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(r"\s+");
    let re = regex::Regex::new(&format!(r"^{words}(?:$|[^\w-])")).unwrap();
    calls.iter().any(|s| re.is_match(s))
}

fn posted(route: &str, specs: &str) -> bool {
    let path = regex::escape(route);
    let url = format!(r#"(?:["']{path}["']|`(?:\$\{{[\w.]+\}})?{path}`)"#);
    regex::Regex::new(&format!(
        r"\bawait\s+(?:page\.)?request\.post\(\s*{url}\s*[,)]"
    ))
    .unwrap()
    .is_match(specs)
}

fn tracked_text(pattern: &str) -> String {
    let files = Command::new("git")
        .current_dir(root())
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            pattern,
        ])
        .output()
        .unwrap();
    assert!(files.status.success());
    String::from_utf8(files.stdout)
        .unwrap()
        .split_terminator('\0')
        .map(|p| {
            let file = root().join(p);
            assert!(!file.is_symlink(), "story source is a symlink: {p}");
            fs::read_to_string(file).unwrap()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn every_registered_action_runs_in_a_story() {
    let stories = tracked_text(":(glob)tests/e2e/*.sh")
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    let calls = invocations(&stories);
    let specs = tracked_text(":(glob)web/e2e/*.spec.ts");
    let specs = regex::Regex::new(r"(?ms)/\*.*?\*/|^\s*//[^\n]*")
        .unwrap()
        .replace_all(&specs, "");
    // step_registry checks the compiled rows against the live parser.
    let registry: serde_json::Value =
        serde_json::from_str(include_str!("../../crates/cbcli/registry/registry.json")).unwrap();
    let rows = registry["rows"].as_array().unwrap();
    assert!(!rows.is_empty());
    let mut missing = vec![];
    for row in rows {
        let name = row["name"].as_str().unwrap();
        let ran = match row.get("route") {
            Some(route) => posted(route.as_str().unwrap(), &specs),
            None => covered(name, &calls),
        };
        if !ran {
            missing.push(name);
        }
    }
    assert!(missing.is_empty(), "add story runs for {missing:?}");
}

#[test]
fn coverage_requires_a_whole_command() {
    let calls = invocations("cb jobs strategy\nout=\"$(cb work feed show)\"\nexec \"$ROOT/.venv/bin/careerbrew\" serve --port 1\n");
    for name in ["jobs.strategy", "work.feed.show", "serve"] {
        assert!(covered(name, &calls));
    }
    for start in [
        "HOME=\"$S\" \"$NATIVE\"",
        "exec \"$native\"",
        "exec \"$ROOT/target/release/careerbrew-native\"",
    ] {
        assert!(covered(
            "serve",
            &invocations(&format!("{start} serve --port 1"))
        ));
    }
    assert!(!covered("serve", &invocations("\"$NATIVE_LOG\" serve")));
    assert!(!covered("work.feed", &invocations("cb work feed-x")));
    assert!(!covered("jobs.log", &calls));
    assert!(!covered(
        "notify.open",
        &invocations(r#"expect "$last" "careerbrew notify open n-" "the pop-up names it""#)
    ));
    assert!(!covered(
        "jobs.log",
        &invocations(r#""cb jobs log" my-cb jobs log"#)
    ));
}

#[test]
fn web_coverage_requires_a_post_to_the_exact_route() {
    let route = "/api/actions/sample.count";
    assert!(posted(
        route,
        r#"const r = await page.request.post("/api/actions/sample.count", {data});"#
    ));
    assert!(posted(
        route,
        "await request.post(`${origin}/api/actions/sample.count`, {data});"
    ));
    assert!(!posted(
        route,
        r#"await page.request.get("/api/actions/sample.count");"#
    ));
    assert!(!posted(
        route,
        r#"await page.request.post("/api/actions/sample.count-more", {data});"#
    ));
}
