//! `careerbrew learn` (#2088), run on
//! the native program with a pinned clock. Synthetic data only.
mod common;

use std::path::PathBuf;
use std::process::Command;

use common::*;
use serde_json::{json, Value};

const T0: &str = "2026-10-26T09:00:00+00:00";
const DAY_1: &str = "2026-10-27T09:01:00+00:00";
const DAY_2: &str = "2026-10-28T09:00:00+00:00";
const DAY_7: &str = "2026-11-02T09:02:00+00:00";
const DAY_30: &str = "2026-11-25T09:00:00+00:00";

const QUEUE: &str = "  - {id: queue, section: core, title: The queue, cites: [\"repo:toyrepo/src/queue.py\"], questions: [{bloom: understand, prompt: Why?, answer: Because.}, {bloom: apply, prompt: Why?, answer: Because.}]}\n";
const WORKER: &str = "  - {id: worker, section: core, title: The worker, prereqs: [queue], cites: [\"note:01-core.md\"], questions: [{bloom: understand, prompt: Why?, answer: Because.}, {bloom: analyze, prompt: Why?, answer: Because.}]}\n";
const DEPLOY: &str = "  - {id: deploy, section: ops, title: Deploys, cites: [\"doc:runbook\"], questions: [{bloom: apply, prompt: Why?, answer: Because.}]}\n";

struct Toy {
    home: Home,
    repo: PathBuf,
}

impl Toy {
    /// A home with a small git repository and a runbook beside it.
    fn bare(id: &'static str) -> Toy {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[],
        });
        let repo = home.home.join("toyrepo");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("README.md"), "# Toy\nA queue and a worker.\n").unwrap();
        std::fs::write(repo.join("src/queue.py"), "class Queue: ...\n").unwrap();
        let init = Command::new("git")
            .args(["init", "-q"])
            .arg(&repo)
            .status()
            .unwrap();
        assert!(init.success());
        std::fs::write(home.home.join("runbook.md"), "Deploy with make ship.\n").unwrap();
        Toy { home, repo }
    }

    /// The project with its sources, one note and three concepts.
    fn staged(id: &'static str) -> Toy {
        let toy = Toy::bare(id);
        toy.start_both();
        let note = toy.file("core.md", "# Core\nQueue then worker.\n");
        toy.ok(T0, &["learn", "note", "Toy", "01-core.md", "--set", &note]);
        toy.import(&[QUEUE, WORKER, DEPLOY]);
        toy
    }

    fn start_both(&self) {
        let doc = format!("runbook:{}", self.home.home.join("runbook.md").display());
        let repo = self.repo.display().to_string();
        self.ok(
            T0,
            &[
                "learn",
                "start",
                "Toy",
                "--repo",
                &repo,
                "--doc",
                &doc,
                "--consume",
            ],
        );
    }

    fn start_repo(&self) -> String {
        let repo = self.repo.display().to_string();
        self.ok(T0, &["learn", "start", "Toy", "--repo", &repo])
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.home.home.join(name);
        std::fs::write(&path, text).unwrap();
        path.display().to_string()
    }

    fn import(&self, concepts: &[&str]) {
        let text = format!("concepts:\n{}", concepts.concat());
        let file = self.file("concepts.yaml", &text);
        self.ok(T0, &["learn", "concepts", "Toy", &file]);
    }

    /// (exit code, stdout and stderr) of one command at a pinned time.
    fn run(&self, at: &str, args: &[&str]) -> (i32, String) {
        let mut command = Command::new(BIN);
        command.args(args);
        base(&mut command, &self.home);
        command.env("CAREERBREW_NOW", at);
        let done = command.output().unwrap();
        let said = [done.stdout, done.stderr].concat();
        let code = done.status.code().unwrap();
        (code, String::from_utf8(said).unwrap())
    }

    #[track_caller]
    fn ok(&self, at: &str, args: &[&str]) -> String {
        let (code, said) = self.run(at, args);
        assert_eq!(code, 0, "{args:?}: {said}");
        said
    }

    #[track_caller]
    fn answer(
        &self,
        at: &str,
        concept: &str,
        result: &str,
        confidence: &str,
        level: &str,
        mode: &str,
    ) -> String {
        self.ok(
            at,
            &[
                "learn",
                "answer",
                "Toy",
                concept,
                "--result",
                result,
                "--confidence",
                confidence,
                "--level",
                level,
                "--mode",
                mode,
            ],
        )
    }

    fn json(&self, at: &str, action: &str) -> Value {
        let said = self.ok(at, &["learn", action, "Toy", "--json"]);
        serde_json::from_str(&said).unwrap_or_else(|error| panic!("{error}: {said}"))
    }

    fn status(&self, at: &str) -> Value {
        self.json(at, "status")
    }

    /// (mode, concept) of the next study step.
    fn next(&self, at: &str) -> (String, String) {
        let step = self.json(at, "next");
        let word = |key: &str| step[key].as_str().unwrap_or_default().to_owned();
        (word("mode"), word("concept"))
    }

    /// Answer the queue concept twice, so that it is mastered at `at`.
    fn master_queue(&self, at: &str) -> String {
        self.answer(at, "queue", "correct", "high", "understand", "quiz");
        self.answer(at, "queue", "correct", "high", "apply", "quiz")
    }
}

