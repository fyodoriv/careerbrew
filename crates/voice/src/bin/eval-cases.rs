//! Native deterministic checks, model grading and owner labels.
use careerbrew_vault::json_yaml::{strict_documents, yaml_read};
use careerbrew_voice::{
    canon_value, frozen, host,
    judge::{self, Judge},
    py_repr_str, py_str, repo_root, truthy, Error, Result,
};
use regex::Regex;
use serde_json::Value;
use std::{
    env, fs,
    path::Path,
    process::{Command, ExitCode, Stdio},
};

fn cases() -> Result<Vec<Value>> {
    let folder = judge::repo_directory(&["evals", "cases"])?;
    let mut paths = fs::read_dir(&folder)?
        .map(|e| e.map(|f| f.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    let mut cases = vec![];
    for file in paths
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "yaml"))
    {
        let text = judge::read_resolved(&judge::source_path(file, &folder)?)?;
        let docs = strict_documents(&text)
            .map_err(|reason| Error::llm(format!("{}: {reason}", file.display())))?;
        for item in docs {
            let case = canon_value(&item);
            if !truthy(Some(&case)) {
                continue;
            }
            if !case.is_object() {
                return Err(Error::llm("eval case must be a mapping"));
            }
            cases.push(case);
        }
    }
    Ok(cases)
}

fn problems(errors: &[String]) {
    for e in errors {
        println!("FAIL  {e}");
    }
}

fn owner(args: &[String], cases: &[Value]) -> Result<u8> {
    let id = args.get(1).map(String::as_str);
    let (labels, mut errors) = judge::read_labels(None, id)?;
    errors.extend(judge::check_labels(&labels, cases));
    if !errors.is_empty() {
        problems(&errors);
        return Ok(1);
    }
    let mut selected = None;
    if let Some(id) = id {
        selected = judge::llm_cases(cases)
            .into_iter()
            .rev()
            .find(|c| c["id"] == id);
        if selected.is_none() {
            println!("FAIL  {id} is not an LLM-judged case; `evals/run.sh show` prints the next one to label");
            return Ok(2);
        }
    }
    let list = frozen::load()?;
    // With a frozen list, a bare `show` is `grade`: one case on screen at a time.
    if args[0] == "show" && selected.is_none() && !list.is_empty() {
        return grade(None, cases);
    }
    if args[0] == "show" && selected.is_none() {
        selected = judge::next_unlabeled(&labels, cases);
    }
    let in_list = selected
        .as_ref()
        .is_some_and(|case| list.iter().any(|e| case["id"] == e.id));
    let mut j = if in_list {
        Judge::frozen_from_config()?
    } else {
        Judge::from_config(None, None)?
    };
    if args[0] == "agreement" && !list.is_empty() {
        // No verdict reaches the person before the last grade.
        let rows = frozen::counted(&list, &labels, cases);
        // `cargo xtask metrics collect` reads the "n/60 labels" part.
        println!("frozen set: {}/{} labels", rows.len(), list.len());
        if rows.len() < list.len() {
            println!("judge agreement: not measured yet");
            return Ok(0);
        }
        let mut j = Judge::frozen_from_config()?;
        let agreement = judge::agreement(&mut j, &rows, cases)?;
        println!("{}", frozen::stats_lines(&agreement, &list).join("\n"));
        println!("{}", frozen::trust_line(&agreement, &list));
    } else if args[0] == "agreement" {
        let agreement = judge::agreement(&mut j, &labels, cases)?;
        println!("{}", judge::agreement_lines(&agreement, &j).join("\n"));
    } else if args[0] == "show" {
        if let Some(case) = selected {
            let answer = j.answer(&case)?;
            println!("{}", judge::show_text(&case, &answer, &j, &labels, cases)?);
            if in_list {
                // `grade pass|fail` records the case shown last.
                judge::write(&j.cache.join("shown"), &shown_case(&case, &answer))?;
            }
        } else {
            println!(
                "every LLM-judged case is labeled ({}); run \x60evals/run.sh agreement\x60",
                labels.len()
            );
        }
    } else {
        let case = selected.unwrap();
        let name = &args[1];
        let label = &args[2];
        let Some(answer) = j.cached_answer(&case)? else {
            println!("FAIL  no answer shown yet for {name}; run \x60evals/run.sh show {name}\x60 first, read it, then label it");
            return Ok(1);
        };
        let extra = if in_list {
            frozen::extras(&case, &j.cached_model(&case)?)?
        } else {
            Vec::new()
        };
        let n = judge::add_label_by(&case, &answer, label, None, &extra)?;
        println!(
            "labeled {name} {label} in {} ({n}/{} labels); commit the file",
            judge::labels_path().display(),
            judge::MIN_LABELS
        );
        if in_list {
            let shown = j.cache.join("shown");
            if ids(&shown)?.first() == Some(name) {
                std::fs::remove_file(&shown)?;
            }
            let (labels, _) = judge::read_labels(None, None)?;
            let done = frozen::counted(&list, &labels, cases).len();
            println!("frozen set: {done} of {} labeled", list.len());
        }
    }
    Ok(0)
}

