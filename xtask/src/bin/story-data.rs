//! What the browser and command stories need from the data folder, without
//! Python (#2246). `tests/e2e/lib.sh` builds it and calls it.
//!
//! `story-data cat <file>` prints a data file decrypted (nothing when it is
//! missing). `write <file>` saves standard input. `has <term>` exits 0 when a
//! data file holds the term once decrypted, else 1. `port` prints a free port.
//! `field <name>` prints one field of the JSON object on standard input: a string as it is, any other
//! value on one line with the key order and spacing of Python's `json.dumps`.
//! `<file>` is relative to `CAREERBREW_HOME`, whose key is `CAREERBREW_KEY_FILE`.

use careerbrew_vault::bulk;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::json_yaml::{json_compact_python, json_read};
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

/// A free port from 20000 to 29999. A story's server starts seconds later, and
/// a port that the system picked itself (from 32768 on Linux, 49152 on a Mac)
/// can belong to any other connection by then. `start` keeps two stories apart.
fn free_port(start: u32) -> Option<u16> {
    (0..10_000)
        .filter_map(|step| u16::try_from(20_000 + (start % 10_000 + step) % 10_000).ok())
        .find(|port| TcpListener::bind(("127.0.0.1", *port)).is_ok())
}

/// `Ok(false)`: `has` found nothing.
fn run(args: &[&str]) -> Result<bool, String> {
    match args {
        ["port"] => {
            println!(
                "{}",
                free_port(std::process::id()).ok_or("no port is free")?
            );
        }
        ["field", name] => {
            let Canon::Map(rows) = json_read(&input()?)? else {
                return Err("field needs a JSON object".into());
            };
            let found = rows
                .into_iter()
                .find(|(key, _)| matches!(key, Canon::Str(key) if key == name));
            match found.map(|(_, value)| value) {
                None | Some(Canon::Null) => println!(),
                Some(Canon::Str(text)) => println!("{text}"),
                Some(value) => println!("{}", ordered(&value)?),
            }
        }
        // Every file holds the empty term: a leak check with an unset variable would pass.
        ["has", ""] => return Err("has needs a term".into()),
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
                    // The files Python's `vault.files()` names, searched as bytes.
                    for path in bulk::files(&store).map_err(|_| "cannot list the data files")? {
                        let bytes = store
                            .read_bytes(&path, false)
                            .map_err(|_| format!("cannot read {}", path.display()))?
                            .unwrap_or_default();
                        if bytes.windows(target.len()).any(|w| w == target.as_bytes()) {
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

/// Python's `json.dumps` without `sort_keys`: the vault's writers sort map keys.
fn ordered(value: &Canon) -> Result<String, String> {
    Ok(match value {
        Canon::Map(rows) => {
            let mut parts = Vec::new();
            for (key, value) in rows {
                parts.push(format!(
                    "{}: {}",
                    json_compact_python(key)?,
                    ordered(value)?
                ));
            }
            format!("{{{}}}", parts.join(", "))
        }
        Canon::List(items) => {
            let parts: Result<Vec<_>, _> = items.iter().map(ordered).collect();
            format!("[{}]", parts?.join(", "))
        }
        other => json_compact_python(other)?,
    })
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

#[cfg(test)]
mod tests {
    #[test]
    fn has_refuses_an_empty_term() {
        assert_eq!(super::run(&["has", ""]), Err("has needs a term".into()));
    }

    #[test]
    fn a_port_is_free_and_not_one_that_the_system_hands_out() {
        let first = super::free_port(u32::MAX).unwrap();
        let _taken = std::net::TcpListener::bind(("127.0.0.1", first)).unwrap();
        let second = super::free_port(u32::MAX).unwrap();
        assert_ne!(first, second);
        for port in [first, second] {
            assert!((20_000..30_000).contains(&port), "{port}");
        }
    }
}
