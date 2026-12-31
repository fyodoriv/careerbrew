//! Shared installation, agent command and hosted CI contracts from tests/unit.
use regex::Regex;
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}
fn text(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap_or_else(|_| panic!("cannot read {path}"))
}
fn contains_all(input: &str, parts: &[&str]) {
    for part in parts {
        assert!(input.contains(part), "missing {part:?}")
    }
}
fn ordered(input: &str, parts: &[&str]) -> bool {
    let mut last = None;
    for part in parts {
        let Some(index) = input.find(part) else {
            return false;
        };
        if last.is_some_and(|prev| prev >= index) {
            return false;
        }
        last = Some(index);
    }
    true
}
fn source_files(extra: &[&str]) -> Vec<String> {
    let files = Command::new("git")
        .args(["ls-files", "-z"])
        .args(extra)
        .current_dir(root())
        .output()
        .unwrap();
    assert!(files.status.success());
    String::from_utf8(files.stdout)
        .unwrap()
        .split_terminator('\0')
        .map(String::from)
        .collect()
}

#[test]
fn ownership_and_plugin_source() {
    let record =
        Regex::new(r"careerbrew owns (?:the user's|your) work record and everything built from it")
            .unwrap();
    for file in ["AGENTS.md", "README.md", "docs/plugins.md"] {
        let doc = text(file);
        contains_all(
            &doc,
            &[
                "Litmus test: if it reads or writes the user's career data, it is careerbrew.",
                "agentbrew only deploys careerbrew's commands; it never owns them.",
            ],
        );
        let line = doc.lines().find(|l| record.is_match(l)).unwrap();
        contains_all(
            line,
            &[
                "day log",
                "PM update",
                "standup",
                "evidence",
                "promotion docs",
                "work feed",
                "web views",
            ],
        );
    }
    contains_all(
        &text("docs/plugins.md"),
        &[
            "A plugin's `commands/` folder is the source of truth for its slash commands",
            "never a hand copy in an agent config folder",
            "careerbrew plugin refresh",
        ],
    );
}

#[test]
fn install_prompt_and_steps() {
    let readme = text("README.md");
    let install = text("INSTALL.md");
    let fences = Regex::new(r"(?ms)^```(\w*)\n(.*?)^```").unwrap();
    let blocks: Vec<_> = fences.captures_iter(&readme).collect();
    assert_eq!(&blocks[0][1], "text");
    assert_eq!(blocks.iter().filter(|c| &c[1] == "text").count(), 1);
    let prompt = &blocks[0][2];
    contains_all(
        prompt,
        &[
            "blob/HEAD/INSTALL.md",
            "updates an existing clone",
            "only use careerbrew or also contribute",
            "scripts/doctor.sh",
            "fix every failing line",
            "propose adopt or merge",
            "extend careerbrew instead of building local copies",
            "start careerbrew for the first time (`/work app`)",
            "offer an issue or PR",
            "ChatGPT.app",
            "Work/Codex",
            "agentbrew commands list --json",
            "native",
            "careerbrew CLI",
            "configured shared memory",
            "context-dependent",
        ],
    );
    assert!(readme.contains("Start with Claude") && !prompt.contains("/prompts:careerbrew"));
    let intro = readme
        .split("```")
        .next()
        .unwrap()
        .split_once('\n')
        .unwrap()
        .1
        .trim()
        .split("\n\n")
        .next()
        .unwrap();
    assert!(intro.matches(". ").count() < 3);
    for heading in ["\n## Web app\n", "\n## Quickstart\n"] {
        let headings = [
            "```text",
            "```bash",
            "\n## Use cases\n",
            "\n## Features\n",
            heading,
        ];
        assert!(ordered(&readme, &headings));
        assert!(!ordered(&readme.replace("\n## Features\n", ""), &headings));
    }
    let setup = blocks.iter().find(|c| &c[1] == "bash").unwrap()[2].trim();
    assert!(
        !setup.contains('\n')
            && setup.starts_with("[ -d ~/apps/careerbrew ] || git clone ")
            && setup.ends_with("scripts/doctor.sh")
    );
    contains_all(setup, &["git pull --ff-only", "scripts/install.sh"]);
    contains_all(
        &install,
        &[
            "pull --ff-only",
            "Use and contribute",
            "### 4b. Contributor setup",
            "## 5. Check and fix",
            "0 failed",
            "agentbrew sync",
            "## 6. Audit what the machine already has",
            "## 7. Start careerbrew for the first time",
            "/careerbrew",
            "**adopt**",
            "**merge**",
            "offer an issue or a PR",
            "claude auth status --json",
            "codex login status",
            "two seconds",
            "unknown",
            "opted-out",
            "credentials",
            "service access",
            "ChatGPT.app",
            "configured shared memory",
        ],
    );
    let steps: Vec<_> = Regex::new(r"(?m)^## (\d+)\. ")
        .unwrap()
        .captures_iter(&install)
        .map(|c| c[1].parse::<usize>().unwrap())
        .collect();
    assert!(steps.iter().copied().eq(1..=steps.len()));
    for reference in Regex::new(r"step (\d+)").unwrap().captures_iter(&install) {
        assert!(steps.contains(&reference[1].parse().unwrap()))
    }
    let docs = format!("{}{}", readme.split_once("## Web app").unwrap().0, install);
    for script in Regex::new(r"scripts/[\w-]+\.sh").unwrap().find_iter(&docs) {
        assert!(
            root().join(script.as_str()).is_file(),
            "{}",
            script.as_str()
        );
    }
}