/// The frozen case on screen, counting the labeled ones before it.
fn progress(list: &[frozen::Entry], labels: &[judge::Label], cases: &[Value]) -> String {
    let done = frozen::counted(list, labels, cases).len();
    format!(
        "frozen case {} of {}",
        (done + 1).min(list.len()),
        list.len()
    )
}

/// The list, the labels and the judge that `grade` and `report` share; `None`
/// after printing why they cannot run.
type Frozen = (Vec<frozen::Entry>, Vec<judge::Label>, Judge);

fn frozen_state(cases: &[Value]) -> Result<Option<Frozen>> {
    let list = frozen::load()?;
    if list.is_empty() {
        println!("FAIL  no evals/frozen.yaml; `eval-cases freeze` writes it");
        return Ok(None);
    }
    let (labels, mut errors) = judge::read_labels(None, None)?;
    errors.extend(judge::check_labels(&labels, cases));
    if !errors.is_empty() {
        problems(&errors);
        return Ok(None);
    }
    Ok(Some((list, labels, Judge::frozen_from_config()?)))
}

/// The ids a queue file in the cache holds, one a line.
fn ids(path: &Path) -> Result<Vec<String>> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let body = judge::read_resolved(&judge::checked_path(path)?)?;
    Ok(body.lines().map(str::to_owned).collect())
}

fn to_the_end(path: &Path, skipped: &mut Vec<String>, id: &str) -> Result<()> {
    skipped.retain(|s| s != id);
    skipped.push(id.to_owned());
    judge::write(path, &skipped.join("\n"))
}

/// Keep the id first for named labels. Bind the verdict to what was shown,
/// even when only a criterion changed and the answer cache still matches.
fn shown_case(case: &Value, answer: &str) -> String {
    format!(
        "{}\n{}\n{}",
        py_str(&case["id"]),
        frozen::case_sha(case),
        judge::digest(answer)
    )
}

