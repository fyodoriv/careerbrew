//! Shared installation, agent command and hosted CI contracts from tests/unit.
use regex::Regex;
use std::{
    collections::BTreeSet,
    fs,
    io::{Read, Seek, Write},
    path::Path,
    process::{Command, Output},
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
fn tracked() -> Vec<String> {
    let files = Command::new("git")
        .args(["ls-files", "-z"])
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
            "start careerbrew for the first time (`/careerbrew`)",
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
    for heading in ["\n## Web app", "\n## Quickstart"] {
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
fn checkup_filing_and_permissions() {
    let command = text("commands/careerbrew-checkup.md");
    assert!(command.len() <= 8000 && command.encode_utf16().count() <= 8000);
    let head = command.split_once("\n---\n").unwrap().0;
    contains_all(
        head,
        &[
            "file each problem found",
            "Bash(uv run careerbrew privacy scan:*)",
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
            "uv run careerbrew privacy scan --file <draft>.title --file <draft>.md",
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
    assert!(text("docs/plugins.md").contains("last step of `/careerbrew-checkup`"));
}

#[test]
fn grind_ownership_order_and_failures() {
    let command = [
        "commands/careerbrew-grind.md",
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
        assert!(text(doc).contains("`/careerbrew-grind`"))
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
        .captures_iter(&workflow)
        .map(|c| c[1].to_owned())
        .collect();
    assert!(pinned.into_iter().eq(versions));
    let story = text("tests/e2e/us-75-visual-stories.sh");
    for check in ["check-stories.py", "pw_total visual"] {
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
    let files = tracked();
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
    for path in tracked() {
        let file = root().join(&path);
        if !file.is_file() || file.is_symlink() {
            continue;
        }
        let data = fs::read(file).unwrap();
        if data[..data.len().min(4096)].contains(&0) {
            continue;
        }
        assert!(
            !marker.is_match(&String::from_utf8_lossy(&data)),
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
        // A file keeps the timeout effective even if the child never reads stdin.
        let mut source = tempfile::tempfile().unwrap();
        source.write_all(input.as_bytes()).unwrap();
        source.rewind().unwrap();
        let mut cmd = Command::new("bash");
        cmd.args([
            "-o",
            "pipefail",
            "-c",
            &format!("out=$(cat)\n{}", assertions[0]),
        ])
        .env_remove("BASH_ENV")
        .stdin(source);
        let result = bounded(&mut cmd, 10);
        assert_eq!(result.status.success(), start.is_some());
        if start.is_none() {
            assert!(String::from_utf8(result.stdout)
                .unwrap()
                .contains("FAIL: setup did not end healthy"))
        }
    }
}

fn bounded(cmd: &mut Command, seconds: u64) -> Output {
    // A failing health assertion prints the entire input. Waiting on a
    // child with an undrained stdout pipe would deadlock on that case.
    let mut stdout = tempfile::tempfile().unwrap();
    let mut stderr = tempfile::tempfile().unwrap();
    let mut child = cmd
        .stdout(stdout.try_clone().unwrap())
        .stderr(stderr.try_clone().unwrap())
        .spawn()
        .unwrap();
    let Some(status) = child.wait_timeout(Duration::from_secs(seconds)).unwrap() else {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("{cmd:?} timed out after {seconds}s");
    };
    let read = |file: &mut fs::File| {
        file.rewind().unwrap();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        bytes
    };
    Output {
        status,
        stdout: read(&mut stdout),
        stderr: read(&mut stderr),
    }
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
        let run = || {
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
            bounded(
                cmd.arg("fast")
                    .env("CHECK_STEPS", "tasks")
                    .env("NO_CACHE", "1"),
                60,
            )
        };
        let missing = run();
        assert_eq!(missing.status.code(), Some(1), "{missing:?}");
        assert!(
            String::from_utf8_lossy(&missing.stderr)
                .contains("web/node_modules is missing -> fix: scripts/setup.sh"),
            "{missing:?}"
        );
        fs::create_dir(repo.join("web/node_modules")).unwrap();
        let ready = run();
        assert!(ready.status.success(), "{ready:?}");
        assert!(!String::from_utf8_lossy(&ready.stderr).contains("web/node_modules is missing"));
        assert!(String::from_utf8_lossy(&ready.stdout).contains("steps tasks passed"));
    }
}