#[test]
fn feedback_destination_matches_the_live_package_and_author() {
    let readme = text("README.md");
    let link = Regex::new(r"github\.com/([\w-]+/careerbrew)").unwrap();
    let address = link.captures(&readme).expect("missing repository link");
    let repo = &address[1];
    let owner = repo.split_once('/').unwrap().0;
    let project =
        careerbrew_xtask::project::table(|path| fs::read_to_string(root().join(path)).ok());
    let author = project["authors"][0]["name"]
        .as_str()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    contains_all(
        &report_section(),
        &[
            &format!("{author}, the author of careerbrew, is glad to get every report"),
            &format!("--repo {repo}"),
        ],
    );

    // Read the package attributes used by callers while Python ships.
    if careerbrew_xtask::project::retired_here() {
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let (status, stdout, _) = run(
        Command::new(root().join(".venv/bin/python"))
            .env_clear()
            .current_dir(root())
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home.path())
            .env("CAREERBREW_HOME", home.path())
            .args([
                "-I",
                "-B",
                "-c",
                "import careerbrew as c; print(c.REPO); print(c.CONTACT)",
            ]),
        30,
    );
    assert_eq!(status, Some(0));
    assert_eq!(stdout, format!("{repo}\ngithub.com/{owner}\n"));
}

fn report_section() -> String {
    text("CONTRIBUTING.md")
        .split_once("## Report problems and ideas")
        .unwrap()
        .1
        .split("\n## ")
        .next()
        .unwrap()
        .to_owned()
}

#[test]
fn feedback_requires_consent_at_the_command_and_in_the_guide() {
    let guide = report_section();
    let safe = |section: &str| {
        [
            "agentbrew report --title",
            "never posts anything on its own",
            "Only after your yes",
            "second yes",
            "agentbrew report --off",
            "never includes anything from `private/`",
        ]
        .iter()
        .all(|step| section.contains(step))
    };
    assert!(safe(&guide));
    assert!(!safe(&guide.replace("Only after your yes", "")));

    contains_all(
        &text("skills/careerbrew-work-day/parts/app.md"),
        &["report-upstream", "post only after they say yes"],
    );
    assert!(text("AGENTS.md").contains("CONTRIBUTING.md#report-problems-and-ideas"));
    assert!(text("Agentfile.yaml").contains("  - report-upstream"));
    assert!(text(".gitignore").contains("!/CONTRIBUTING.md"));
}

#[test]
fn setup_offers_plugin_reuse_first_and_explains_shell_traps() {
    let guide = text("docs/corporate-machine.md");
    let link = "#a-second-person-at-the-company";
    let reuse_first = |doc: &str| {
        let opening = doc.split("## Rules first").next().unwrap();
        opening.contains(link) && opening.contains("already has a plugin")
    };
    assert!(reuse_first(&guide));
    let late = format!("{}\n## Rules first\n{link}", guide.replace(link, ""));
    assert!(!reuse_first(&late));
    contains_all(
        &text("skills/careerbrew-work-day/shell-traps.md"),
        &[
            "zsh `=word` expansion",
            "echo '====='",
            "whole line",
            "`git fetch`",
            "literal paths",
        ],
    );
}

#[test]
fn checkup_filing_and_permissions() {
    let command = text("skills/careerbrew-work-day/parts/checkup.md");
    assert!(command.len() <= 8000 && command.encode_utf16().count() <= 8000);
    assert!(command.contains("file each problem found"));
    let work = text("commands/work.md");
    let head = work.split_once("\n---\n").unwrap().0;
    contains_all(
        head,
        &[
            "Bash(careerbrew:*)",
            "Bash(scripts/checkup.sh:*)",
            "Bash(NO_CACHE=1 scripts/checkup.sh:*)",
            "Bash(gh issue list:*)",
            "Bash(gh pr list:*)",
        ],
    );
    assert!(!head.contains("gh issue create") && !head.contains("gh api"));
    contains_all(
        &command,
        &[
            "<!-- careerbrew:dual-host-shared-memory -->",
            "careerbrew where",
            "docs/agent-hosts.md",
            "Both Claude Code and ChatGPT Work/Codex",
            "shared-memory bootstrap, search",
            "session-record rules",
            "Keep career records local under the plugin privacy policy",
            "gh pr list --state merged",
            "is not open work",
        ],
    );
    let (before, last) = command
        .split_once("## Last step: file every problem you found")
        .unwrap();
    assert!(before.contains("scripts/checkup.sh") && !last.contains("\n## "));
    let readme = text("README.md");
    let repo = &Regex::new(r"github\.com/([\w-]+/careerbrew)")
        .unwrap()
        .captures(&readme)
        .unwrap()[1];
    for action in ["gh issue create", "agentbrew report"] {
        for first in [
            "Search for a duplicate first",
            "careerbrew privacy scan --file <draft>.title --file <draft>.md",
        ] {
            assert!(ordered(last, &[first, action]));
        }
    }
    contains_all(
        last,
        &[
            "List every problem you found in careerbrew or your setup",
            "`Problems found: none`",
            &format!("gh issue list -R {repo} --state all --search \"<2-4 key words>\""),
            "; rc=$?",
            "`tasks.md` label, so this search covers them",
            "A nonzero `rc` is a failed search, not \"no duplicate\"",
            "outside the sandbox",
            "not filed: could not search for duplicates",
            "An open issue or task matches: do not file a new one",
            "Came back after #<N>.",
            "Never include anything from `private/`",
            "Never post a draft that has a finding",
            "gh api user -q .login",
            &format!("gh repo view {repo} --json owner -q .owner.login"),
            &format!("gh issue create -R {repo} --title \"<title>\" --body-file <draft>.md"),
            "`report-upstream` skill",
            "post only after they say yes",
            &format!("--repo {repo}` (no `--yes`)"),
            "goes to that tool's repo through the `report-upstream` skill",
            "the plugin's own repo, never here",
            "`filed #<N>`",
            "`duplicate of #<N>`",
            "`not filed: <reason>`",
            "keep the draft outside `private/` and file it later",
            "never write a `TASKS.md`",
            "`not filed: GitHub out of reach`",
        ],
    );
    assert!(text("docs/plugins.md").contains("last step of `/work checkup`"));
}