fn step(mode: &str, concept: &str) -> (String, String) {
    (mode.to_owned(), concept.to_owned())
}

#[test]
fn quiz_can_repeat_apply_or_advance_over_a_missing_level() {
    let toy = Toy::bare("learn-advance");
    toy.start_repo();
    toy.import(&[QUEUE]);
    toy.answer(T0, "queue", "correct", "high", "apply", "quiz");
    assert_eq!(toy.json(T0, "next")["level"], "apply");
    toy.import(&[&QUEUE.replace("bloom: apply", "bloom: evaluate")]);
    assert_eq!(toy.json(T0, "next")["level"], "evaluate");
}

#[test]
fn a_missing_apply_question_does_not_block_another_lesson() {
    let toy = Toy::bare("learn-skip");
    toy.start_repo();
    let basic = QUEUE.replace(", {bloom: apply, prompt: Why?, answer: Because.}", "");
    let other = QUEUE
        .replace("id: queue", "id: jobs")
        .replace("The queue", "Jobs");
    toy.import(&[&basic, &other]);
    toy.answer(T0, "queue", "correct", "high", "understand", "teach");
    let next = toy.json(T0, "next");
    assert_eq!(next["concept"], "jobs");
    assert_eq!(
        next["skipped"],
        json!([{"concept":"queue","level":"apply"}])
    );
    let text = toy.ok(T0, &["learn", "next", "Toy"]);
    assert!(
        text.lines()
            .any(|line| line.contains("queue") && line.contains("apply")),
        "{text}"
    );
}

#[test]
fn changed_title_names_the_lost_credit_and_how_to_restore_it() {
    let toy = Toy::bare("learn-title");
    toy.start_repo();
    toy.import(&[QUEUE]);
    toy.master_queue(T0);
    let path = toy.file(
        "replacement.yaml",
        &format!("concepts:\n{}", QUEUE.replace("The queue", "Retry limits")),
    );
    let text = toy.ok(T0, &["learn", "concepts", "Toy", &path]);
    assert!(
        text.lines()
            .any(|line| line.contains("queue") && line.contains("old title")),
        "{text}"
    );
    toy.import(&[QUEUE]);
    assert_eq!(toy.status(T0)["mastered"], 1);
    let output = toy.ok(T0, &["learn", "concepts", "Toy", &path, "--json"]);
    let result: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(result["changed_titles"], json!(["queue"]));
    assert_eq!(toy.status(T0)["mastered"], 0);
}

#[test]
fn legacy_mastery_survives_reads_and_needs_a_real_review() {
    let toy = Toy::bare("learn-legacy");
    std::fs::create_dir_all(&toy.home.data).unwrap();
    std::fs::write(toy.home.data.join(".plaintext"), "").unwrap();
    toy.start_repo();
    let basic = QUEUE.replace(", {bloom: apply, prompt: Why?, answer: Because.}", "");
    toy.import(&[&basic]);
    let folder = toy.home.data.join("learn/toy");
    let log = ["understand", "apply"]
        .map(|level| {
            json!({
                "concept":"queue","section":"core","mode":"quiz","result":"correct",
                "confidence":"high","level":level,"at":T0,"mastered":level=="apply"
            })
            .to_string()
                + "\n"
        })
        .concat();
    let model = json!({"retests":{"queue":[{"kind":"+1d","due":DAY_1}]}}).to_string();
    std::fs::write(folder.join("log.jsonl"), &log).unwrap();
    std::fs::write(folder.join("model.json"), &model).unwrap();
    assert_eq!(toy.status(DAY_2)["mastered"], 1);
    let next = toy.ok(DAY_2, &["learn", "next", "Toy"]);
    assert!(
        next.starts_with("retest:") && next.contains("ask at understand:"),
        "{next}"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("log.jsonl")).unwrap(),
        log
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("model.json")).unwrap(),
        model
    );
    toy.import(&[QUEUE]);
    let review = toy.json(DAY_2, "next");
    assert_eq!(review["mode"], "retest");
    assert_eq!(review["question"]["bloom"], "apply");
}

