//! The explicit online command. The audit and snapshot renderer never use the network.
use super::manifest::{self, Node, Snapshot};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, io::Read, path::Path, process::ExitCode, time::Duration};

const USAGE: &str = "usage: cargo xtask handbook generate [--ref SHA] [--check]";
const REPO: &str = "yangshun/tech-interview-handbook";
const LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Deserialize)]
struct Tree {
    tree: Vec<Node>,
    truncated: bool,
}

fn fetch(request: ureq::Request) -> Result<Vec<u8>, String> {
    let response = request.call().map_err(|_| "handbook request failed")?;
    if response.status() != 200 {
        return Err("unexpected handbook response".into());
    }
    let mut body = Vec::new();
    response
        .into_reader()
        .take(LIMIT + 1)
        .read_to_end(&mut body)
        .map_err(|_| "cannot read handbook response")?;
    if body.len() as u64 > LIMIT {
        return Err("handbook response too large".into());
    }
    Ok(body)
}

fn generate(
    file: &Path,
    pin: Option<&str>,
    check: bool,
    token: Option<&str>,
    mut get: impl FnMut(ureq::Request) -> Result<Vec<u8>, String>,
) -> Result<(bool, String), String> {
    let revision = match pin {
        Some(s) => s.to_owned(),
        None => {
            let current: serde_json::Value =
                serde_json::from_slice(&fs::read(file).map_err(|_| "cannot read pinned manifest")?)
                    .map_err(|_| "invalid pinned manifest")?;
            current["revision"].as_str().unwrap_or_default().to_owned()
        }
    };
    if !super::revision(&revision) {
        return Err("--ref must be a full 40-character commit id".into());
    }

    // This invocation owns the connection pool. Never forward an API header to a raw page.
    let agent = ureq::AgentBuilder::new()
        .user_agent("careerbrew-handbook-manifest")
        .timeout(Duration::from_secs(30))
        .redirects(0)
        .build();
    let mut request = agent.get(&format!(
        "https://api.github.com/repos/{REPO}/git/trees/{revision}?recursive=1"
    ));
    if let Some(secret) = token.filter(|s| !s.is_empty()) {
        request = request.set("Authorization", &format!("Bearer {secret}"));
    }
    let tree: Tree = serde_json::from_slice(&get(request)?).map_err(|_| "invalid handbook tree")?;
    if tree.truncated {
        return Err("the tree listing is truncated; cannot build a complete manifest".into());
    }
    let mut raw = |path: &str| {
        if path.split('/').any(|s| matches!(s, "." | ".." | ""))
            || path.contains(['\\', '?', '#', '%'])
            || path.chars().any(char::is_control)
        {
            return Err("invalid handbook path".to_owned());
        }
        let url = format!("https://raw.githubusercontent.com/{REPO}/{revision}/{path}");
        String::from_utf8(get(agent.get(&url))?).map_err(|_| "invalid handbook text".to_owned())
    };
    let sidebar = raw("apps/website/sidebars.js")?;
    let mut pages = BTreeMap::new();
    for node in &tree.tree {
        let path = &node.path;
        if node.r#type == "blob"
            && (path.ends_with(".md") || path.ends_with(".mdx"))
            && !path.contains("node_modules/")
            && matches!(manifest::kind(path), "guide" | "blog")
        {
            let text = raw(path)?;
            // Discard page content as soon as the routing metadata has been extracted.
            let header = text
                .strip_prefix("---\n")
                .and_then(|s| s.split_once("\n---"))
                .map_or_else(String::new, |(head, _)| format!("---\n{head}\n---"));
            pages.insert(path.clone(), header);
        }
    }
    let short = revision[..12].to_owned();
    let (mut text, count) = manifest::build(Snapshot {
        revision,
        tree: tree.tree,
        truncated: false,
        sidebar,
        pages,
    })
    .map_err(|e| e.trim_start_matches("gen-handbook-manifest: ").to_owned())?;
    text.push('\n');
    if check {
        let same = fs::read(file).is_ok_and(|bytes| bytes == text.as_bytes());
        let verdict = if same { "matches" } else { "DIFFERS from" };
        return Ok((same, format!("{verdict} the source at {short}")));
    }
    fs::write(file, text).map_err(|_| "cannot write handbook manifest")?;
    Ok((
        true,
        format!("{count} items at {short} -> {}", super::MANIFEST),
    ))
}