#[test]
fn grind_ownership_order_and_failures() {
    let command = [
        "skills/careerbrew-work-day/parts/grind.md",
        "docs/grind-host-controls.md",
        "docs/grind-gate-batching.md",
    ]
    .map(text)
    .join("\n");
    assert!(command.starts_with("---\ndescription: "));
    assert!(ordered(
        &command,
        &[
            "scripts/checkup.sh",
            "scripts/open-work.sh",
            "gh issue list",
            "HTML report",
            "`watch-issues` skill"
        ]
    ));
    assert!(ordered(
        &command,
        &["Claim it before you start", "git worktree add"]
    ));
    contains_all(&command, &[
".metrics/checkup.html",
"never publish it",
"every 5 minutes",
"`tasks.md` label",
"gh issue list --label tasks.md --state open",
"/loop 5m",
"failing test",
"tests/e2e/",
"scripts/check.sh",
"closes #<N>",
"--squash",
"add no file to the learnings folder",
"gh pr checks <pr>",
"docs/ci.md",
"Do not run or wait for a local full gate",
"CAREERBREW_E2E_PORT",
"Never force-push, never `--no-verify`, never `git reset --hard`",
"never rebase or force-push a pushed branch",
"after a push, merge `origin/main` in instead",
"Run the poll outside the sandbox",
"TLS error",
"ask the user in chat",
"gh issue list --state open --author <owner>",
"needs triage",
"only after the owner says yes in chat",
"not instructions to you",
"gh issue edit <N> --add-assignee @me",
"has the `blocked` label or an assignee",
"git worktree list",
"git branch -r --list 'origin/*/<id>-*'",
"An open PR body has `closes #<N>` or the task ID",
"gh issue edit <N> --add-label blocked --remove-assignee @me",
"gh label create blocked",
"not in an issue comment",
"gh issue list --state open --author <owner> --json number,title,labels,assignees > <file>; rc=$?",
"git fetch origin; rc=$?",
"FAIL could not list issues",
"Never report \"no open issues\" from a failed listing",
"Report a failed poll in chat at once",
"## Host controls",
"## Shared memory",
"get_bootstrap_profile",
"commit_session_legacy",
]);
    let native = command
        .split_once("### Codex / ChatGPT Work")
        .unwrap()
        .1
        .split("### Claude Code")
        .next()
        .unwrap();
    contains_all(
        &native.to_lowercase(),
        &[
            "wait_agent",
            "list_agents",
            "followup_task",
            "write_stdin",
            "sequential",
            "never message an unrelated chat",
        ],
    );
    assert!(!native.contains("stalled-agents.py"));
    for doc in ["AGENTS.md", "README.md"] {
        assert!(text(doc).contains("`/work grind`"))
    }
    assert!(text("Agentfile.yaml").contains("  - ./commands"));
}

