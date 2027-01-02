//! Story requirements, workflow contracts and Linux visual evidence.
use crate::workflows;
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
};

macro_rules! re {
    ($pat:expr) => {{
        static RE: std::sync::LazyLock<Regex> =
            std::sync::LazyLock::new(|| Regex::new($pat).unwrap());
        &*RE
    }};
}

fn files(dir: &Path) -> Vec<String> {
    let mut names = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect::<Vec<_>>();
    names.sort();
    names
}

fn workflow_checks(root: &Path, errors: &mut Vec<String>) -> Vec<String> {
    let guide = fs::read_to_string("docs/agent-hosts.md").unwrap_or_default();
    let mappings = re!(r"(?m)^\| \x60([^\x60]+)\x60 \|")
        .captures_iter(&guide)
        .map(|m| m[1].to_owned())
        .collect::<BTreeSet<_>>();
    let items = workflows::inventory(root, errors);
    let skills = items
        .iter()
        .filter(|(skill, _)| *skill)
        .map(|(_, p)| {
            p.parent()
                .unwrap()
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .to_string()
        })
        .collect::<Vec<_>>();
    let aliases = skills
        .iter()
        .map(|path| {
            path.rsplit('/')
                .next()
                .unwrap()
                .trim_start_matches("careerbrew-")
        })
        .collect::<Vec<_>>();
    for (skill, path) in items {
        let Some(text) = workflows::owned(root, &path)
            .ok()
            .and_then(|p| fs::read_to_string(p).ok())
        else {
            errors.push("declared workflow body is outside its checkout or unreadable".into());
            continue;
        };
        let relative = path.strip_prefix(root).unwrap().display();
        if !text.contains("<!-- careerbrew:dual-host-shared-memory -->") {
            errors.push(format!(
                "{relative}: no dual-host/shared-memory host contract"
            ))
        }
        if !text.contains("careerbrew where") || !text.contains("docs/agent-hosts.md") {
            errors.push(format!(
                "{relative}: missing runtime host route (careerbrew where and docs/agent-hosts.md)"
            ))
        }
        if skill
            && !path
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("careerbrew-")
        {
            errors.push(format!(
                "{relative}: published skill namespace must use careerbrew- folder names"
            ))
        }
        let body = text.splitn(3, "---").last().unwrap();
        let primitives=re!(r"\b(?:AskUserQuestion|TodoWrite|Monitor|SendMessage|run_in_background|get_page_text)\b|\b(?:Task|Agent|Skill)\(|mcp__[A-Za-z0-9_]+|~/.claude/").find_iter(body).map(|s|s.as_str().trim_end_matches('(')).collect::<BTreeSet<_>>();
        for primitive in primitives {
            if !mappings.contains(primitive) {
                errors.push(format!("{relative}: unmapped host primitive {primitive}"));
            }
        }
        let references =
            re!(r"(?i)(?:load|run|use|follow|hand off to|with)(?: the)?\s+\x60([^\x60]+)\x60")
                .captures_iter(body)
                .map(|m| m[1].to_lowercase())
                .collect::<BTreeSet<_>>();
        for alias in &aliases {
            if references.contains(&alias.to_lowercase()) {
                errors.push(format!("{relative}: unqualified sibling skill {alias}"));
            }
        }
        let name = path.file_stem().unwrap().to_string_lossy();
        if !skill
            && (!re!(r"^[a-z0-9]+(?:-[a-z0-9]+)*$").is_match(&name)
                || name.starts_with("x-")
                || name.len() + "agentbrew-command-".len() > 64)
        {
            errors.push(format!("{relative}: name is not native-safe; use a short lower-case hyphenated name or extend provenance-aware deployment checks first"))
        }
    }
    skills
}

const DRAW:&str="draw it with \x60gh workflow run visual-pictures.yml --ref <branch>\x60, then \x60scripts/visual-pictures.sh fetch <run-id>\x60, and review it";