#[test]
fn collection_error_is_allowed_only_when_the_pr_passes() {
    let mut toy = replay_toy("learn-collection");
    fake_tools(
        &mut toy.home,
        &[(
            "collect",
            r#"
if /usr/bin/grep -q cleanup src/queue.py; then
    echo "PASSED tests/test_queue.py::test_queue[$PWD/tests/test_queue.py]"
    exit 0
fi
echo 'ERROR collecting tests/test_queue.py'; exit 2"#,
        )],
    );
    let path = toy.home._dir.path().join("fake-bin/collect");
    let args = [
        "learn",
        "replay",
        "start",
        "toy",
        "7",
        "--python",
        path.to_str().unwrap(),
    ];
    toy.ok(T0, &args);
    let folder = toy.home.data.join("learn/toy/replay");
    assert!(!std::fs::read_to_string(folder.join("7/src/queue.py"))
        .unwrap()
        .contains("cleanup"));
    let check = ["learn", "replay", "check", "toy", "7"];
    assert_ne!(toy.run(T0, &check).0, 0);
    std::fs::write(folder.join("7/src/queue.py"), "# cleanup").unwrap();
    assert!(toy.ok(T0, &check).contains("PR #7: pass"));
    let message = toy.ok(T0, &args);
    for name in ["7", "7.json"] {
        let source = folder.join(name);
        assert!(message.contains(source.to_str().unwrap()), "{message}");
        std::fs::rename(&source, folder.join(format!("saved-{name}"))).unwrap();
    }
    toy.ok(T0, &args);
}

#[test]
fn replay_saves_a_grade_with_non_utf8_test_output() {
    let mut toy = replay_toy("learn-output-bytes");
    fake_tools(
        &mut toy.home,
        &[(
            "bytes",
            r#"
if test -f solved; then
    printf '\377\rPASSED tests/test_queue.py::test_queue\r\n'
    printf '\377\r\n' >&2
elif test -f solution-marker; then
    echo 'PASSED tests/test_queue.py::test_queue'
else
    echo 'FAILED tests/test_queue.py::test_queue'
    exit 1
fi"#,
        )],
    );
    let runner = toy.home._dir.path().join("fake-bin/bytes");
    toy.ok(
        T0,
        &[
            "learn",
            "replay",
            "start",
            "toy",
            "7",
            "--python",
            runner.to_str().unwrap(),
        ],
    );
    let project = toy.home.data.join("learn/toy");
    std::fs::write(project.join("replay/7/solved"), "").unwrap();
    let out = toy.ok(T0, &["learn", "replay", "check", "toy", "7"]);
    assert!(out.contains("PR #7: pass"), "{out}");
    let row: Value =
        serde_json::from_slice(&std::fs::read(project.join("replay.jsonl")).unwrap()).unwrap();
    assert_eq!(row["pr"], 7);
    assert_eq!(row["passed"], true);
}

fn replay_toy(id: &'static str) -> Toy {
    let toy = Toy::bare(id);
    std::fs::create_dir_all(&toy.home.data).unwrap();
    std::fs::write(toy.home.data.join(".plaintext"), "").unwrap();
    toy.start_repo();
    let commit = |subject: &str| {
        for args in [
            vec!["add", "."],
            vec![
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                subject,
            ],
        ] {
            assert!(Command::new("git")
                .current_dir(&toy.repo)
                .args(args)
                .status()
                .unwrap()
                .success());
        }
    };
    commit("initial");
    std::fs::create_dir(toy.repo.join("tests")).unwrap();
    toy.file(
        "toyrepo/tests/test_queue.py",
        "def test_queue(): assert True\n",
    );
    toy.file("toyrepo/src/queue.py", "class Queue: ...  # cleanup\n");
    toy.file("toyrepo/solution-marker", "merged");
    commit("refactor: tidy queue (#7)");
    toy
}