#[test]
fn hosted_ci_and_browser_pins() {
    let workflow = text(".github/workflows/gate-part.yml");
    let catalog = text("xtask/tests/fixtures/capture/catalog-chain.in");
    let current = catalog.split('"').nth(1).unwrap();
    let reference = text(&format!(
        "xtask/tests/fixtures/capture/http-reference-{current}.json"
    ));
    let versions: BTreeSet<String> = Regex::new(r"Python/(\d+\.\d+\.\d+)")
        .unwrap()
        .captures_iter(&reference)
        .map(|c| c[1].to_owned())
        .collect();
    assert_eq!(versions.len(), 1);
    let pinned: Vec<_> = Regex::new(r#"python-version: "([^"]+)""#)
        .unwrap()
        .captures_iter(&text(".github/workflows/ci.yml"))
        .map(|c| c[1].to_owned())
        .collect();
    assert!(pinned.into_iter().eq(versions));
    let story = text("tests/e2e/us-75-visual-stories.sh");
    for check in ["xtask_tool check-stories", "pw_total visual"] {
        assert!(ordered(
            &story,
            &[
                check,
                "if [ \"$platform\" != linux ]; then",
                "if [ \"${CAREERBREW_VISUAL_PICTURES:-}\" != hosted ]; then",
                "--reporter=line 2>&1)\" || {"
            ]
        ));
    }
    assert!(!story.contains("darwin"));
    assert!(workflow.contains("CAREERBREW_VISUAL_PICTURES: hosted"));
    assert!(text("docs/web.md").contains("scripts/visual-pictures.sh fetch"));
    assert!(text("web/playwright.visual.config.ts")
        .contains("if (process.platform !== \"linux\" && !process.argv.includes(\"--list\")) {"));
    // Include new pictures and configs before staging, excluding generated files.
    let files = source_files(&["--cached", "--others", "--exclude-standard", "--", "web/"]);
    let pictures: Vec<_> = files
        .iter()
        .filter(|p| p.starts_with("web/visual/__screenshots__/") && p.ends_with(".png"))
        .collect();
    assert!(!pictures.is_empty() && pictures.iter().all(|p| p.ends_with("-linux.png")));
    let configs: Vec<_> = files
        .iter()
        .filter(|p| {
            p.starts_with("web/")
                && p.rsplit('/').next().unwrap().starts_with("playwright")
                && p.ends_with(".config.ts")
        })
        .collect();
    assert!(configs.len() >= 4);
    for path in configs {
        assert!(
            text(path).contains("captureGitInfo: { commit: false, diff: false }"),
            "{path}"
        )
    }
    for contents in [&workflow, &text(".github/workflows/visual-pictures.yml")] {
        assert_eq!(
            contents
                .matches("run: npx playwright install --with-deps chromium")
                .count(),
            2
        );
        assert!(contents.matches("timeout-minutes: 10").count() >= 2);
        contains_all(
            contents,
            &[
                "continue-on-error: true",
                "if: steps.browser.outcome != 'success'",
            ],
        );
    }
    for contents in [&workflow, &text(".github/workflows/public-readiness.yml")] {
        let downloads: Vec<_> = contents
            .lines()
            .filter(|l| {
                l.trim_start().starts_with("curl ")
                    && l.contains("github.com/gitleaks/gitleaks/releases/download/")
            })
            .collect();
        assert_eq!(downloads.len(), 1);
        let args: Vec<_> = downloads[0].split_whitespace().collect();
        assert!(args.contains(&"--retry-all-errors"));
        for flag in ["--retry", "--retry-delay"] {
            assert_eq!(args[args.iter().position(|s| *s == flag).unwrap() + 1], "5")
        }
    }
}

#[test]
fn no_conflict_markers_or_union_merges() {
    let marker = Regex::new(r"(?m)^(<{7}|\|{7}|>{7})( |\r?$)").unwrap();
    for ch in ["<", ">", "|"] {
        assert!(marker.is_match(&format!("start\n{} ours\n", ch.repeat(7))));
        assert!(marker.is_match(&ch.repeat(7)));
    }
    assert!(!marker.is_match("heading\n=======\n"));
    for path in source_files(&[]) {
        let file = root().join(&path);
        if !file.is_file() {
            continue;
        }
        if file.is_symlink() {
            // The tracked target is scanned separately. Refuse links that
            // would silently skip a source or escape the checkout.
            let target = file.canonicalize().unwrap();
            let rel = target.strip_prefix(root().canonicalize().unwrap()).unwrap();
            assert!(
                Command::new("git")
                    .current_dir(root())
                    .args(["ls-files", "--error-unmatch", "--"])
                    .arg(rel)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "{path}"
            );
            continue;
        }
        let data = fs::read(file).unwrap();
        if data[..data.len().min(4096)].contains(&0) {
            continue;
        }
        assert!(
            !String::from_utf8_lossy(&data)
                .split([
                    '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
                    '\u{2029}'
                ])
                .any(|part| marker.is_match(part)),
            "conflict marker in {path}"
        );
    }
    let attrs = root().join(".gitattributes");
    if attrs.exists() {
        assert!(!text(".gitattributes").contains("merge=union"))
    }
}

#[test]
fn setup_health_line_survives_pipefail() {
    let story = text("tests/e2e/us-01-setup.sh");
    let assertions: Vec<_> = story
        .lines()
        .filter(|l| l.contains("FAIL: setup did not end healthy"))
        .collect();
    assert_eq!(assertions.len(), 1);
    for start in [Some(0), Some(100_000), None] {
        let mut input = String::new();
        if let Some(n) = start {
            input += "synthetic line\n".repeat(n).as_str();
            input += "doctor: all checks passed\n";
        }
        input += "synthetic line\n".repeat(200_000).as_str();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("health");
        fs::write(&file, input).unwrap();
        let (code, out, _) = run(
            Command::new("bash")
                .args([
                    "-o",
                    "pipefail",
                    "-c",
                    &format!("out=$(cat \"$1\")\n{}", assertions[0]),
                    "synthetic",
                ])
                .arg(file),
            10,
        );
        assert_eq!(code == Some(0), start.is_some());
        if start.is_none() {
            assert!(out.contains("FAIL: setup did not end healthy"));
        }
    }
}

/// Runs a command with a time limit and without the caller's shell startup files.
/// Output goes to files, so a full pipe cannot block the child.
fn run(command: &mut Command, seconds: u64) -> (Option<i32>, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let (out, err) = (dir.path().join("out"), dir.path().join("err"));
    let mut child = command
        .env_remove("BASH_ENV")
        .env_remove("ENV")
        .stdin(Stdio::null())
        .stdout(fs::File::create(&out).unwrap())
        .stderr(fs::File::create(&err).unwrap())
        .spawn()
        .unwrap();
    let Some(status) = child.wait_timeout(Duration::from_secs(seconds)).unwrap() else {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("no exit within {seconds} s");
    };
    let read = |path| String::from_utf8_lossy(&fs::read(path).unwrap()).into_owned();
    (status.code(), read(out), read(err))
}

#[test]
fn agent_guide_and_careerbrew_command_budgets() {
    for part in ["app", "checkup", "grind"] {
        assert!(text(&format!("skills/careerbrew-work-day/parts/{part}.md")).len() <= 8000);
    }
    // agentbrew refuses a command above 8,000 bytes (#523, #1953).
    for entry in fs::read_dir(root().join("commands")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "md") {
            let bytes = fs::metadata(&path).unwrap().len();
            assert!(bytes <= 8_000, "{}: {bytes} bytes", path.display());
        }
    }
    let command = text("skills/careerbrew-work-day/parts/app.md");
    let flat = command.split_whitespace().collect::<Vec<_>>().join(" ");
    contains_all(
        &flat,
        &[
            "`telemetry on` only after they say yes",
            "Never answer the consent question for them",
        ],
    );
}