pub(super) fn command(args: &[String]) -> ExitCode {
    let mut pin = None;
    let mut check = false;
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "-h" | "--help" => {
                println!("{USAGE}\nRegenerate the pinned manifest. Use --check to compare without writing.");
                return ExitCode::SUCCESS;
            }
            "--check" => check = true,
            "--ref" => {
                pin = args.next();
                if pin.is_none() {
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                }
            }
            _ if arg.starts_with("--ref=") => pin = arg.strip_prefix("--ref="),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    match generate(
        Path::new(super::MANIFEST),
        pin,
        check,
        std::env::var("GITHUB_TOKEN").ok().as_deref(),
        fetch,
    ) {
        Ok((ok, msg)) => {
            println!("gen-handbook-manifest: {msg}");
            ExitCode::from(u8::from(!ok))
        }
        Err(msg) => {
            eprintln!("gen-handbook-manifest: {msg}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const REV: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn fixture(req: ureq::Request) -> Result<Vec<u8>, String> {
        if req.url() == format!("https://api.github.com/repos/{REPO}/git/trees/{REV}?recursive=1") {
            assert_eq!(req.header("Authorization"), Some("Bearer fixture"));
            let tree = [
                "apps/website/contents/intro.md",
                "README.md",
                "apps/website/blog/2020-05-28-post.mdx",
                "apps/website/contents/_draft/a.md",
                "node_modules/readme.md",
                "apps/website/contents/script.js",
            ]
            .map(|path| json!({"type":"blob","sha":"blob","path":path}));
            return Ok(json!({"tree":tree,"truncated":false})
                .to_string()
                .into_bytes());
        }
        assert!(req.header("Authorization").is_none());
        let prefix = format!("https://raw.githubusercontent.com/{REPO}/{REV}/");
        let text = match req.url().strip_prefix(&prefix).unwrap() {
            "apps/website/sidebars.js" => "['intro']",
            "apps/website/contents/intro.md" => "---\nslug: /\n---\npage canary",
            "apps/website/blog/2020-05-28-post.mdx" => "blog canary",
            path => panic!("unexpected raw request for {path}"),
        };
        Ok(text.as_bytes().to_vec())
    }

    #[test]
    fn handbook_generate_pin_and_compare_without_writes() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("manifest.json");
        let run = |pin, check| generate(&file, pin, check, Some("fixture"), fixture).unwrap();
        assert!(!run(Some(REV), true).0 && !file.exists());
        assert_eq!(
            run(Some(REV), false),
            (
                true,
                format!("4 items at bbbbbbbbbbbb -> {}", super::super::MANIFEST)
            )
        );
        let generated = fs::read_to_string(&file).unwrap();
        assert!(generated.ends_with('\n') && !generated.contains("canary"));
        let doc: Value = serde_json::from_str(&generated).unwrap();
        assert_eq!(doc["revision"], REV);
        assert_eq!(doc["items"][3]["in_sidebar"], true);
        assert_eq!(
            doc["items"][3]["site_url"],
            "https://www.techinterviewhandbook.org/"
        );
        assert_eq!(
            run(None, true),
            (true, "matches the source at bbbbbbbbbbbb".into())
        );
        let stale = generated.replace("blob\"", "stale\"");
        fs::write(&file, &stale).unwrap();
        assert_eq!(
            run(None, true),
            (false, "DIFFERS from the source at bbbbbbbbbbbb".into())
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), stale);
        assert!(run(None, false).0);
        assert_eq!(fs::read_to_string(&file).unwrap(), generated);
    }

    #[test]
    fn handbook_rejects_invalid_or_incomplete_downloads_before_writing() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("manifest.json");
        fs::write(&file, "unchanged").unwrap();
        for pin in [
            None,
            Some("bad"),
            Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
        ] {
            assert!(generate(&file, pin, false, None, |_| panic!("requested invalid pin")).is_err())
        }
        for tree in [
            json!({"tree":[],"truncated":true}),
            json!({"tree":"invalid","truncated":false}),
            json!({"tree":[{"type":"blob","sha":"x","path":"apps/website/contents/a.md"}],"truncated":false}),
            json!({"tree":[{"type":"blob","sha":"x","path":"apps/website/contents/../escape.md"}],"truncated":false}),
            json!({"tree":[{"type":"blob","sha":"x","path":"README.md"},{"type":"blob","sha":"y","path":"README.mdx"}],"truncated":false}),
        ] {
            let result = generate(&file, Some(REV), false, None, |req| {
                assert!(req.header("Authorization").is_none());
                if req.url().starts_with("https://api.github.com/") {
                    Ok(tree.to_string().into_bytes())
                } else if req.url().ends_with("sidebars.js") {
                    Ok(vec![])
                } else if req.url().ends_with("contents/a.md") {
                    Err("page unavailable".into())
                } else {
                    panic!("unexpected page fetch")
                }
            });
            assert!(result.is_err(), "{result:?}");
            assert_eq!(fs::read(&file).unwrap(), b"unchanged");
        }
    }
}
