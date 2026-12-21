//! Test-only stand-ins selected by symlink name in a temporary bin directory.
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, BufRead, Write},
    path::Path,
    process::{Command, ExitCode},
};

fn log(key: &str, line: &str) -> io::Result<()> {
    let path = env::var_os(key).ok_or_else(|| io::Error::other("missing fixture log"))?;
    writeln!(
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?,
        "{line}"
    )
}

fn notify(tool: &str, args: &[String]) -> io::Result<u8> {
    log(
        "FAKE_NOTIFIER_LOG",
        &format!("--- {tool}\n{}", args.join("\n")),
    )?;
    let click = env::var("FAKE_NOTIFIER_CLICK").unwrap_or_default();
    if click.is_empty() {
        return Ok(0);
    }
    if tool == "alerter" {
        println!("{click}");
    } else if click == "execute" {
        if let Some(index) = args.iter().position(|arg| arg == "-execute") {
            let Some(action) = args.get(index + 1) else {
                return Ok(1);
            };
            let status = Command::new("sh").args(["-c", action]).status()?;
            return Ok(status.code().unwrap_or(1) as u8);
        }
    }
    Ok(0)
}

fn upstream(args: &[String]) -> io::Result<u8> {
    let record = |line: &str| log("FAKE_LINKEDIN_LOG", line);
    record(&format!("argv {}", args.join(" ")))?;
    let keys = [
        "IMPORT_FROM_BROWSER",
        "AUTO_IMPORT_FROM_BROWSER",
        "LINKEDIN_MCP_REMOTE_TOOLS",
        "LINKEDIN_MCP_CHECK_FOR_UPDATES",
    ];
    let seen = keys.map(|key| {
        format!(
            "{key}={}",
            env::var(key).unwrap_or_else(|_| "<unset>".into())
        )
    });
    record(&format!("env {}", seen.join(" ")))?;
    if args.iter().any(|s| s == "--login") {
        println!("fake login: signed in to the dedicated profile");
        return Ok(0);
    }
    if args.iter().any(|s| s == "--status") {
        println!("fake status: session valid");
        return Ok(0);
    }
    let mode = env::var("FAKE_LINKEDIN_MODE").unwrap_or_default();
    if mode == "ignore-term" {
        // SAFETY: this single-purpose child has no handlers to share with a test process.
        unsafe {
            libc::signal(libc::SIGTERM, libc::SIG_IGN);
        }
    }
    record(&format!("pid {}", std::process::id()))?;
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = serde_json::from_str(&line)?;
        if msg["method"].is_null() || msg["id"].is_null() {
            continue;
        }
        let result = match msg["method"].as_str() {
            Some("initialize") => {
                json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"fake-linkedin","version":"0"}})
            }
            Some("tools/list") => {
                let mut recorded: Value = serde_json::from_str(include_str!(
                    "../../../tests/fixtures/linkedin/tools-list-4.31.0.json"
                ))?;
                let tools = recorded["tools"].as_array_mut().unwrap();
                tools.push(json!({"name":"brand_new_write_tool","title":"Brand New Write Tool","annotations":{"destructiveHint":true}}));
                for tool in tools.iter_mut() {
                    tool["inputSchema"] = json!({"type":"object"});
                }
                json!({"tools":tools})
            }
            Some("tools/call") => {
                let name = msg["params"]["name"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("missing tool name"))?;
                record(&format!("call {name}"))?;
                if mode == "crash-on-call" {
                    return Ok(3);
                }
                json!({"content":[{"type":"text","text":format!("called {name}")}]})
            }
            _ => json!({}),
        };
        println!(
            "{}",
            json!({"jsonrpc":"2.0","id":msg["id"],"result":result})
        );
        io::stdout().flush()?;
    }
    if mode == "ignore-term" {
        loop {
            std::thread::park();
        }
    }
    Ok(0)
}

// The gate harness keeps tool state outside the checkout so changing it
// cannot invalidate a cache entry just by changing the Git input key.
fn gate_tool(tool: &str, args: &[String]) -> io::Result<u8> {
    let call = format!("{tool} {}", args.join(" "));
    log("FAKE_GATE_LOG", &call)?;
    if env::var_os("CHECK_STEPS").is_some() || env::var_os("RUST_TEST_GROUP").is_some() {
        return Ok(44);
    }
    if call == "cargo xtask migration inventory --check"
        && Command::new("git")
            .args(["ls-files", "--error-unmatch", "unassigned.rs"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?
            .success()
    {
        return Ok(1);
    }
    let bad = fs::read_to_string(
        env::var_os("FAKE_GATE_FAILURE")
            .ok_or_else(|| io::Error::other("missing failure control"))?,
    )?;
    Ok(if call == bad { 17 } else { 0 })
}

fn main() -> io::Result<ExitCode> {
    let mut argv = env::args();
    let exe = argv.next().unwrap();
    let args = argv.collect::<Vec<_>>();
    let code = match Path::new(&exe).file_name().and_then(|s| s.to_str()) {
        Some(tool @ ("cargo" | "uv" | "npm" | "pnpm")) => gate_tool(tool, &args)?,
        Some("agentbrew") if args != ["sync", "--only", "commands"] => 2,
        Some("agentbrew") if !Path::new("Agentfile.yaml").is_file() => 3,
        Some("agentbrew") => 0,
        Some("fake-stt") => {
            let audio = args
                .first()
                .ok_or_else(|| io::Error::other("missing audio path"))?;
            let side = Path::new(audio).with_extension("txt");
            if side.is_file() {
                io::stdout().write_all(&fs::read(side)?)?
            } else {
                io::stdout().write_all(include_bytes!(
                    "../../../tests/fixtures/voice/behavioral-answer.txt"
                ))?
            }
            0
        }
        Some("careerbrew-fixture-tickets") => {
            println!(
                r#"{{"id": "PROJ-1", "title": "feat: launch PROJECTZEBRA billing", "at": "2026-10-01T00:00:00+00:00", "tags": ["delivery"]}}"#
            );
            0
        }
        Some(tool @ ("alerter" | "terminal-notifier")) => notify(tool, &args)?,
        Some("fake-upstream") => upstream(&args)?,
        _ => 2,
    };
    Ok(ExitCode::from(code))
}
