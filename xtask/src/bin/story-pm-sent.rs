//! A sent PM update with its app-send receipt, as the web app's send keeps it,
//! for the promise outcome story (US-110) without Python (#2246).
//!
//! `story-pm-sent <day> <channel> <ts>` reads the text on standard input. The
//! data folder is `CAREERBREW_HOME`; `CAREERBREW_NOW` pins the clock.

use careerbrew_day::pm_learn::{save_sent, Receipt};
use careerbrew_day::promises::ProsePromises;
use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(fault) => {
            eprintln!("story-pm-sent: {fault}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [day, channel, ts] = args.as_slice() else {
        return Err("usage: story-pm-sent <day> <channel> <ts>".into());
    };
    let root = std::env::var_os("CAREERBREW_HOME").map(PathBuf::from);
    let root = root.ok_or("CAREERBREW_HOME is not set")?;
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    let receipt = Receipt { channel, ts };
    save_sent(&root, day, &text, Some(&receipt), &ProsePromises)
        .map_err(|_| format!("cannot save the update of {day}"))
}