/// `grade` shows the next frozen case; `grade pass|fail` records the verdict
/// on the case shown last and shows the one after it. The judge never runs.
fn grade(verdict: Option<&str>, cases: &[Value]) -> Result<u8> {
    let Some((list, mut labels, mut j)) = frozen_state(cases)? else {
        return Ok(1);
    };
    let shown = j.cache.join("shown");
    let skipped_file = j.cache.join("skipped");
    let refused_file = j.cache.join("refused");
    let mut skipped = ids(&skipped_file)?;
    if let Some(verdict) = verdict {
        let screen = ids(&shown)?;
        let id = screen.first().cloned().unwrap_or_default();
        let case = judge::llm_cases(cases).into_iter().find(|c| c["id"] == id);
        let answer = match &case {
            Some(case) => j.cached_answer(case)?,
            None => None,
        };
        let (Some(case), Some(answer)) = (case, answer) else {
            println!("FAIL  no case is on screen; run `evals/run.sh grade` first");
            return Ok(1);
        };
        if screen.join("\n") != shown_case(&case, &answer) {
            println!(
                "FAIL  the case or answer changed. Run `evals/run.sh grade` again before grading."
            );
            return Ok(1);
        }
        if verdict == "skip" {
            to_the_end(&skipped_file, &mut skipped, &id)?;
            println!("skipped {id}; it comes back at the end\n");
        } else {
            let extra = frozen::extras(&case, &j.cached_model(&case)?)?;
            judge::add_label_by(&case, &answer, verdict, None, &extra)?;
            println!("recorded {verdict} for {id}\n");
            labels = judge::read_labels(None, None)?.0;
        }
        std::fs::remove_file(&shown)?;
    }
    let mut moved = Vec::new();
    let (case, answer) = loop {
        let Some(case) = frozen::next(&list, &labels, cases, &skipped) else {
            println!(
                "all {} frozen cases are labeled; commit evals/labels.jsonl, then run `evals/run.sh report`",
                list.len()
            );
            return Ok(0);
        };
        match j.answer(&case) {
            Ok(answer) => break (case, answer),
            Err(error) if error.message.contains(host::ADDRESS_REFUSED) => {
                let id = py_str(&case["id"]);
                let mut refused = ids(&refused_file)?;
                refused.push(id.clone());
                judge::write(&refused_file, &refused.join("\n"))?;
                if moved.contains(&id) || refused.iter().filter(|r| **r == id).count() < 2 {
                    return Err(error);
                }
                println!(
                    "case {id}: its answer was refused twice; it moves to the end of the queue"
                );
                to_the_end(&skipped_file, &mut skipped, &id)?;
                moved.push(id);
            }
            Err(error) => return Err(error),
        }
    };
    let text = judge::show_text(&case, &answer, &j, &labels, cases)?;
    let body = text.split("\nlabel it: ").next().unwrap_or(&text);
    println!("{}\n{body}", progress(&list, &labels, cases));
    judge::write(&shown, &shown_case(&case, &answer))?;
    println!("grade it: evals/run.sh grade pass   (or: grade fail, grade skip)");
    Ok(0)
}

/// The one-page report on the frozen cases, written to a local file.
fn report(cases: &[Value]) -> Result<u8> {
    let Some((list, labels, mut j)) = frozen_state(cases)? else {
        return Ok(1);
    };
    let rows = frozen::counted(&list, &labels, cases);
    if rows.len() < list.len() {
        let (n, all) = (rows.len(), list.len());
        println!("FAIL  report: {n} of {all} graded; it runs after the last grade (`evals/run.sh grade`)");
        return Ok(1);
    }
    let llm = judge::llm_cases(cases);
    let mut verdicts = Vec::new();
    let mut models = std::collections::BTreeSet::new();
    for (i, entry) in list.iter().enumerate() {
        let case = llm.iter().find(|c| c["id"] == entry.id);
        let row = rows
            .iter()
            .find(|r| r.get("case").is_some_and(|c| *c == entry.id));
        let (Some(case), Some(row)) = (case, row) else {
            println!("FAIL  frozen case {} is not in evals/cases/", entry.id);
            return Ok(1);
        };
        models.extend(row.get("model").and_then(Value::as_str).map(str::to_owned));
        let answer = py_str(row.get("answer").unwrap_or(&Value::Null));
        let verdict = judge::case_verdict(&j.grade(case, &answer)?);
        verdicts.push((case.clone(), verdict));
        eprintln!("report: {}/{} {}", i + 1, list.len(), entry.id);
    }
    let agreement = judge::agreement(&mut j, &rows, cases)?;
    let answered = models.into_iter().collect::<Vec<_>>().join(", ");
    let graded = format!("{} ({})", j.judge_route.model, j.judge_route.provider);
    let page = frozen::report_page(
        (&answered, &graded),
        &list,
        &verdicts,
        &agreement,
        &rows,
        frozen::pick(cases).left_out.len(),
        &judge::today()?,
    );
    let path = j.cache.join("report.md");
    judge::write(&path, &page)?;
    println!("{page}\nwritten to {}", path.display());
    Ok(0)
}

