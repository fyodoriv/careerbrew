//! Check the optional artifact tooling without importing any of its packages.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Component, Path},
    process::{Command, ExitCode, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

const TOOLS: &str = "evals/fixtures/artifact-proof/source-preflight-v3-tools";
const LOCK: &str = "de942aeed26ffd7b98780192cf89bc2c36addd1588533bbd1284c8e2041d501a";

fn version(program: &str) -> Option<String> {
    let mut child = Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    match child.wait_timeout(Duration::from_secs(5)) {
        Ok(Some(status)) if status.success() => {
            let bytes = child.wait_with_output().ok()?.stdout;
            Some(String::from_utf8(bytes).ok()?.trim().to_owned())
        }
        Ok(Some(_)) => None,
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            None
        }
    }
}

fn read(path: &Path) -> Result<Value, &'static str> {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or("tooling-metadata")
}

fn isolated(path: &Path) -> Result<(), &'static str> {
    if path.is_symlink() {
        Err("shared-tools")
    } else {
        Ok(())
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

fn check(tools: &Path) -> Result<(), &'static str> {
    let node = version("node").unwrap_or_default();
    let fields: Vec<_> = node
        .strip_prefix('v')
        .unwrap_or_default()
        .split('.')
        .collect();
    if fields.len() != 3
        || fields
            .iter()
            .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
        || fields[0].parse::<u64>() != Ok(24)
        || fields[1].parse::<u64>().unwrap_or_default() < 15
    {
        return Err("node-version");
    }
    if version("npm").as_deref() != Some("12.2.1") {
        return Err("npm-version");
    }
    isolated(tools)?;
    for name in ["package.json", "package-lock.json", "node_modules"] {
        isolated(&tools.join(name))?;
    }
    let manifest = read(&tools.join("package.json"))?;
    if !manifest.is_object() {
        return Err("manifest");
    }
    let raw = fs::read(tools.join("package-lock.json")).map_err(|_| "tooling-metadata")?;
    if format!("{:x}", Sha256::digest(&raw)) != LOCK {
        return Err("lock-identity");
    }
    let deps = json!({"parse5":"8.1.0","css-tree":"3.2.1","data-urls":"8.0.0"});
    if manifest["private"] != true
        || manifest["type"] != "module"
        || manifest["devDependencies"] != deps
        || truthy(&manifest["dependencies"])
        || truthy(&manifest["scripts"])
        || manifest["packageManager"] != "npm@12.2.1"
    {
        return Err("manifest");
    }
    if manifest["engines"] != json!({"node":">=24.15.0 <25","npm":"12.2.1"}) {
        return Err("toolchain-policy");
    }
    let lock: Value = serde_json::from_slice(&raw).map_err(|_| "tooling-metadata")?;
    if lock["packages"][""]["devDependencies"] != deps {
        return Err("lock-manifest");
    }
    for (name, record) in lock["packages"].as_object().ok_or("tooling-metadata")? {
        if name.is_empty() {
            continue;
        }
        let path = Path::new(name);
        if !path.starts_with("node_modules") {
            return Err("lock-path");
        }
        let mut current = tools.to_owned();
        for part in path.components() {
            let Component::Normal(item) = part else {
                return Err("lock-path");
            };
            current.push(item);
            isolated(&current)?;
        }
        let file = current.join("package.json");
        isolated(&file)?;
        if read(&file)?["version"] != record["version"] {
            return Err("package-version");
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match check(Path::new(TOOLS)) {
        Ok(()) => {
            println!("ok artifact preflight tooling manifests (no parser import or source qualification)");
            ExitCode::SUCCESS
        }
        Err(reason) => {
            println!("FAIL artifact preflight tooling ({reason}) -> fix: select Node 24.15+ below 25 and npm 12.2.1, then install the reviewed isolated tools lock with npm ci --ignore-scripts");
            ExitCode::FAILURE
        }
    }
}
