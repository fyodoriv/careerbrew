//! What the browser and command stories need from the data folder, without
//! Python (#2246). `tests/e2e/lib.sh` builds it and calls it.
//!
//! `story-data cat <file>` prints a data file decrypted (nothing when it is
//! missing). `write <file>` saves standard input. `has <term>` exits 0 when a
//! data file holds the term once decrypted, else 1. `port` prints a free port.
//! `field <name>` prints one field of the JSON object on standard input.
//! `<file>` is relative to `CAREERBREW_HOME`, whose key is `CAREERBREW_KEY_FILE`.

use careerbrew_vault::store::Store;
use careerbrew_vault::synthetic::key_for_data;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(found) => ExitCode::from(u8::from(!found)),
        Err(fault) => {
            eprintln!("story-data: {fault}");
            ExitCode::from(2)
        }
    }
}

/// `Ok(false)`: `has` found nothing.
fn run(args: &[&str]) -> Result<bool, String> {
    match args {
        ["port"] => {
            let socket = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
            println!("{}", socket.local_addr().map_err(|e| e.to_string())?.port());
        }
        ["field", name] => {
            let row: serde_json::Value =
                serde_json::from_str(&input()?).map_err(|e| e.to_string())?;
            match &row[*name] {
                serde_json::Value::Null => println!(),
                serde_json::Value::String(text) => println!("{text}"),
                value => println!("{value}"),
            }
        }
        ["cat" | "write" | "has", target] => {
            let root = variable("CAREERBREW_HOME")?;
            let key_file = variable("CAREERBREW_KEY_FILE")?;
            let key = |create| key_for_data(&root, &key_file, create);
            let store = Store::new(&root, true, &key);
            let read = |path: &Path| {
                store
                    .read_text(path, Some(""), false)
                    .map(Option::unwrap_or_default)
                    .map_err(|_| format!("cannot read {}", path.display()))
            };
            match args[0] {
                "cat" => std::io::stdout()
                    .write_all(read(&root.join(target))?.as_bytes())
                    .map_err(|e| e.to_string())?,
                "write" => {
                    let path = root.join(target);
                    if let Some(folder) = path.parent() {
                        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
                    }
                    store
                        .write_text(&path, &input()?)
                        .map_err(|_| format!("cannot write {}", path.display()))?;
                }
                _ => {
                    for path in files(&root)? {
                        if read(&path)?.contains(target) {
                            return Ok(true);
                        }
                    }
                    return Ok(false);
                }
            }
        }
        _ => return Err("usage: story-data cat|write|has <value> | port | field <name>".into()),
    }
    Ok(true)
}

fn variable(name: &str) -> Result<PathBuf, String> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| format!("{name} is not set"))
}

fn input() -> Result<String, String> {
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    Ok(text)
}

/// Every regular file under the data folder. A link is not followed.
fn files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                found.push(entry.path());
            }
        }
    }
    Ok(found)
}