fn skills(cases: &[Value], errors: &mut Vec<String>) -> Result<usize> {
    let folder = judge::repo_directory(&["skills"])?;
    let mut names = vec![];
    let first = Regex::new(r"(?m)^(\d+\.|First,)").unwrap();
    let iterate = Regex::new(r"(?m)^## Iterate\s*$").unwrap();
    for entry in fs::read_dir(folder)? {
        let dir = entry?.path();
        if !dir.join("SKILL.md").exists() {
            continue;
        }
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let text = judge::skill_text(&name)?;
        let (header, body) = match text.strip_prefix("---").and_then(|s| s.split_once("---")) {
            Some((front, body)) => (canon_value(&yaml_read(front).map_err(Error::llm)?), body),
            None => (Value::Null, text.as_str()),
        };
        if header["name"] != name {
            errors.push(format!("{name}: frontmatter name mismatch"));
        }
        let desc = header["description"].as_str().unwrap_or_default();
        if !desc.contains("Use when") || desc.matches("Don't use").count() > 1 {
            errors.push(format!(
                "{name}: description needs 'Use when' and at most one 'Don't use'"
            ));
        }
        let limit = first
            .find(body)
            .map_or(400, |m| body[..m.end()].chars().count() + 200);
        if name != "careerbrew-best-practices"
            && !body
                .chars()
                .take(limit)
                .collect::<String>()
                .to_lowercase()
                .contains("load \x60careerbrew-best-practices\x60")
        {
            errors.push(format!(
                "{name}: must load \x60careerbrew-best-practices\x60 before its first step"
            ));
        }
        if !iterate.is_match(body)
            || body.trim_end().rfind("## Iterate") < body.trim_end().rfind("\n## ")
        {
            errors.push(format!(
                "{name}: must end with an \x60## Iterate\x60 section"
            ));
        }
        if !dir.join("LESSONS.md").exists() {
            errors.push(format!("{name}: needs LESSONS.md for its Iterate step"));
        }
        names.push(name);
    }
    for name in &names {
        for kind in ["act", "refrain"] {
            if !cases
                .iter()
                .any(|c| c["skill"] == *name && c["should"] == kind)
            {
                errors.push(format!("{name}: no \x60should: {kind}\x60 case"));
            }
        }
    }
    for name in cases
        .iter()
        .map(|c| py_str(&c["skill"]))
        .collect::<std::collections::BTreeSet<_>>()
    {
        if !names.contains(&name) {
            errors.push(format!("case for unknown skill {name}"));
        }
    }
    Ok(names.len())
}

fn privacy_fixture(repo: &Path, command: &impl Fn(&Path) -> Command) -> std::io::Result<()> {
    fs::create_dir(repo)?;
    let git = |args: &[&str]| {
        let result = command(Path::new("git"))
            .current_dir(repo)
            .args(args)
            .output()?;
        if !result.status.success() {
            return Err(std::io::Error::other("fixture Git command failed"));
        }
        Ok(())
    };
    git(&["init", "-q", "--template="])?;
    fs::write(repo.join("clean.txt"), "Example document.\n")?;
    git(&["add", "--", "clean.txt"])
}

fn compile_cli_pattern(pattern: &str) -> std::result::Result<Regex, regex::Error> {
    // Python's strict end anchor is \Z. Keep escaped backslashes literal.
    let mut escaped = false;
    let translated: String = pattern
        .chars()
        .map(|ch| {
            let literal = if escaped && ch == 'Z' { 'z' } else { ch };
            escaped = !escaped && ch == '\\';
            literal
        })
        .collect();
    Regex::new(&translated)
}

