//! Native eval runner. The caller selects a CLI binary until the final cutover.
use careerbrew_vault::json_yaml::{strict_documents, yaml_read};
use careerbrew_voice::{
    canon_value,
    judge::{self, Judge},
    py_repr_str, py_str, truthy, Error, Result,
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
    let mut j = Judge::from_config(None, None)?;
    if args[0] == "agreement" {
        let agreement = judge::agreement(&mut j, &labels, cases)?;
        println!("{}", judge::agreement_lines(&agreement, &j).join("\n"));
    } else if args[0] == "show" {
        if let Some(case) = selected.or_else(|| judge::next_unlabeled(&labels, cases)) {
            let answer = j.answer(&case)?;
            println!("{}", judge::show_text(&case, &answer, &j, &labels, cases)?);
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
        let n = judge::add_label(&case, &answer, label, None)?;
        println!(
            "labeled {name} {label} in {} ({n}/{} labels); commit the file",
            judge::labels_path().display(),
            judge::MIN_LABELS
        );
    }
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
        if !desc.contains("Use when") || !desc.contains("Don't use") {
            errors.push(format!(
                "{name}: description needs 'Use when' and 'Don't use'"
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

fn cli_case(binary: &Path, c: &Value, errors: &mut Vec<String>) -> Result<bool> {
    let temp = tempfile::tempdir()?;
    let id = py_str(&c["id"]);
    let root = temp.path();
    let settings = [
        ("CAREERBREW_HOME", root.join("data")),
        ("CAREERBREW_EVENTS", "off".into()),
        ("CAREERBREW_LLM", "off".into()),
        ("CAREERBREW_KEY_FILE", root.join("k")),
        ("CAREERBREW_BACKUP_DIRS", root.join("b")),
        ("CAREERBREW_PAIR_KEY_FILE", root.join("p")),
    ];
    let mut output = String::new();
    for key in ["setup", "cli"] {
        if key == "setup" && !truthy(c.get(key)) {
            continue;
        }
        let mut cmd = Command::new(binary);
        cmd.stdin(Stdio::null())
            .envs(settings.iter().map(|(k, v)| (*k, v)));
        if let Some(env) = c["env"].as_object() {
            for (name, value) in env {
                if settings.iter().any(|(k, _)| name == k) {
                    errors.push(format!(
                        "{id}: case cannot override synthetic safety settings"
                    ));
                    return Ok(false);
                }
                cmd.env(name, py_str(value));
            }
        }
        let args = c[key]
            .as_array()
            .ok_or_else(|| Error::llm("expected argument list"))?;
        let result = cmd.args(args.iter().map(py_str)).output()?;
        if result.status.code() == Some(64) || result.status.code().is_none() {
            errors.push(format!("{id}: native CLI unavailable for {key}"));
            return Ok(false);
        }
        output.push_str(
            &String::from_utf8(result.stdout).map_err(|_| Error::llm("non-UTF8 CLI output"))?,
        );
    }
    let pattern = c["expect_regex"]
        .as_str()
        .ok_or_else(|| Error::llm("missing expect_regex"))?;
    let expected = Regex::new(pattern).map_err(|_| Error::llm("invalid expect_regex"))?;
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

fn run(binary: &Path, cases: &[Value]) -> Result<u8> {
    let mut errors = vec![];
    let n = skills(cases, &mut errors)?;
    let mut ran = 0;
    let mut llm = 0;
    for case in cases {
        if case.get("cli").is_none() {
            llm += 1;
        } else if cli_case(binary, case, &mut errors)? {
            ran += 1;
        }
    }
    let (labels, issues) = judge::read_labels(None, None)?;
    errors.extend(issues);
    errors.extend(judge::check_labels(&labels, cases));
    let mut mode = "listed";
    if env::var("EVALS_LLM").as_deref() == Ok("1") {
        match Judge::from_config(None, None)
            .and_then(|mut j| judge::run(cases, &mut j, &labels, &mut |line| eprintln!("{line}")))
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
            judge::current_labels(&labels, cases).len(),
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

fn main() -> ExitCode {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let result=cases().and_then(|cases|match args.as_slice(){
        [cmd,binary] if cmd=="--cli"=>run(Path::new(binary),&cases),
        [cmd] if cmd=="--list"=>{println!("{}",Value::Array(cases));Ok(0)},
        [cmd] if cmd=="show"||cmd=="agreement"=>owner(&args,&cases),
        [cmd,_] if cmd=="show"=>owner(&args,&cases),
        [cmd,_,label] if cmd=="label"&&judge::LABELS.contains(&label.as_str())=>owner(&args,&cases),
        _=>{eprintln!("usage: eval-cases --cli <binary> | --list | show [case] | label <case> pass|fail | agreement");Ok(2)}
    });
    match result {
        Ok(status) => ExitCode::from(status),
        Err(e) => {
            println!("FAIL  judge: {}", e.message);
            ExitCode::FAILURE
        }
    }
}
