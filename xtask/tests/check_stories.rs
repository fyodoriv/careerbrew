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
            "a", "an", "and", "at", "for", "from", "how", "i", "in", "into", "is", "me", "my",
            "of", "on", "our", "should", "the", "this", "to", "what", "when", "which", "with",
            "why", "did", "do", "could", "x",
        ];
        text.split(|c: char| !c.is_alphanumeric() && c != '\'')
            .map(str::to_lowercase)
            .filter(|word| !word.is_empty() && !STOP.contains(&word.as_str()))
            .collect()
    }

    #[test]
    fn match_plain_requests() {
        let cases = [
            ("ai-lessons", "teach me AI engineering"),
            ("best-practices", "how should careerbrew handle X"),
            ("bet-options", "how could this project earn"),
            ("browser-research", "research how X hires"),
            ("card-explainer", "explain my flashcards"),
            ("card-refresh", "merge duplicate cards"),
            ("career-gains", "log a career gain"),
            ("career-ops", "scan for jobs"),
            ("career-ops", "is it still open"),
            ("career-ops", "prep me for the interview at X"),
            ("career-ops", "evaluate this offer"),
            ("company-research", "research how X interviews"),
            ("company-shortlist", "which companies match me"),
            ("corporate-plugin", "build our company plugin"),
            ("corporate-plugin", "make the plugin for my new job"),
            ("corporate-plugin", "is my work laptop ready"),
            ("corporate-setup", "connect Jira"),
            ("corporate-setup", "connect Slack"),
            ("day-planner", "plan my day"),
            ("day-watch", "start watching"),
            ("day-watch", "pause tracking"),
            ("day-watch", "tell me when someone pages me"),
            ("decision-round", "decision round"),
            ("inbox-triage", "check my job emails"),
            ("indie", "run my indie day"),
            ("indie", "work on my projects"),
            ("indie", "which project should I work on"),
            ("indie", "indie review"),
            ("interview-coach", "prepare me for an interview"),
            ("interview-coach", "I have an interview at X"),
            ("interview-coach", "how does X interview"),
            ("interview-coach", "am I ready for X"),
            ("interview-drill", "mock interview"),
            ("interview-drill", "practice"),
            ("interview-drill", "quiz me"),
            ("job-hunt", "find me a job"),
            ("job-hunt", "which companies should I apply to"),
            ("job-market", "compare this job in two cities"),
            ("learn-project", "teach me this project"),
            ("learn-project", "tutor me"),
            ("learn-project", "quiz me on X"),
            ("linkedin-profile", "write my LinkedIn experience"),
            ("linkedin-search", "read my LinkedIn saved jobs"),
            ("live-feed", "run the live feed"),
            ("meeting-deck", "make slides for this meeting"),
            ("meeting-invite", "turn this thread into a meeting"),
            ("notion-import", "import my Notion"),
            ("privacy-guard", "is this safe to share"),
            ("profession-switch", "should I change profession"),
            ("profession-switch", "can I become a <job>"),
            ("project-explainer", "write a PRD for X"),
            ("project-explainer", "is this plan big enough"),
            ("project-explainer", "what is X and where is its code"),
            ("project-push", "push project X forward"),
            ("project-push", "what is blocking X"),
            ("project-push", "catch up on X and fix what you can"),
            ("promo-research", "research promotion criteria"),
            ("promo-research", "what does it take to get to staff here"),
            ("start-session", "start careerbrew"),
            ("start-session", "what's next"),
            ("study-coach", "how is my studying going"),
            ("study-plan", "how do I prepare for staff system design"),
            ("switch-strategy", "plan my job switch"),
            ("switch-strategy", "which role should I aim for"),
            ("switch-strategy", "should I go for staff"),
            ("switch-strategy", "job search strategy"),
            ("teacher", "improve the teacher"),
            ("teacher", "the teacher is wrong about X"),
            ("weekly-review", "weekly review"),
            ("work-companion", "log this win"),
            ("work-day", "start my day"),
            ("work-plan", "run the plan with workers"),
        ];
        let descriptions = descriptions();
        let positive: BTreeMap<_, _> = descriptions
            .iter()
            .map(|(name, text)| (name.as_str(), text.split("Don't use").next().unwrap()))
            .collect();
        let skills: BTreeMap<_, _> = positive
            .iter()
            .map(|(&name, text)| (name, words(text)))
            .collect();

        let mut uncovered: BTreeSet<_> = skills.keys().copied().collect();
        let mut misses = Vec::new();
        for (skill, sentence) in cases {
            let name = format!("careerbrew-{skill}");
            let request = words(sentence);
            // "quiz me" and "quiz me on X" share all their non-stop words.
            // At equal overlap, prefer the complete quoted request.
            let quoted = format!("\"{sentence}\"");
            let score = |candidate: &str| {
                (
                    request.intersection(&skills[candidate]).count(),
                    positive[candidate].contains(&quoted),
                )
            };
            let own = score(&name);
            let (other, rival) = skills
                .keys()
                .copied()
                .filter(|&candidate| candidate != name)
                .map(|candidate| (score(candidate), candidate))
                .max()
                .unwrap();
            // Short triggers such as "practice" must win too, but cannot
            // provide the required two-word example for a published skill.
            if own.0 >= 2 {
                uncovered.remove(name.as_str());
            }
            if !positive[name.as_str()].contains(sentence) || own <= other {
                misses.push(format!(
                    "{sentence} -> {skill} {own:?}, strongest rival {rival} {other:?}"
                ));
            }
        }
        println!(
            "{}/{} requests matched",
            cases.len() - misses.len(),
            cases.len()
        );
        assert!(misses.is_empty(), "{}", misses.join("\n"));
        assert!(
            uncovered.is_empty(),
            "missing multiword requests: {uncovered:?}"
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
fn missing_review_metric_names_the_native_implementation() {
    let dir = fixture();
    let file = "docs/user-stories.md";
    let story = fs::read_to_string(dir.path().join(file)).unwrap();
    write(
        dir.path(),
        file,
        &story.replace(
            "**Metric**: things.",
            "**Metric**: `sample_count` in `careerbrew review`.",
        ),
    );
    let out = Command::new(env!("CARGO_BIN_EXE_check-stories"))
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(!out.status.success());
    let message = String::from_utf8(out.stdout).unwrap();
    assert!(message.contains("metric sample_count is not computed (add it to config/goals.yaml and crates/reports/src/review.rs)"), "{message}");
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
    // step_registry checks the compiled rows against the frozen action catalog.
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

/// The panel story gate (US-115, US-124): a synthetic repo that has the
/// desktop panel. `tracked_stories` checks this repo's own stories.
mod panel_gate {
    use super::write;
    use std::process::Command;

    const ROUTER: &str = r#"
      { id: "today", label: "Today", tab: "Today" },
      { id: "jobs", label: "Job hunt", personalOnly: true },
    "#;

    const GUIDE: &str = "# User stories\n\n## One work panel\n\n\
        | `today` | Today | work data only |\n\
        | `jobs` | Jobs | blocked |\n";

    const HANDOFFS: &str = "  - Given an old link, when I open it, then the panel shows its tab.\n\
        \x20 - Given a corporate machine, when the panel opens, then no personal request runs.\n\
        \x20 - Given a worker, when I pick it in the panel, then its original desktop app opens.\n";

    fn story(num: &str, extra: &str) -> String {
        format!(
            "\n## US-{num}: Example\n\n\
            - **Mode**: platform\n\
            - **Host contract**: dual-host-shared-memory\n\
            - **Panel**: Today\n\
            - **As** a user, **I want** an example, **so that** it helps.\n\
            - **Acceptance criteria**:\n\
            \x20 - Given story {num}, when the panel opens, then it shows.\n\
            {extra}\
            \x20 - Given four, when five, then six.\n\
            - **Metric**: things. **Target**: 1.\n\
            - **Skill**: `skills/careerbrew-example`\n\
            - **Web views**: none (no screen)\n\
            | `tests/e2e/us-{num}-example.sh` |\n"
        )
    }

    fn stories() -> String {
        [
            GUIDE.to_string(),
            story("01", ""),
            story("115", HANDOFFS),
            story("124", HANDOFFS),
        ]
        .concat()
    }

    /// Run the check on the synthetic repo with `text` as its stories.
    fn check(text: &str) -> (bool, String) {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        write(repo, "web/src/router.ts", ROUTER);
        write(repo, "config/goals.yaml", "metrics: {}\n");
        write(
            repo,
            "skills/careerbrew-example/SKILL.md",
            "<!-- careerbrew:dual-host-shared-memory -->\ncareerbrew where docs/agent-hosts.md\n",
        );
        for num in ["01", "115", "124"] {
            write(repo, &format!("tests/e2e/us-{num}-example.sh"), "");
        }
        write(repo, "docs/user-stories.md", text);
        let out = Command::new(env!("CARGO_BIN_EXE_check-stories"))
            .current_dir(repo)
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8(out.stdout).unwrap())
    }

    #[test]
    fn covered_stories_pass() {
        let (ok, out) = check(&stories());
        assert!(ok, "{out}");
    }

    #[test]
    fn a_gap_in_panel_coverage_fails() {
        for (from, to, wanted) in [
            (
                "## One work panel",
                "## Panel",
                "no ## One work panel section",
            ),
            (
                "| `today` |",
                "| today |",
                "old view `today` has no panel place",
            ),
            (
                "| blocked |",
                "| open |",
                "personal view `jobs` must be blocked",
            ),
            (
                "**Panel**: Today",
                "**Panel**: Dashboard",
                "US-01: no **Panel**",
            ),
            ("- **Panel**: Today", "", "US-01: no **Panel**"),
            ("**Panel**: Today", "**Panel**: None", "US-01: no **Panel**"),
            (
                "Given story 01, when the panel opens",
                "Given story 01, when the app opens",
                "US-01: the first criterion",
            ),
            (
                "Given story 115",
                "Given story 01",
                "US-115: repeats the panel criterion of US-01",
            ),
            (
                "## US-124",
                "## US-125",
                "US-124: the panel story is missing",
            ),
            (
                "an old link",
                "a link",
                "US-115: no panel criterion for old links",
            ),
            (
                "a corporate machine",
                "a machine",
                "US-115: no panel criterion for role restrictions",
            ),
            (
                "original desktop app",
                "new chat",
                "US-115: no panel criterion for handoffs",
            ),
        ] {
            let (ok, out) = check(&stories().replacen(from, to, 1));
            assert!(!ok && out.contains(wanted), "{from} -> {to}: {out}");
        }
    }
}