#[test]
fn replay_start_runs_path_and_checkout_venv_interpreters() {
    let mut toy = replay_toy("learn-interpreters");
    let home = &mut toy.home;
    let project_bin = toy.repo.join(".venv/bin");
    std::fs::create_dir_all(&project_bin).unwrap();
    let checkout = home._dir.path().join("checkout");
    std::fs::create_dir(&checkout).unwrap();
    with_env(home, "CAREERBREW_NATIVE_REPO", checkout.to_str().unwrap());
    let path_bin = home._dir.path().join("bin");
    std::fs::create_dir(&path_bin).unwrap();
    std::os::unix::fs::symlink("/usr/bin/git", path_bin.join("git")).unwrap();
    // PATH may include the learned environment through a directory alias.
    let alias = home._dir.path().join("project-bin");
    std::os::unix::fs::symlink(&project_bin, &alias).unwrap();
    let selected = home._dir.path().join("selected");
    std::fs::create_dir(&selected).unwrap();
    let path_python = selected.join("python3");
    {
        // Model pytest installed with pip --user. Isolated mode and -s hide it.
        let user_base = home._dir.path().join("user-site");
        std::fs::create_dir(&user_base).unwrap();
        std::fs::write(user_base.join("pytest"), "").unwrap();
        with_env(home, "PYTHONUSERBASE", user_base.to_str().unwrap());
        common::fake_tools(
            home,
            &[
                ("forbidden", r#"echo ran > "$HOME/project-ran""#),
                ("unsuitable", r#"echo checked > "$HOME/probed"; exit 1"#),
                (
                    "usable",
                    r#"
if [ "$*" != "-m pytest --version" ]; then
    if [ -f solution-marker ]; then echo 'PASSED tests/test_queue.py::test_queue'; exit 0; fi
    echo 'FAILED tests/test_queue.py::test_queue'; exit 1
fi
[ "$PWD" = / ] && [ -z "$CAREERBREW_HOME$CAREERBREW_KEY_FILE$PYTHONHOME$PYTHONPATH" ] || exit 1
[ -z "$PYTHONNOUSERSITE" ] && [ -f "$PYTHONUSERBASE/pytest" ] || exit 1
[ "$*" = "-m pytest --version" ]"#,
                ),
            ],
        );
        let bin = home._dir.path().join("fake-bin");
        for (tool, dir) in [
            ("forbidden", &project_bin),
            ("unsuitable", &path_bin),
            ("usable", &selected),
        ] {
            std::os::unix::fs::symlink(bin.join(tool), dir.join("python3")).unwrap();
        }
        home.path = std::env::join_paths([&alias, &path_bin, &selected])
            .unwrap()
            .into_string()
            .unwrap();
    }

    let folder = home.data.join("learn/toy/replay");
    let check = |python: &std::path::Path| {
        toy.ok(T0, &["learn", "replay", "start", "toy", "7"]);
        let task: Value =
            serde_json::from_slice(&std::fs::read(folder.join("7.json")).unwrap()).unwrap();
        assert_eq!(task["cmd"][0], python.to_str().unwrap());
    };
    check(&path_python);
    assert!(!toy.home.home.join("project-ran").exists());
    assert!(toy.home.home.join("probed").exists());
    for name in ["7", "7.json"] {
        std::fs::rename(folder.join(name), folder.join(format!("path-{name}"))).unwrap();
    }
    let venv = checkout.join(".venv/bin");
    std::fs::create_dir_all(&venv).unwrap();
    let checkout_python = venv.join("python");
    std::os::unix::fs::symlink(&path_python, &checkout_python).unwrap();
    check(&checkout_python);
}

#[test]
fn replay_needs_a_real_failure_before_work() {
    let mut toy = replay_toy("learn-before");
    fake_tools(
        &mut toy.home,
        &[
            ("green", "echo 'PASSED tests/test_queue.py::test_queue'"),
            (
                "broken",
                "echo 'ERROR collecting tests/test_queue.py'; exit 1",
            ),
            (
                "red",
                "echo 'PASSED tests/test_queue.py::other'
if test -e solved || test -e solution-marker; then
    echo 'PASSED tests/test_queue.py::test_queue'
elif ! test -e skipped; then
    echo 'FAILED tests/test_queue.py::test_queue - assertion'
    exit 1
fi",
            ),
        ],
    );
    let folder = toy.home.data.join("learn/toy/replay");
    let start = |tool: &str| {
        let path = toy.home._dir.path().join("fake-bin").join(tool);
        toy.run(
            T0,
            &[
                "learn",
                "replay",
                "start",
                "toy",
                "7",
                "--python",
                path.to_str().unwrap(),
            ],
        )
    };
    let check = || toy.run(T0, &["learn", "replay", "check", "toy", "7"]);
    for (tool, message) in [
        (
            "green",
            "The tests already pass before the PR. Pick another exercise.",
        ),
        (
            "broken",
            "the tests fail on the PR itself: ERROR collecting tests/test_queue.py",
        ),
        ("absent", "could not run"),
    ] {
        let (code, out) = start(tool);
        assert_ne!(code, 0, "{out}");
        assert!(out.contains(message), "{out}");
        assert!(!folder.join("7.json").exists() && !folder.join("7").exists());
        assert_ne!(check().0, 0);
    }
    let measure = |tool: &str| {
        let path = toy.home._dir.path().join("fake-bin").join(tool);
        let text = toy.ok(
            T0,
            &[
                "learn",
                "replay",
                "measure",
                "--repo",
                toy.repo.to_str().unwrap(),
                "--python",
                path.to_str().unwrap(),
                "--json",
            ],
        );
        serde_json::from_str::<Value>(&text).unwrap()
    };
    assert_eq!(measure("green")["runnable"], 0);
    assert_eq!(
        measure("broken")["rows"][0]["why"],
        "the tests fail on the PR itself: ERROR collecting tests/test_queue.py"
    );
    assert_eq!(measure("red")["runnable"], 1);
    let (code, out) = start("red");
    assert_eq!(code, 0, "{out}");
    std::fs::write(folder.join("7/skipped"), "").unwrap();
    assert_ne!(check().0, 0);
    std::fs::write(folder.join("7/solved"), "").unwrap();
    assert!(check().1.contains("PR #7: pass"));
}

#[test]
fn one_basic_question_cannot_supply_apply_credit() {
    let toy = Toy::bare("learn-level");
    toy.start_repo();
    let basic = QUEUE
        .replace(", {bloom: apply, prompt: Why?, answer: Because.}", "")
        .replace("Why?", "Why use a queue?");
    toy.import(&[&basic]);
    toy.answer(T0, "queue", "correct", "high", "understand", "quiz");
    let next = toy.ok(T0, &["learn", "next", "Toy"]);
    assert!(
        next.contains("No apply question is there. Add one before mastery."),
        "{next}"
    );
    assert!(next.contains("careerbrew learn concepts"));
    assert!(!toy
        .answer(T0, "queue", "correct", "high", "apply", "quiz")
        .contains("mastered"));
    assert_eq!(toy.status(T0)["mastered"], 0);
    toy.import(&[QUEUE]);
    assert_eq!(toy.json(T0, "next")["level"], "apply");
}

#[test]
fn wording_keeps_credit_but_a_reused_id_does_not() {
    let toy = Toy::bare("learn-subject");
    toy.start_repo();
    toy.import(&[QUEUE]);
    toy.master_queue(T0);
    let path = toy.home.data.join("learn/toy/log.jsonl");
    let before = std::fs::read(&path).unwrap();
    for n in 1..=10 {
        toy.import(&[&QUEUE.replace("Why?", &format!("Why use a queue here {n}?"))]);
        assert_eq!(toy.status(T0)["mastered"], 1);
    }
    toy.import(&[&QUEUE
        .replace("The queue", "Retry limits")
        .replace("Why?", "How many tries?")
        .replace("Because.", "Three.")]);
    for at in [T0, DAY_7] {
        let next = toy.ok(at, &["learn", "next", "Toy"]);
        assert!(next.starts_with("teach: Retry limits"), "{next}");
        let status = toy.status(at);
        assert_eq!(status["mastered"], 0);
        assert_eq!(status["due_retests"], 0);
        assert_eq!(status["due_reviews"], 0);
        assert!(toy.ok(at, &["learn", "list"]).contains("0/1 mastered"));
    }
    assert_eq!(std::fs::read(path).unwrap(), before);
    assert!(!toy
        .answer(DAY_7, "queue", "correct", "high", "apply", "quiz")
        .contains("mastered"));
}

/// Every file of a folder outside `.git`, as relative names in order.
fn tree(root: &std::path::Path) -> Vec<String> {
    let mut folders = vec![root.to_owned()];
    let mut names = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with(".git") {
                continue;
            }
            if path.is_dir() {
                folders.push(path.clone());
            }
            names.push(path.strip_prefix(root).unwrap().display().to_string());
        }
    }
    names.sort();
    names
}