fn cli_case(binary: &Path, c: &Value, errors: &mut Vec<String>) -> Result<bool> {
    let id = py_str(&c["id"]);
    let Some(pattern) = c["expect_regex"].as_str() else {
        errors.push(format!("{id}: missing expect_regex"));
        return Ok(false);
    };
    let expected = match compile_cli_pattern(pattern) {
        Ok(regex) => regex,
        Err(reason) => {
            errors.push(format!("{id}: invalid expect_regex: {reason}"));
            return Ok(false);
        }
    };
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let settings = [
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(root.join("data")),
        ),
        ("CAREERBREW_EVENTS", "off".into()),
        ("CAREERBREW_LLM", "off".into()),
        ("CAREERBREW_KEY_FILE", root.join("k")),
        ("CAREERBREW_BACKUP_DIRS", root.join("b")),
        ("CAREERBREW_PAIR_KEY_FILE", root.join("p")),
    ];
    let overrides = c["env"].as_object();
    if overrides
        .into_iter()
        .flatten()
        .any(|(name, _)| settings.iter().any(|(k, _)| name == k))
    {
        errors.push(format!(
            "{id}: case cannot override synthetic safety settings"
        ));
        return Ok(false);
    }
    let scan = c["cli"] == serde_json::json!(["privacy", "scan"]);
    let command = |program: &Path| {
        let mut cmd = Command::new(program);
        cmd.stdin(Stdio::null())
            .envs(settings.iter().map(|(k, v)| (*k, v)));
        for (name, value) in overrides.into_iter().flatten() {
            if !scan || !name.starts_with("GIT_") {
                cmd.env(name, py_str(value));
            }
        }
        if scan {
            // Git hooks can redirect even a command with an explicit checkout.
            for (name, _) in env::vars_os() {
                if name.as_encoded_bytes().starts_with(b"GIT_") {
                    cmd.env_remove(name);
                }
            }
            cmd.env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1");
        }
        cmd
    };
    let repo = root.join("repo");
    if scan && privacy_fixture(&repo, &command).is_err() {
        errors.push(format!("{id}: could not create the synthetic Git checkout"));
        return Ok(false);
    }
    let mut output = String::new();
    for key in ["setup", "cli"] {
        if key == "setup" && !truthy(c.get(key)) {
            continue;
        }
        let mut cmd = command(binary);
        let args = c[key]
            .as_array()
            .ok_or_else(|| Error::llm("expected argument list"))?;
        cmd.args(args.iter().map(py_str));
        if scan && key == "cli" {
            cmd.arg("--repo").arg(&repo);
        }
        let result = cmd.output()?;
        if result.status.code().is_none() || result.status.code() == Some(64) {
            errors.push(format!("{id}: native CLI unavailable for {key}"));
            return Ok(false);
        }
        output.push_str(
            &String::from_utf8(result.stdout).map_err(|_| Error::llm("non-UTF8 CLI output"))?,
        );
    }
    // Python's $ also matches immediately before a single final newline.
    // Try the intact output first for patterns that consume the newline.
    let before_newline = || {
        pattern.contains('$')
            && output
                .strip_suffix('\n')
                .is_some_and(|line| expected.is_match(line))
    };
    if !expected.is_match(&output) && !before_newline() {
        errors.push(format!(
            "{id}: output did not match /{pattern}/: {}",
            py_repr_str(&output.chars().take(200).collect::<String>())
        ));
    }
    Ok(true)
}

fn run(binary: &Path, mut cases: Vec<Value>) -> Result<u8> {
    let mut errors = vec![];
    let n = skills(&cases, &mut errors)?;
    let mut ran = 0;
    let mut llm = 0;
    for case in &cases {
        if case.get("cli").is_none() {
            llm += 1;
        } else if cli_case(binary, case, &mut errors)? {
            ran += 1;
        }
    }
    let (mut labels, issues) = judge::read_labels(None, None)?;
    errors.extend(issues);
    errors.extend(judge::check_labels(&labels, &cases));
    let mut mode = "listed";
    if env::var("EVALS_LLM").as_deref() == Ok("1") {
        // Only model requests and agreement exclude the frozen cases.
        let skip = env::var("EVALS_SKIP").unwrap_or_default();
        let skipped: std::collections::BTreeSet<_> = skip.split_whitespace().collect();
        let keep = |id: &Value| id.as_str().is_none_or(|s| !skipped.contains(s));
        cases.retain(|case| keep(&case["id"]));
        labels.retain(|row| keep(&row["case"]));
        match Judge::from_config(None, None)
            .and_then(|mut j| judge::run(&cases, &mut j, &labels, &mut |line| eprintln!("{line}")))
        {
            Ok((lines, failed)) => {
                println!("{}", lines.join("\n"));
                errors.extend(failed);
                mode = "judged";
            }
            Err(e) => errors.push(format!("judge: {}", e.message)),
        }
    } else {
        println!(
            "labels: {}/{} owner labels; EVALS_LLM=1 runs the judge on the local route",
            judge::current_labels(&labels, &cases).len(),
            judge::MIN_LABELS
        );
    }
    problems(&errors);
    println!(
        "evals: {n} skills, {ran} CLI cases run, {llm} LLM-judged cases {mode}, {} failure(s)",
        errors.len()
    );
    Ok(u8::from(!errors.is_empty()))
}

