//! `deck-check <deck.html>`: print each part a meeting deck lacks and fail.

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(path), None) = (args.next(), args.next()) else {
        eprintln!("usage: deck-check <deck.html>");
        return ExitCode::from(2);
    };
    let html = match std::fs::read_to_string(&path) {
        Ok(html) => html,
        Err(error) => {
            eprintln!("deck-check: cannot read the deck: {error}");
            return ExitCode::from(2);
        }
    };
    let found = careerbrew_reports::deck::problems(&html);
    for line in &found {
        println!("{line}");
    }
    if found.is_empty() {
        println!("deck: every part is there");
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