#[test]
fn a_start_reads_the_repository_in_place_and_seals_the_fetched_text() {
    let toy = Toy::bare("learn-start");
    let before = tree(&toy.repo);
    toy.start_both();
    assert_eq!(
        tree(&toy.repo),
        before,
        "nothing is written in the repository"
    );
    assert!(
        !toy.home.home.join("runbook.md").exists(),
        "--consume removes it"
    );
    let stored = toy.home.data.join("learn/toy/inputs/doc/runbook.md");
    let sealed = std::fs::read(&stored).unwrap();
    assert!(!sealed.windows(9).any(|part| part == b"make ship"));
    let keys = |create| {
        let key = std::path::Path::new(&toy.home.key);
        careerbrew_vault::synthetic::key_for_data(&toy.home.data, key, create)
    };
    let store = careerbrew_vault::store::Store::new(&toy.home.data, true, &keys);
    let read = |path: &std::path::Path| store.read_text(path, None, false).unwrap().unwrap();
    assert_eq!(read(&stored), "Deploy with make ship.\n");
    let manifest = read(&toy.home.data.join("learn/toy/manifest.json"));
    let manifest: Value = serde_json::from_str(&manifest).unwrap();
    let mut keys: Vec<_> = manifest["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["key"].as_str().unwrap())
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["doc:runbook", "repo:toyrepo"]);
    assert_eq!(toy.status(T0)["sources"], 2);
}

#[test]
fn a_second_start_names_the_changed_sources_and_keeps_them_stale() {
    let toy = Toy::bare("learn-fresh");
    toy.start_repo();
    assert!(toy.start_repo().contains("changed: none; unchanged: 1"));
    assert_eq!(toy.status(T0)["stale"], json!([]));
    std::fs::write(toy.repo.join("README.md"), "# Toy\nNow with retries.\n").unwrap();
    assert!(toy
        .start_repo()
        .contains("changed: repo:toyrepo; unchanged: 0"));
    toy.start_repo();
    assert_eq!(toy.status(T0)["stale"], json!(["repo:toyrepo"]));
    // Reimporting a concept clears staleness for the whole repository.
    toy.import(&[QUEUE]);
    assert_eq!(toy.status(T0)["stale"], json!([]));
}