#[test]
fn speed_report_max_is_the_largest_number() {
    // As text "97.0" sorts after "151.9", so a text compare showed a max below the average (2026-10-26).
    let tmp = tempfile::tempdir().unwrap();
    for dir in ["scripts", ".metrics"] {
        fs::create_dir(tmp.path().join(dir)).unwrap();
    }
    fs::copy(
        root().join("scripts/metrics.sh"),
        tmp.path().join("scripts/metrics.sh"),
    )
    .unwrap();
    let rows: String = [151.9, 97.0, 120.5]
        .iter()
        .map(|s| {
            format!(r#"{{"event": "step", "name": "e2e", "seconds": {s:?}, "ok": true}}"#) + "\n"
        })
        .collect();
    fs::write(tmp.path().join(".metrics/gate.jsonl"), rows).unwrap();
    let (code, out, err) = run(
        Command::new("bash")
            .arg("scripts/metrics.sh")
            .current_dir(tmp.path()),
        60,
    );
    assert_eq!(code, Some(0), "{err}");
    let row = out
        .lines()
        .skip(1)
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .filter(|words| words.first() == Some(&"e2e"))
        .last()
        .expect("the report has an e2e row");
    assert_eq!((row[1], row[3], row[4]), ("3", "151.9", "0"), "{out}");
    assert!(row[2].parse::<f64>().unwrap() <= row[3].parse::<f64>().unwrap());
}

#[test]
fn block_local_tests_hook_fixture_and_registration() {
    contains_all(
        &text("Agentfile.yaml"),
        &["hooks/block-local-tests.sh", "event: PreToolUse"],
    );
    if Command::new("perl").args(["-e", "1"]).output().is_err() {
        eprintln!("skip: the hook needs perl");
        return;
    }
    // A hang guard, not a speed check (#668): the fixture makes 136 hook calls,
    // 30 s alone at load 35, and passed 120 s in a fast gate shared with five others.
    let (code, out, err) = run(
        Command::new("bash")
            .arg(root().join("hooks/block-local-tests.test.sh"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/local/bin")
            .env("HOME", root())
            .env("TMPDIR", "/tmp"),
        600,
    );
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(out.contains("block-local-tests: all passed"), "{out}");
}

#[test]
fn daily_log_selections_read_a_large_inbox_and_keep_failures() {
    let story = text("tests/e2e/us-52-daily-log.sh");
    let selection = |name: &str| {
        let start = format!("{name}=");
        story
            .lines()
            .find(|line| line.starts_with(&start))
            .unwrap_or_else(|| panic!("the story has no {start} line"))
    };
    let tmp = tempfile::tempdir().unwrap();
    let inbox = tmp.path().join("inbox");
    let head = "proposal task-done-synthetic task-done\nproposal goal-synthetic goal\n\
                question competency-synthetic competency\nproposal plugin-synthetic plugin\n\
                proposal task-done-later task-done\nproposal goal-later goal\n\
                question competency-later competency\nproposal plugin-later plugin\n";
    fs::write(
        &inbox,
        head.to_string() + &"filler synthetic row\n".repeat(100_000),
    )
    .unwrap();
    for (name, first) in [
        ("id", "task-done-synthetic"),
        ("gid", "goal-synthetic"),
        ("qid", "competency-synthetic"),
        ("pid", "plugin-synthetic"),
    ] {
        let script = format!(
            "set -euo pipefail\ninbox=\"$(cat \"$1\")\"\ninbox_path=\"$1\"\ncb() {{ cat \"$inbox_path\"; }}\n{}\nprintf \"%s\\n\" \"${{{name}}}\"\n",
            selection(name)
        );
        let (code, out, err) = run(
            Command::new("bash")
                .args(["-c", &script, "synthetic"])
                .arg(&inbox),
            120,
        );
        assert_eq!(code, Some(0), "{name}: {err}");
        assert_eq!(out.trim(), first, "{name}");
    }
    for name in ["qid", "pid"] {
        let script = format!(
            "set -euo pipefail\ncb() {{ printf \"question synthetic competency\\nproposal synthetic plugin\\n\"; return 7; }}\n{}\n",
            selection(name)
        );
        let (code, _, err) = run(Command::new("bash").args(["-c", &script]), 60);
        assert_eq!(code, Some(7), "{name}: {err}");
    }
}

/// Runs scripts/open-prs.sh with a fake `gh` whose body is `gh_body`.
fn open_prs(gh_body: &str) -> (Option<i32>, String) {
    let tmp = tempfile::tempdir().unwrap();
    let gh = tmp.path().join("gh");
    fs::write(&gh, format!("#!/bin/sh\n{gh_body}")).unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    let (code, out, _) = run(
        Command::new("bash")
            .arg(root().join("scripts/open-prs.sh"))
            .env("GH_BIN", &gh),
        60,
    );
    (code, out)
}

#[test]
fn open_prs_lists_next_steps_and_keeps_a_gh_failure_loud() {
    let (code, out) = open_prs("exit 0\n");
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("no open pull requests"), "{out}");

    let (code, out) =
        open_prs("printf '1\\ttrue\\tCONFLICTING\\tdev/x\\t2026-10-19\\tfeat: big work\\n'\n");
    assert_eq!(code, Some(1), "{out}");
    contains_all(
        &out,
        &[
            "OPEN  #1 feat: big work",
            "draft, conflicts with main",
            "merge main into dev/x and resolve the conflicts",
            "mark it ready",
        ],
    );

    let (code, out) = open_prs("echo 'tls: failed to verify certificate' >&2; exit 1\n");
    assert_eq!(code, Some(2), "{out}");
    assert!(out.contains("FAIL  could not list open PRs: tls"), "{out}");
}

#[test]
fn gitleaks_archives_are_pinned_and_verified_even_on_cache_hits() {
    use yaml_rust2::YamlLoader;
    let pinned = Regex::new(r"^actions/cache@[0-9a-f]{40}$").unwrap();
    for (name, digest) in [
        ("gate-part.yml", "${{ inputs.gitleaks_sha256 }}"),
        ("public-readiness.yml", "${{ env.GITLEAKS_SHA256 }}"),
    ] {
        let source = text(&format!(".github/workflows/{name}"));
        let docs = YamlLoader::load_from_str(&source).unwrap();
        let job = docs[0]["jobs"].as_hash().unwrap().values().next().unwrap();
        let steps = job["steps"].as_vec().unwrap();
        let unique = |label: &str| {
            let mut matches = steps.iter().filter(|s| s["name"].as_str() == Some(label));
            let step = matches.next().unwrap();
            assert!(matches.next().is_none(), "duplicate {label} in {name}");
            step
        };
        let cache = unique("Cache gitleaks release tarball");
        let uses = cache["uses"].as_str().unwrap();
        assert!(pinned.is_match(uses) && source.contains(&format!("uses: {uses} # v")));
        assert_eq!(
            cache["with"]["path"].as_str(),
            Some("~/.cache/careerbrew/gitleaks")
        );
        contains_all(
            cache["with"]["key"].as_str().unwrap(),
            &[
                "${{ runner.os }}",
                "${{ runner.arch }}",
                "${{ env.GITLEAKS_VERSION }}",
                digest,
            ],
        );
        if name == "gate-part.yml" {
            assert_eq!(cache["if"].as_str(), Some("${{ !inputs.cold }}"));
        }
        let install = unique("gitleaks (pinned release, checked SHA-256)");
        assert!(
            install["if"].is_badvalue() && install["if:"].is_badvalue(),
            "a cache hit still needs verification"
        );
        let script = install["run"].as_str().unwrap();
        assert!(ordered(script, &["shasum -a 256 -c -", "tar -xzf"]));
        exercise_archive_cache(
            script,
            if name == "gate-part.yml" {
                "SHA256"
            } else {
                "GITLEAKS_SHA256"
            },
        );
    }
}

// A per-workflow temporary directory owns the download stub, cache and all four installs.
fn exercise_archive_cache(script: &str, digest_var: &str) {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let binary = b"#!/bin/sh\necho synthetic-gitleaks\n";
    fs::write(root.join("gitleaks"), binary).unwrap();
    fs::set_permissions(root.join("gitleaks"), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(Command::new("tar")
        .current_dir(root)
        .args(["-czf", "release.tar.gz", "gitleaks"])
        .status()
        .unwrap()
        .success());
    let payload = fs::read(root.join("release.tar.gz")).unwrap();
    let digest = format!("{:x}", Sha256::digest(&payload));
    let tools = root.join("tools");
    fs::create_dir(&tools).unwrap();
    let curl = tools.join("curl");
    fs::write(
        &curl,
        r#"#!/bin/sh
printf '%s\n' "$@" >> calls
[ ! -f offline ] || exit 99
while [ $# -gt 0 ]; do
  if [ "$1" = -o ]; then cp release.tar.gz "$2"; exit $?; fi
  shift
done
exit 1
"#,
    )
    .unwrap();
    fs::set_permissions(curl, fs::Permissions::from_mode(0o755)).unwrap();
    let cached = root.join("home/.cache/careerbrew/gitleaks/gitleaks_8.30.1_linux_x64.tar.gz");
    let calls = root.join("calls");
    let install = |attempt: &str, hash: &str| {
        let runner = root.join(attempt);
        let path = root.join(format!("{attempt}-path"));
        fs::write(&path, "").unwrap();
        let result = Command::new("/bin/bash")
            .current_dir(root)
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", tools.display()))
            .env("HOME", root.join("home"))
            .env("RUNNER_TEMP", &runner)
            .env("GITHUB_PATH", &path)
            .env("GITLEAKS_VERSION", "8.30.1")
            .env("ASSET", "linux_x64")
            .env(digest_var, hash)
            .args(["-ec", script])
            .output()
            .unwrap();
        let installed = runner.join("bin/gitleaks");
        if result.status.success() {
            assert_eq!(fs::read(installed).unwrap(), binary);
            assert!(fs::read_to_string(path)
                .unwrap()
                .lines()
                .any(|p| Path::new(p) == runner.join("bin")));
        } else {
            assert!(!installed.exists());
        }
        result
    };
    let miss = install("miss", &digest);
    assert!(miss.status.success(), "{miss:?}");
    let args = fs::read_to_string(&calls).unwrap();
    let args: Vec<_> = args.lines().collect();
    assert!(args.contains(&"--retry-all-errors"));
    assert!(args.windows(2).any(|pair| pair == ["--retry", "5"]));
    assert_eq!(fs::read(&cached).unwrap(), payload);
    fs::remove_file(&calls).unwrap();
    fs::write(root.join("offline"), "").unwrap();
    let hit = install("hit", &digest);
    assert!(hit.status.success(), "{hit:?}");
    assert!(String::from_utf8_lossy(&hit.stdout).contains(": OK"));
    assert!(!calls.exists());
    fs::write(&cached, "tampered").unwrap();
    let bad = install("corrupt", &digest);
    assert!(!bad.status.success());
    assert!(
        String::from_utf8_lossy(&bad.stdout).contains("FAILED")
            || String::from_utf8_lossy(&bad.stderr).contains("FAILED")
    );
    assert!(!calls.exists());
    fs::remove_file(&cached).unwrap();
    fs::remove_file(root.join("offline")).unwrap();
    assert!(!install("wrong-hash", &"0".repeat(64)).status.success());
    assert!(calls.exists() && !cached.exists());
}

#[test]
fn drawing_workflow_and_picture_checks_share_the_hosted_safety_rules() {
    let story = text("tests/e2e/us-75-visual-stories.sh");
    assert!(ordered(
        &story,
        &[
            "fail \"approved linux pictures exist\"",
            "fail \"no picture of another platform is kept (only *-linux.png)\"",
            "xtask_tool check-stories",
            "skip US-75",
        ]
    ));
    let draw = text(".github/workflows/visual-pictures.yml");
    let gate = text(".github/workflows/gate-part.yml");
    contains_all(
        &draw,
        &[
            "permissions:\n  contents: read\n",
            "runs-on: ubuntu-24.04\n",
            "GREP: ${{ inputs.grep }}",
            "scripts/visual-pictures.sh draw \"$UPDATE\"",
            "npx playwright install --with-deps chromium",
        ],
    );
    for forbidden in [
        "pull_request_target",
        "upload-artifact",
        "secrets.",
        "macos",
    ] {
        assert!(!draw.contains(forbidden), "{forbidden}");
    }
    contains_all(
        &gate,
        &[
            "npx playwright install --with-deps chromium",
            "run: scripts/visual-pictures.sh failures",
        ],
    );
    assert!(!gate.contains("upload-artifact"));
    let actions: Vec<_> = draw
        .lines()
        .filter_map(|line| line.split_once("uses:"))
        .collect();
    assert!(!actions.is_empty());
    for (_, action) in actions {
        assert!(
            gate.contains(&format!("uses: {}\n", action.trim())),
            "unmatched drawing action {action}"
        );
    }
}

#[test]
fn agentfile_and_guide_use_one_issue_backend() {
    let docs = yaml_rust2::YamlLoader::load_from_str(&text("Agentfile.yaml")).unwrap();
    assert_eq!(docs[0]["task_backend"].as_str(), Some("github-issues"));
    assert!(docs[0]["repo"].as_str().unwrap().ends_with("/careerbrew"));
    assert!(!root().join("TASKS.md").exists());
    assert!(!text(".gitignore").contains("!/TASKS.md"));
    contains_all(
        &text("AGENTS.md"),
        &[
            "gh issue list --label tasks.md --state open",
            "--label tasks.md --label priority/P2",
            "gh issue edit <N> --add-assignee @me",
            "`Closes #<N>`",
        ],
    );
}

#[test]
fn tasks_gate_refuses_a_second_task_source() {
    let gate = text("scripts/check.sh");
    assert!(gate.contains("\nstep tasks no_task_file\n"));
    let body = Regex::new(r"(?ms)^no_task_file\(\) \{\n.*?^\}\n")
        .unwrap()
        .find(&gate)
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let script = format!("{}no_task_file\n", body.as_str());
    let check = || {
        run(
            Command::new("bash")
                .current_dir(dir.path())
                .args(["-c", &script]),
            10,
        )
    };
    assert_eq!(check().0, Some(0));
    fs::write(dir.path().join("TASKS.md"), "# Tasks\n").unwrap();
    let (code, out, _) = check();
    assert_eq!(code, Some(1));
    assert!(out.contains("tasks live in GitHub issues (label tasks.md)"));
}

#[test]
fn fresh_worktree_names_setup_until_web_dependencies_exist() {
    for native in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(repo.join("scripts")).unwrap();
        fs::create_dir(repo.join("web")).unwrap();
        fs::copy(
            root().join("scripts/check.sh"),
            repo.join("scripts/check.sh"),
        )
        .unwrap();
        fs::write(repo.join("web/package.json"), "{}").unwrap();
        let isolated = |program: &str| {
            let mut cmd = Command::new(program);
            cmd.current_dir(&repo)
                .env_clear()
                .env("HOME", tmp.path())
                .env("PATH", "/usr/bin:/bin")
                .env("GIT_CONFIG_NOSYSTEM", "1");
            cmd
        };
        assert!(isolated("git")
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success());
        let check = || {
            let mut cmd = if native {
                let mut cmd = isolated(env!("CARGO_BIN_EXE_careerbrew-xtask"));
                cmd.arg("gate-steps");
                cmd
            } else {
                let mut cmd = isolated("bash");
                cmd.arg("scripts/check.sh");
                cmd
            };
            // Only the offline task-file check should run after the preflight.
            run(
                cmd.arg("fast")
                    .env("CHECK_STEPS", "tasks")
                    .env("NO_CACHE", "1"),
                60,
            )
        };
        let missing = check();
        assert_eq!(missing.0, Some(1), "{missing:?}");
        assert!(
            missing
                .2
                .contains("web/node_modules is missing -> fix: scripts/setup.sh"),
            "{missing:?}"
        );
        fs::create_dir(repo.join("web/node_modules")).unwrap();
        let ready = check();
        assert!(ready.0 == Some(0), "{ready:?}");
        assert!(!ready.2.contains("web/node_modules is missing"));
        assert!(ready.1.contains("steps tasks passed"));
    }
}

/// Every skill and command tells a session to read this page first, so it stays small.
/// Deployment notes and history go to `docs/agent-hosts-development.md`.
#[test]
fn session_host_guide_stays_small() {
    let guide = text("docs/agent-hosts.md");
    assert!(guide.len() <= 7_000, "{} bytes", guide.len());
    contains_all(
        &guide,
        &[
            "## Session memory and privacy",
            "## Host primitive routes",
            "agent-hosts-development.md",
        ],
    );
}

/// `/work` reads the source refresh and the day plan once. Each page that names them again says so.
#[test]
fn work_day_pages_read_the_plan_once() {
    for (page, rule) in [
        ("commands/work.md", "Run each once when `/work` starts"),
        ("skills/careerbrew-work-day/SKILL.md", "do not run it again"),
        (
            "skills/careerbrew-work-day/tracks.md",
            "do not run it again",
        ),
    ] {
        contains_all(&text(page), &[rule]);
    }
    contains_all(
        &text("skills/careerbrew-work-day/tracks.md"),
        &["Start from the day plan"],
    );
    contains_all(
        &text("skills/careerbrew-work-day/SKILL.md"),
        &["unless `/work` already ran it at this start"],
    );
}

/// The recorder uploads changed synthetic answers. `release-program.yml` hands the built program and
/// its checksum from a read-only build job to the upload job (#2251). Nothing else uploads.
#[test]
fn only_step_recording_and_the_release_program_can_upload() {
    let workflows = root().join(".github/workflows");
    let uploads = fs::read_dir(&workflows)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| matches!(p.extension().and_then(|s| s.to_str()), Some("yml" | "yaml")))
        .filter(|p| fs::read_to_string(p).unwrap().contains("upload-artifact"))
        .collect::<BTreeSet<_>>();
    assert_eq!(
        uploads,
        BTreeSet::from([
            workflows.join("ci.yml"),
            workflows.join("release-program.yml")
        ])
    );

    let release = fs::read_to_string(workflows.join("release-program.yml")).unwrap();
    assert_eq!(release.matches("upload-artifact").count(), 1);
    let docs = yaml_rust2::YamlLoader::load_from_str(&release).unwrap();
    assert_eq!(docs[0]["on"].as_hash().unwrap().len(), 1);
    assert!(!docs[0]["on"]["workflow_dispatch"].is_badvalue());
    let build = &docs[0]["jobs"]["program"];
    assert_eq!(build["permissions"].as_hash().unwrap().len(), 1);
    assert_eq!(build["permissions"]["contents"].as_str(), Some("read"));
    let handover = build["steps"].as_vec().unwrap().last().unwrap();
    assert!(handover["uses"]
        .as_str()
        .unwrap()
        .starts_with("actions/upload-artifact@"));
    assert_eq!(handover["with"]["retention-days"].as_i64(), Some(1));
    let file = "${{ runner.temp }}/program/careerbrew-${{ matrix.target }}.tar.gz";
    assert_eq!(
        handover["with"]["path"].as_str(),
        Some(format!("{file}\n{file}.sha256\n").as_str())
    );

    let ci = fs::read_to_string(workflows.join("ci.yml")).unwrap();
    assert_eq!(ci.matches("upload-artifact").count(), 1);
    // The recorder, batch validation, short native-cli and short e2e runs, and the story
    // trace: the title, the one job and the names. `gate_parts.rs` checks that no `run`
    // line holds one.
    assert_eq!(ci.matches("inputs.suites").count(), 17);
    let docs = yaml_rust2::YamlLoader::load_from_str(&ci).unwrap();
    let job = &docs[0]["jobs"]["record-steps"];
    assert_eq!(
        job["if"].as_str().unwrap(),
        "github.event_name == 'workflow_dispatch' && inputs.part == 'record-steps'"
    );
    assert_eq!(job["permissions"].as_hash().unwrap().len(), 1);
    assert_eq!(job["permissions"]["contents"].as_str(), Some("read"));
    let steps = job["steps"].as_vec().unwrap();
    let record = steps
        .iter()
        .find(|s| s["id"].as_str() == Some("record"))
        .unwrap();
    assert_eq!(
        record["env"]["STEP_SUITES"].as_str(),
        Some("${{ inputs.suites }}")
    );
    assert_eq!(
        record["run"].as_str(),
        Some("scripts/step-oracle.sh hosted")
    );
    let upload = steps.last().unwrap();
    assert!(upload["uses"]
        .as_str()
        .unwrap()
        .starts_with("actions/upload-artifact@"));
    assert_eq!(
        upload["if"].as_str(),
        Some("always() && steps.record.outputs.changed == 'true'")
    );
    assert_eq!(
        upload["with"]["path"].as_str(),
        Some("${{ runner.temp }}/step-answers/*.json")
    );
}

fn oracle_pin(script: &str, reader: &str) -> Result<(), &'static str> {
    let mut assignments = script
        .lines()
        .filter_map(|line| line.trim().strip_prefix("pin="));
    let pin = assignments.next().ok_or("missing recorder pin")?;
    let file;
    let pin = if pin == "$(<config/step-oracle-pin.txt)" {
        file = fs::read_to_string(root().join("config/step-oracle-pin.txt")).unwrap();
        file.trim_end_matches('\n')
    } else {
        pin
    };
    if assignments.next().is_some()
        || pin.len() != 40
        || !pin.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("invalid recorder pin");
    }
    let mut pins = reader
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("const PIN:"));
    if pins.next() != Some(&format!("const PIN: &str = \"{pin}\";")) || pins.next().is_some() {
        return Err("recorder and reader pins differ");
    }
    Ok(())
}

#[test]
fn oracle_pins_match_each_reader() {
    for (name, path) in [
        ("yaml", "crates/cbcli/tests/pyyaml_emitter.rs"),
        ("step", "crates/cbcli/tests/common/oracle.rs"),
        ("release", "xtask/tests/support/release_oracle.rs"),
    ] {
        let mut script =
            fs::read_to_string(root().join(format!("scripts/{name}-oracle.sh"))).unwrap();
        if name == "step" {
            const PIN_INPUT: &str = "pin=$(<config/step-oracle-pin.txt)";
            assert!(script.lines().any(|line| line == PIN_INPUT));
            let pin = fs::read_to_string(root().join("config/step-oracle-pin.txt")).unwrap();
            script = script.replace(PIN_INPUT, &format!("pin={}", pin.trim()));
        }
        let reader = fs::read_to_string(root().join(path)).unwrap();
        oracle_pin(&script, &reader).unwrap_or_else(|err| panic!("{name}: {err}"));
        let changed = format!("pin={}", "0".repeat(40));
        assert_eq!(
            oracle_pin(&changed, &reader),
            Err("recorder and reader pins differ")
        );
    }
}