const USAGE: &str =
    "Usage: evals/run.sh [show [case] | label <case> pass|fail | agreement | grade [pass|fail|skip] | report | freeze]";

fn dispatch(args: &[String]) -> Result<u8> {
    match args {
        [cmd, binary] if cmd == "--cli" => run(Path::new(binary), cases()?),
        [cmd] if cmd == "--list" => {
            println!("{}", Value::Array(cases()?));
            Ok(0)
        }
        [cmd] if cmd == "freeze" => {
            let picked = frozen::pick(&cases()?);
            println!("{:#}", frozen::to_json(&picked));
            eprintln!(
                "{} cases frozen from {}; {} left out",
                picked.cases.len(),
                picked.pool,
                picked.left_out.len()
            );
            Ok(0)
        }
        [cmd] if cmd == "grade" => grade(None, &cases()?),
        [cmd, verdict]
            if cmd == "grade"
                && (verdict == "skip" || judge::LABELS.contains(&verdict.as_str())) =>
        {
            grade(Some(verdict), &cases()?)
        }
        [cmd] if cmd == "report" => report(&cases()?),
        [cmd] if cmd == "show" || cmd == "agreement" => owner(args, &cases()?),
        [cmd, _] if cmd == "show" => owner(args, &cases()?),
        [cmd, _, label] if cmd == "label" && judge::LABELS.contains(&label.as_str()) => {
            owner(args, &cases()?)
        }
        _ => {
            eprintln!("{USAGE}");
            Ok(2)
        }
    }
}

fn main() -> ExitCode {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if matches!(args.as_slice(), [flag] if flag == "--help" || flag == "-h")
        || matches!(args.as_slice(), [cmd, flag] if ["show", "label", "agreement", "grade", "report", "freeze"].contains(&cmd.as_str()) && (flag == "--help" || flag == "-h"))
    {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    // The route settings come from the data folder. Without the variable that is
    // `private/` in the checkout, the same default as the app.
    if env::var_os("CAREERBREW_HOME").is_none() {
        env::set_var("CAREERBREW_HOME", repo_root().join("private"));
    }
    match dispatch(&args) {
        Ok(status) => ExitCode::from(status),
        Err(e) => {
            println!("FAIL  judge: {}", e.message);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_checked_in_cli_pattern_compiles() {
        let cases = cases().unwrap();
        assert!(cases.iter().any(|case| case.get("cli").is_some()));
        for case in &cases {
            if case.get("cli").is_none() && case.get("expect_regex").is_none() {
                continue;
            }
            let id = case["id"].as_str().unwrap();
            let pattern = case["expect_regex"]
                .as_str()
                .unwrap_or_else(|| panic!("{id}: missing expect_regex"));
            compile_cli_pattern(pattern).unwrap_or_else(|reason| panic!("{id}: {reason}"));
        }
    }

    #[test]
    fn python_end_anchor_is_strict_and_an_escaped_backslash_stays_literal() {
        let strict = compile_cli_pattern(r"done\Z").unwrap();
        assert!(strict.is_match("done"));
        assert!(!strict.is_match("done\n"));
        let literal = compile_cli_pattern(r"\\Z").unwrap();
        assert!(literal.is_match(r"\Z"));
        assert!(!literal.is_match(r"\z"));
    }
}