#[test]
fn the_concept_check_names_each_fault_and_blocks_the_import() {
    let toy = Toy::staged("learn-check");
    let bad = "concepts:\n  - {id: a, section: s, title: A, prereqs: [b], cites: [\"repo:toyrepo/missing.py\"], questions: [{bloom: remember, prompt: Why?, answer: Because.}]}\n  - {id: b, section: s, title: B, prereqs: [a], cites: [\"note:01-core.md\"], questions: [{bloom: apply, prompt: Why?, answer: Because., options: [x, y, z], misconceptions: [one]}]}\n";
    let file = toy.file("bad.yaml", bad);
    let saved = toy.home.data.join("learn/toy/concepts.yaml");
    let before = std::fs::read(&saved).unwrap();
    for args in [
        &["learn", "concepts", "Toy", &file, "--check"][..],
        &["learn", "concepts", "Toy", &file],
    ] {
        let (code, said) = toy.run(T0, args);
        assert_ne!(code, 0, "{said}");
        for fault in [
            "citation repo:toyrepo/missing.py",
            "cycle",
            "pure recall",
            "misconception",
        ] {
            assert!(said.contains(fault), "{args:?} {fault}: {said}");
        }
    }
    assert_eq!(std::fs::read(&saved).unwrap(), before);
    let good = format!("concepts:\n{QUEUE}{WORKER}{DEPLOY}");
    let good = toy.file("good.yaml", &good);
    toy.ok(T0, &["learn", "concepts", "Toy", &good, "--check"]);
}

#[test]
fn the_concept_check_fails_a_list_under_a_wrong_key() {
    let toy = Toy::staged("learn-wrong-key");
    let file = toy.file("wrong.yaml", &format!("concept:\n{QUEUE}"));
    let (code, said) = toy.run(T0, &["learn", "concepts", "Toy", &file, "--check"]);
    assert_eq!(code, 1, "{said}");
    assert!(said.contains("no `concepts:` list"), "{said}");
    assert!(!said.contains("concepts check: pass"), "{said}");
}

#[test]
fn a_cite_that_leaves_the_repository_is_refused() {
    let toy = Toy::staged("learn-outside");
    toy.file("outside.md", "x");
    let outside = QUEUE.replace("src/queue.py", "../outside.md");
    let file = toy.file("out.yaml", &format!("concepts:\n{outside}"));
    let (code, said) = toy.run(T0, &["learn", "concepts", "Toy", &file, "--check"]);
    assert_ne!(code, 0, "{said}");
    assert!(
        said.contains("citation repo:toyrepo/../outside.md"),
        "{said}"
    );
}

#[test]
fn every_taught_concept_gets_a_spaced_review() {
    let toy = Toy::staged("learn-taught");
    toy.answer(T0, "queue", "correct", "high", "understand", "teach");
    toy.answer(T0, "worker", "partial", "medium", "understand", "teach");
    toy.answer(T0, "deploy", "wrong", "low", "apply", "pretest");
    let status = toy.status(T0);
    assert_eq!(status["taught"], 2);
    assert_eq!(status["scheduled_share"].as_f64(), Some(1.0));
}

#[test]
fn mastery_needs_two_sure_correct_answers_one_at_apply() {
    let toy = Toy::staged("learn-mastery");
    for (confidence, level, mode) in [
        ("high", "apply", "pretest"),
        ("low", "apply", "quiz"),
        ("high", "understand", "quiz"),
    ] {
        let said = toy.answer(T0, "queue", "correct", confidence, level, mode);
        assert!(!said.contains("mastered"), "{mode} {confidence}: {said}");
    }
    let said = toy.answer(T0, "queue", "correct", "medium", "apply", "quiz");
    assert!(said.contains("mastered"), "{said}");
    assert_eq!(toy.status(T0)["sections"]["core"]["mastered"], 1);
}

#[test]
fn a_mastered_concept_is_retested_after_one_and_seven_days() {
    let toy = Toy::staged("learn-retests");
    toy.master_queue(T0);
    assert_eq!(toy.status("2026-10-26T10:00:00+00:00")["due_retests"], 0);
    assert_eq!(toy.next(DAY_1), step("retest", "queue"));
    toy.answer(DAY_1, "queue", "correct", "high", "apply", "retest");
    assert_eq!(toy.status(DAY_7)["due_retests"], 1);
    toy.answer(DAY_7, "queue", "wrong", "high", "apply", "retest");
    let status = toy.status(DAY_7);
    assert_eq!(status["retest_retained_7d"].as_f64(), Some(0.0));
    assert!(status["brier"].is_number(), "{status}");
}

#[test]
fn a_missed_retest_takes_mastery_away_until_it_is_earned_again() {
    let toy = Toy::staged("learn-missed");
    toy.master_queue(T0);
    let said = toy.answer(DAY_1, "queue", "wrong", "high", "apply", "retest");
    assert!(!said.contains("mastered"), "{said}");
    assert_eq!(toy.status(DAY_1)["sections"]["core"]["mastered"], 0);
    assert_eq!(toy.status("2026-11-03T09:00:00+00:00")["due_retests"], 0);
    assert!(toy.master_queue(DAY_1).contains("mastered"));
    assert_eq!(
        toy.next(DAY_2.replace("09:00", "09:02").as_str()),
        step("retest", "queue")
    );
}

