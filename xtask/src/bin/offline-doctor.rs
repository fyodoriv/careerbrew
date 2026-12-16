//! Read-only Rust installation and direct dependency checks. Never install tools.
use serde_json::Value;
use std::{
    env, fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

fn pin() -> Option<String> {
    let source = fs::read_to_string("rust-toolchain.toml").ok()?;
    let mut fields = source
        .lines()
        .map(|line| line.split('#').next().unwrap().trim())
        .filter(|s| !s.is_empty());
    if fields.next() != Some("[toolchain]") {
        return None;
    }
    let mut channel = None;
    let mut profile = false;
    let mut components = false;
    for field in fields {
        match field {
            "profile = \"minimal\"" if !profile => profile = true,
            "components = [\"clippy\", \"rustfmt\"]" if !components => components = true,
            _ if channel.is_none() => {
                let value = field.strip_prefix("channel = \"")?.strip_suffix('"')?;
                let numbers = value.split('.').collect::<Vec<_>>();
                if numbers.len() != 3
                    || numbers
                        .iter()
                        .any(|s| s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()))
                {
                    return None;
                }
                channel = Some(value.to_owned())
            }
            _ => return None,
        }
    }
    if profile && components {
        channel
    } else {
        None
    }
}

fn executable(file: &Path) -> bool {
    file.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
fn locate(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| executable(p))
}
fn same(file: &Path, other: Option<&Path>) -> bool {
    let Ok(a) = file.metadata() else { return false };
    other
        .and_then(|p| p.metadata().ok())
        .is_some_and(|b| a.dev() == b.dev() && a.ino() == b.ino())
}
fn probe(file: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new(file)
        .args(args)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8(out.stdout)
            .ok()?
            .trim_end_matches('\n')
            .to_owned(),
    )
}

fn toolchain() -> Result<PathBuf, String> {
    let pin=pin().ok_or("Rust pin is malformed or unsupported -> fix: restore rust-toolchain.toml or review its new settings")?;
    for name in [
        "RUSTC",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
        "RUSTUP_TOOLCHAIN",
    ] {
        if env::var_os(name).is_some_and(|v| !v.is_empty()) {
            return Err(format!("Rust override {name} selects unverified tools -> fix: run setup/doctor with {name} unset"));
        }
    }
    let mut compiler=locate("rustc").ok_or_else(||format!("Rust compiler is missing -> fix: install Rust {pin} with clippy and rustfmt, then rerun"))?
        .canonicalize().map_err(|_|format!("Rust compiler path is unavailable -> fix: repair the installed Rust {pin} toolchain"))?;
    let manager = locate("rustup");
    let proxy = same(&compiler, manager.as_deref());
    if proxy || compiler.ends_with("rustup") {
        let rustup = if proxy {
            manager.as_deref().unwrap()
        } else {
            &compiler
        };
        let selected=PathBuf::from(probe(rustup,&["which","--toolchain",&pin,"rustc"]).ok_or_else(||format!("Rust {pin} toolchain is not installed -> fix: install Rust {pin} with clippy and rustfmt, then rerun"))?);
        if !selected.is_absolute() {
            return Err(
                "Rust compiler discovery failed -> fix: repair the local Rustup installation"
                    .into(),
            );
        }
        compiler=selected.canonicalize().ok().filter(|p|executable(p)).ok_or("Rust compiler discovery returned an unavailable file -> fix: repair the local Rustup installation")?;
        if same(&compiler, manager.as_deref()) || compiler.ends_with("rustup") {
            return Err("Rust compiler discovery returned a proxy -> fix: repair the local Rustup installation".into());
        }
    }
    let version = probe(&compiler, &["-Vv"]).unwrap_or_default();
    if !version
        .lines()
        .filter_map(|s| s.strip_prefix("release: "))
        .eq([pin.as_str()])
    {
        return Err(format!("Rust compiler release differs from {pin} -> fix: select the installed Rust {pin} bin directory on PATH"));
    }
    let bin = compiler.parent().unwrap();
    for name in ["cargo", "rustfmt", "clippy-driver"] {
        let file=bin.join(name).canonicalize().ok().filter(|p|executable(p)).ok_or_else(||format!("Rust component {name} is missing -> fix: install {name} in the Rust {pin} toolchain"))?;
        if file.parent() != Some(bin) || same(&file, manager.as_deref()) {
            return Err(format!("Rust component {name} is outside the compiler installation -> fix: select one complete Rust {pin} installation"));
        }
        let version = probe(&file, &["--version"]).unwrap_or_default();
        let good = match name {
            "cargo" => version.starts_with(&format!("cargo {pin} ")),
            _ => version
                .strip_prefix(if name == "rustfmt" {
                    "rustfmt "
                } else {
                    "clippy "
                })
                .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit())),
        };
        if !good {
            return Err(format!("Rust component {name} has an invalid version (Cargo must match {pin}) -> fix: repair the Rust {pin} installation"));
        }
    }
    println!("ok    Rust {pin} compiler, Cargo, rustfmt and Clippy installed");
    Ok(bin.to_path_buf())
}

fn direct(packages: &[Value], package: &str, name: &str, req: &str) -> bool {
    let mut matches = packages.iter().filter(|p| p["name"] == package);
    let Some(deps) = matches.next().and_then(|p| p["dependencies"].as_array()) else {
        return false;
    };
    let mut direct = deps.iter().filter(|d| d["name"] == name);
    let Some(d) = direct.next() else { return false };
    matches.next().is_none()
        && direct.next().is_none()
        && d["req"] == req
        && d["kind"].is_null()
        && d["target"].is_null()
        && (name != "serde"
            || d["features"]
                .as_array()
                .is_some_and(|f| f.iter().any(|v| v == "derive")))
}

fn dependencies(bin: &Path) -> bool {
    let metadata = probe(
        &bin.join("cargo"),
        &[
            "metadata",
            "--locked",
            "--offline",
            "--no-deps",
            "--format-version",
            "1",
        ],
    )
    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    .unwrap_or_default();
    let packages = metadata["packages"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut ok = direct(packages, "careerbrew-xtask", "serde", "=1.0.229");
    if ok {
        println!("ok    native Serde derive dependency (locked, offline)");
    } else {
        println!("FAIL  native Serde derive dependency unavailable or incompatible -> fix: restore xtask serde =1.0.229 with derive and Cargo.lock; cargo fetch --locked");
    }
    if Path::new("crates/exercises/Cargo.toml").is_file() {
        if direct(packages, "careerbrew-exercises", "hashlink", "=0.12.2") {
            println!("ok    exercise LRU dependency (locked, offline)");
        } else {
            println!("FAIL  exercise LRU dependency unavailable or incompatible -> fix: restore hashlink =0.12.2 in crates/exercises/Cargo.toml and Cargo.lock");
            ok = false;
        }
    }
    ok
}

fn main() -> ExitCode {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    if !args.is_empty() && args != ["--toolchain-only"] {
        eprintln!("usage: offline-doctor [--toolchain-only]");
        return ExitCode::from(2);
    }
    match toolchain() {
        Err(reason) => {
            println!("FAIL  {reason}");
            ExitCode::FAILURE
        }
        Ok(bin) if args.is_empty() && !dependencies(&bin) => ExitCode::FAILURE,
        Ok(_) => ExitCode::SUCCESS,
    }
}