fn pictures(
    num: &str,
    sec: &str,
    views: &[String],
    specs: &[String],
    errors: &mut Vec<String>,
) -> io::Result<bool> {
    let sid = format!("US-{num}");
    let Some(line) = re!(r"(?m)^- \*\*Web views\*\*:\s*(.+)$").captures(sec) else {
        errors.push(format!(
            "{sid}: no **Web views** (the views it shows, \x60all\x60, or \x60none\x60)"
        ));
        return Ok(false);
    };
    let value = line[1].trim();
    if value.starts_with("none") {
        for spec in specs {
            errors.push(format!("web/visual/{spec}: {sid} says **Web views**: none (fix: list its views, or delete the spec and its pictures)"))
        }
        if !re!(r"^none\s*\((.+)\)\.?$").is_match(value)&&re!(r"\bweb app\b|web/(?:e2e|src|visual)/|\b(?:Dashboard|Teach me|Job hunt|Library)\b|\b(?:Today|Week|Goals|Standup|Notifications|Interviews|Practice|Work|Review|Reports|Actions|Setup) view\b").is_match(&sec.replace(&line[0],"")){
            errors.push(format!("{sid}: says **Web views**: none but names the web app or a view; list its views, or say why in \x60none (...)\x60"))
        }
        return Ok(false);
    }
    if value != "all" {
        for name in value.trim_end_matches('.').split(',').map(str::trim) {
            if !views.iter().any(|s| s == name) {
                errors.push(format!(
                    "{sid}: unknown web view {name} (views: {})",
                    views.join(", ")
                ))
            }
        }
    }
    if specs.is_empty() {
        errors.push(format!("{sid}: web views {value} but no visual test web/visual/us-{num}-*.spec.ts (fix: write one, then {DRAW})"))
    }
    for spec in specs {
        let text = fs::read_to_string(Path::new("web/visual").join(spec))?;
        let have = files(&Path::new("web/visual/__screenshots__").join(spec));
        let named = re!(r#"shot\([^;]*?,\s*["']([\w.-]+)["']\s*(?:,\s*\{[^;]*\})?\)\s*;"#)
            .captures_iter(&text)
            .map(|c| c[1].to_owned())
            .collect::<BTreeSet<_>>();
        for name in &named {
            for width in ["desktop", "phone"] {
                let picture = format!("{name}-{width}-linux.png");
                if !have.contains(&picture) {
                    errors.push(format!(
                        "{sid}: web/visual/{spec} has no approved picture {picture} (fix: {DRAW})"
                    ))
                }
            }
        }
        if named.is_empty() {
            for width in ["desktop", "phone"] {
                if !have
                    .iter()
                    .any(|s| s.ends_with(&format!("-{width}-linux.png")))
                {
                    errors.push(format!("{sid}: web/visual/{spec} has no approved picture at {width} width (fix: {DRAW})"))
                }
            }
        }
    }
    Ok(true)
}

/// The one work panel (US-115, US-124): every story names its place and one
/// criterion of its own, and every old view link has a home.
fn panel(text: &str, router: &str, errors: &mut Vec<String>) {
    let guide = text
        .split_once("\n## One work panel\n")
        .map(|(_, rest)| rest.split("\n## ").next().unwrap_or(rest));
    let Some(guide) = guide else {
        errors.push("no ## One work panel section in docs/user-stories.md".into());
        return;
    };
    for view in re!(r#"\bid: "([a-z-]+)"[^}\n]*"#).captures_iter(router) {
        let name = format!("\x60{}\x60", &view[1]);
        match guide
            .lines()
            .find(|l| l.starts_with('|') && l.contains(&name))
        {
            None => errors.push(format!(
                "One work panel: old view {name} has no panel place"
            )),
            Some(row) if view[0].contains("personalOnly: true") && !row.contains("blocked") => {
                errors.push(format!(
                    "One work panel: personal view {name} must be blocked on a corporate machine"
                ))
            }
            Some(_) => {}
        }
    }
    let mut seen = BTreeMap::<&str, &str>::new();
    let mut required = BTreeSet::from(["US-115", "US-124"]);
    for sec in text.split("\n## ").filter(|s| s.starts_with("US-")) {
        let sid = sec.split(':').next().unwrap_or_default();
        if !re!(r"(?m)^- \*\*Panel\*\*: (?:Today|Jobs|Practice|Menu|None \([^)\n]{8,}\))$")
            .is_match(sec)
        {
            errors.push(format!(
                "{sid}: no **Panel** (Today | Jobs | Practice | Menu | None (reason))"
            ))
        }
        let first = re!(r"(?m)^- \*\*Acceptance criteria\*\*:\n  - (Given .+, when .+, then .+)$")
            .captures(sec)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
            .filter(|line| line.contains("panel"));
        match first {
            None => errors.push(format!(
                "{sid}: the first criterion must be 'Given ..., when ..., then ...' about the panel"
            )),
            Some(line) => {
                if let Some(other) = seen.insert(line, sid) {
                    errors.push(format!("{sid}: repeats the panel criterion of {other}"))
                }
            }
        }
        if required.remove(sid) {
            let checks = re!(r"(?m)^  - Given .+, when .+, then .+$")
                .find_iter(sec)
                .map(|m| m.as_str())
                .filter(|line| line.contains("panel"))
                .collect::<Vec<_>>();
            for (what, words) in [
                ("old links", re!(r"old (?:view )?link")),
                ("role restrictions", re!(r"corporate machine")),
                ("handoffs", re!(r"original desktop app")),
            ] {
                if !checks.iter().any(|line| words.is_match(line)) {
                    errors.push(format!("{sid}: no panel criterion for {what}"))
                }
            }
        }
    }
    for sid in required {
        errors.push(format!("{sid}: the panel story is missing"))
    }
}

pub fn check() -> io::Result<ExitCode> {
    let root = std::env::current_dir()?.canonicalize()?;
    let text = fs::read_to_string("docs/user-stories.md")?;
    let goals = careerbrew_setup::value::yaml_read(&fs::read_to_string("config/goals.yaml")?)
        .map_err(io::Error::other)?;
    let router = fs::read_to_string("web/src/router.ts")?;
    let mut views = re!(r#"label: "([^"]+)""#)
        .captures_iter(&router)
        .map(|m| m[1].to_owned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    views.push("Sign-in page".into());
    let visual = Path::new("web/visual");
    let mut specs = BTreeMap::<String, Vec<String>>::new();
    for spec in files(visual)
        .into_iter()
        .filter(|s| s.starts_with("us-") && s.ends_with(".spec.ts"))
    {
        specs
            .entry(spec.split('-').nth(1).unwrap().into())
            .or_default()
            .push(spec);
    }
    let mut errors = Vec::new();
    let skills = workflow_checks(&root, &mut errors);
    let mut used = BTreeSet::new();
    let mut modes = BTreeMap::<String, usize>::new();
    let mut web = 0;
    let mut ids = BTreeSet::new();
    let headings = re!(r"(?m)^## US-\d+:")
        .find_iter(&text)
        .map(|m| m.start() + 3)
        .collect::<Vec<_>>();
    for (i, start) in headings.iter().enumerate() {
        let sec = &text[*start..headings.get(i + 1).map(|n| n - 3).unwrap_or(text.len())];
        let sid = sec.split_once(':').unwrap().0;
        let num = &sid[3..];
        ids.insert(num);
        if !re!(r"(?m)^- \*\*Host contract\*\*: dual-host-shared-memory$").is_match(sec) {
            errors.push(format!(
                "{sid}: no **Host contract**: dual-host-shared-memory"
            ))
        }
        if let Some(mode) = re!(r"\*\*Mode\*\*:\s*(job search|job helper|platform)").captures(sec) {
            *modes.entry(mode[1].into()).or_default() += 1
        } else {
            errors.push(format!(
                "{sid}: no **Mode** (job search | job helper | platform)"
            ))
        }
        if !re!(r"\*\*As\*\*.+\*\*I want\*\*.+\*\*so that\*\*").is_match(sec) {
            errors.push(format!("{sid}: no As / I want / so that line"))
        }
        let givens = re!(r"(?s)\*\*Acceptance criteria\*\*:(.*?)(?:\n- \*\*|\n\|)")
            .captures(sec)
            .map_or(0, |m| {
                re!(r"(?i)Given .+?, when .+?, then ")
                    .find_iter(&m[1])
                    .count()
            });
        if givens < 2 {
            errors.push(format!("{sid}: needs >= 2 'Given ..., when ..., then ...' acceptance criteria (has {givens})"))
        }
        if !re!(r"\*\*Metric\*\*:.+\*\*Target\*\*").is_match(sec) {
            errors.push(format!("{sid}: no **Metric** with **Target**"))
        }
        if let Some(name) =
            re!(r"\*\*Metric\*\*:\s*\x60([a-z_]+)\x60 in \x60careerbrew review\x60").captures(sec)
        {
            if goals["metrics"].get(&name[1]).is_none() {
                errors.push(format!(
                    "{sid}: metric {} is not computed (add it to config/goals.yaml and crates/reports/src/review.rs)",
                    &name[1]
                ))
            }
        }
        if let Some(name) = re!(r"\*\*Skill\*\*:\s*\x60([a-z0-9_./-]+)\x60").captures(sec) {
            let path = Path::new(&name[1]).components().collect::<PathBuf>();
            if skills.iter().any(|s| Path::new(s) == path) {
                used.insert(path);
            } else {
                errors.push(format!("{sid}: skill does not exist in declared sources"))
            }
        } else {
            errors.push(format!(
                "{sid}: no **Skill** naming a declared skill folder"
            ))
        }
        if pictures(
            num,
            sec,
            &views,
            specs.get(num).map(Vec::as_slice).unwrap_or_default(),
            &mut errors,
        )? {
            web += 1;
        }
        let tests = re!(r"tests/e2e/us-([0-9]+)-[a-z0-9-]+\.sh")
            .captures_iter(sec)
            .filter(|m| &m[1] == num)
            .collect::<Vec<_>>();
        if tests.is_empty() {
            errors.push(format!("{sid}: no e2e test row tests/e2e/us-{num}-*.sh"))
        }
        for test in tests {
            if !Path::new(&test[0]).exists() {
                errors.push(format!("{sid}: {} does not exist", &test[0]))
            }
        }
    }
    for (num, specs) in specs {
        if !ids.contains(num.as_str()) {
            for spec in specs {
                errors.push(format!(
                    "web/visual/{spec}: no story US-{num} (fix: name the spec after its story)"
                ))
            }
        }
    }
    let shots = visual.join("__screenshots__");
    for name in files(&shots) {
        if shots.join(&name).is_dir() && !visual.join(&name).exists() {
            errors.push(format!("web/visual/__screenshots__/{name}: pictures of a spec that does not exist (fix: delete the folder)"))
        }
    }
    for skill in &skills {
        if !used.contains(Path::new(skill)) {
            errors.push(format!(
                "skill {} is not named by any story",
                skill.rsplit('/').next().unwrap()
            ))
        }
    }
    // Pre-panel compatibility fixtures have neither tabs nor panel stories.
    if router.contains("tab:")
        || text.contains("## One work panel")
        || text.contains("- **Panel**:")
    {
        panel(&text, &router, &mut errors);
    }
    for error in &errors {
        println!("FAIL  {error}")
    }
    let summary = modes
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(", ");
    println!("check-stories: {} stories ({summary}), {} skills, {web} with web views and pictures, {} problem(s)",headings.len(),skills.len(),errors.len());
    Ok(if errors.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