#[test]
fn each_section_starts_with_a_pretest_and_prerequisites_come_first() {
    let toy = Toy::staged("learn-order");
    assert_eq!(toy.next(T0), step("pretest", "queue"));
    toy.answer(T0, "queue", "dontknow", "low", "understand", "pretest");
    let second = toy.json(T0, "next");
    assert_eq!(second["mode"], "pretest");
    assert_eq!(second["concept"], "deploy");
    assert_eq!(second["section"], "ops");
    toy.answer(T0, "deploy", "wrong", "low", "apply", "pretest");
    let (mode, concept) = toy.next(T0);
    assert_eq!(mode, "teach");
    assert_ne!(concept, "worker", "the worker waits for the queue");
}

#[test]
fn the_learn_deck_and_the_interview_deck_stay_apart() {
    let toy = Toy::staged("learn-decks");
    toy.answer(T0, "queue", "correct", "high", "understand", "quiz");
    // A learn answer keeps no review state in the interview deck.
    assert!(!toy.home.data.join("tutor/card-state.json").exists());
    toy.ok(T0, &["cards", "add", "Two sum?", "A hash map."]);
    // A month later each deck offers its own cards only.
    assert_eq!(toy.status(DAY_30)["due_reviews"], 1);
    assert_eq!(toy.next(DAY_30), step("review", "queue"));
    let interview = toy.ok(DAY_30, &["cards", "next", "--json"]);
    assert!(interview.contains("Two sum?"), "{interview}");
    for concept in ["queue", "worker", "deploy"] {
        let id = format!("\"id\": \"{concept}\"");
        assert!(!interview.contains(&id), "{interview}");
    }
}

#[test]
fn a_removed_concept_does_not_break_the_next_step_or_the_status() {
    let toy = Toy::staged("learn-removed");
    toy.master_queue(T0);
    toy.import(&[DEPLOY]);
    assert_eq!(toy.next(DAY_2).1, "deploy");
    let status = toy.status(DAY_2);
    assert_eq!(status["due_retests"], 0);
    assert_eq!(status["concepts"], 1);
}

#[test]
fn a_concept_that_is_forgotten_often_is_flagged_and_stays_answerable() {
    let toy = Toy::staged("learn-leech");
    std::fs::write(toy.home.data.join(".plaintext"), "").unwrap();
    let mut leech = false;
    for round in 0..12 {
        // One correct answer, a month, then a miss at the review.
        let first = chrono::NaiveDate::from_ymd_opt(2026, 10, 26).unwrap();
        let day = first + chrono::Duration::days(31 * round);
        let later = day + chrono::Duration::days(30);
        let [day, later] = [day, later].map(|date| format!("{date}T09:00:00+00:00"));
        toy.answer(&day, "queue", "correct", "high", "apply", "quiz");
        if round == 11 {
            let mut child = Command::new(std::env::current_exe().unwrap());
            base(&mut child, &toy.home);
            let done = child
                .args([
                    "--exact",
                    "last_review_returns_the_leech_field",
                    "--nocapture",
                ])
                .env("LAST_REVIEW_AT", &later)
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
            assert!(String::from_utf8_lossy(&done.stdout).contains("checked final review"));
            continue;
        }
        let said = toy.answer(&later, "queue", "wrong", "high", "apply", "review");
        leech |= said.contains("leech");
    }
    assert!(leech);
    assert_eq!(toy.status("2027-12-01T09:00:00+00:00")["answers"], 24);
    let log = std::fs::read_to_string(toy.home.data.join("learn/toy/log.jsonl")).unwrap();
    let saved: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(saved.iter().any(|row| row["leech"] == true), "{log}");
    assert_eq!(
        saved.iter().filter(|row| row["mode"] == "review").count(),
        12,
        "{log}"
    );
}

// The vault reads its key path from the environment. Isolate it from parallel tests.
#[test]
fn last_review_returns_the_leech_field() {
    let Ok(later) = std::env::var("LAST_REVIEW_AT") else {
        return;
    };
    let root = careerbrew_learn::root().unwrap();
    let last = careerbrew_learn::project::answer(
        &root,
        "Toy",
        "queue",
        "wrong",
        "high",
        "apply",
        "review",
        "open",
        None,
        Some(later.parse().unwrap()),
    )
    .unwrap();
    assert!(last["leech"].is_boolean(), "{last}");
    println!("checked final review");
}

#[test]
fn a_corporate_machine_runs_learn() {
    let toy = Toy::staged("learn-corporate");
    std::fs::write(toy.home.data.join("machine.yaml"), "role: corporate\n").unwrap();
    assert_eq!(toy.status(T0)["concepts"], 3);
}

/// The rule that replaced BKT never calls an unknown concept mastered: a
/// person who does not know it is right only by a guess, with low confidence.
/// Every such history of up to six answers is tried.
#[test]
fn guesses_and_misses_never_reach_mastery() {
    let levels = ["remember", "understand", "apply", "analyze"];
    let kinds = [("correct", "low"), ("wrong", "medium"), ("wrong", "high")];
    let mut histories: Vec<Vec<Value>> = vec![vec![]];
    for answer in 0..6 {
        let level = levels[(answer + 1).min(3)];
        histories = histories
            .iter()
            .flat_map(|rows| {
                kinds.map(|(result, confidence)| {
                    let mut longer = rows.clone();
                    longer.push(json!({"mode": "quiz", "result": result, "confidence": confidence, "level": level}));
                    longer
                })
            })
            .collect();
        for rows in &histories {
            assert!(!careerbrew_learn::project::mastered(rows), "{rows:?}");
        }
    }
}

#[test]
fn damaged_replay_history_stops_before_running_the_task() {
    let toy = Toy::staged("bad-replay-log");
    let history = toy.home.data.join("learn/toy/replay.jsonl");
    std::fs::write(&history, "{").unwrap();
    let (code, said) = toy.run(T0, &["learn", "replay", "check", "Toy", "7"]);
    assert_ne!(code, 0);
    assert!(said.contains("replay.jsonl"), "{said}");
    assert_eq!(std::fs::read_to_string(history).unwrap(), "{");
}

#[test]
fn linked_schedule_folder_accepts_reviews_but_state_link_survives() {
    let toy = Toy::staged("linked-schedule");
    let schedule = toy.home.data.join("learn/toy/srs");
    let outside = toy.home.home.join("outside");
    std::fs::rename(&schedule, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &schedule).unwrap();
    let answer = || {
        toy.run(
            T0,
            &[
                "learn",
                "answer",
                "Toy",
                "queue",
                "--mode",
                "recall",
                "--result",
                "wrong",
                "--confidence",
                "low",
                "--level",
                "understand",
            ],
        )
    };
    let (code, said) = answer();
    assert_eq!(code, 0, "{said}");
    let state = outside.join("card-state.json");
    let meta = outside.join("card-meta.json");
    let suspended = outside.join("suspended");
    std::fs::write(&suspended, r#"{"suspended":["queue"]}"#).unwrap();
    std::os::unix::fs::symlink(&suspended, &meta).unwrap();
    let (code, said) = answer();
    assert_ne!(code, 0);
    assert!(said.contains("card-meta.json"), "{said}");
    assert!(meta.is_symlink());
    std::fs::remove_file(meta).unwrap();
    let target = outside.join("original");
    std::fs::rename(&state, &target).unwrap();
    std::os::unix::fs::symlink(&target, &state).unwrap();
    let (code, said) = answer();
    assert_ne!(code, 0);
    assert!(said.contains("card-state.json"), "{said}");
    assert!(state.is_symlink());
}

#[test]
fn interrupted_recall_keeps_the_original_grade_across_midnight() {
    let toy = Toy::bare("retry-recall");
    std::fs::create_dir_all(&toy.home.data).unwrap();
    std::fs::write(toy.home.data.join(".plaintext"), "").unwrap();
    toy.start_repo();
    toy.import(&[QUEUE]);
    let project = toy.home.data.join("learn/toy");
    let state = project.join("srs/card-state.json");
    let args = [
        "learn",
        "answer",
        "Toy",
        "queue",
        "--mode",
        "recall",
        "--result",
        "wrong",
        "--confidence",
        "low",
        "--level",
        "understand",
    ];
    let lock = project.join("srs/.card-reviews.jsonl.lock");
    std::fs::create_dir(&lock).unwrap();
    assert_eq!(toy.run(T0, &args).0, 2);
    let first = std::fs::read(&state).unwrap();
    let mut pretest = args;
    pretest[5] = "pretest";
    toy.ok(T0, &pretest);
    std::fs::remove_dir(lock).unwrap();
    toy.ok(DAY_1, &args);
    assert_eq!(std::fs::read(&state).unwrap(), first);
    for log in ["srs/card-reviews.jsonl", "log.jsonl"] {
        let text = std::fs::read_to_string(project.join(log)).unwrap();
        assert_eq!(text.lines().count(), if log == "log.jsonl" { 2 } else { 1 });
        let row: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
        assert_eq!(row["at"], T0);
    }
    let log_lock = project.join(".log.jsonl.lock");
    if log_lock.is_file() {
        std::fs::remove_file(&log_lock).unwrap();
    }
    std::fs::create_dir(&log_lock).unwrap();
    assert_eq!(toy.run(DAY_1, &args).0, 2);
    std::fs::remove_dir(log_lock).unwrap();
    let second = std::fs::read(&state).unwrap();
    assert_ne!(second, first);
    std::fs::write(&state, "{").unwrap();
    let (code, message) = toy.run(DAY_1, &args);
    assert_eq!(code, 2);
    assert!(message.contains("card-state.json"));
    std::fs::write(&state, second).unwrap();
    toy.ok(DAY_1, &args);
    for log in ["srs/card-reviews.jsonl", "log.jsonl"] {
        assert_eq!(
            std::fs::read_to_string(project.join(log))
                .unwrap()
                .lines()
                .count(),
            if log == "log.jsonl" { 3 } else { 2 }
        );
    }
}
