//! `review-github-inventory OWNER/REPO`: print the review inventory of one
//! GitHub.com repository for an approved work-day watch step.

use careerbrew_xtask::review_inventory::{self, Limits, GROUP_OWNER_ENV};
use std::process::ExitCode;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: review-github-inventory [-h] OWNER/REPO";

fn repo(arg: &str) -> Option<(&str, &str)> {
    let shape = regex::Regex::new(r"^[A-Za-z0-9][A-Za-z0-9-]*/[A-Za-z0-9_.-]+$").ok()?;
    let (owner, repo) = arg.split_once('/')?;
    (shape.is_match(arg) && repo != "." && repo != "..").then_some((owner, repo))
}

fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!(
            "{USAGE}\n\nPrint a repo-scoped review inventory for an approved work-day watch step."
        );
        return ExitCode::SUCCESS;
    }
    let found = match args.as_slice() {
        [arg] => repo(arg),
        _ => None,
    };
    let Some((owner, name)) = found else {
        eprintln!("{USAGE}\nreview-github-inventory: error: use an explicit OWNER/REPO");
        return ExitCode::from(2);
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    let outer_owned = std::env::var(GROUP_OWNER_ENV).is_ok_and(|value| value == "1");
    let result = review_inventory::stable_inventory(
        owner,
        name,
        deadline,
        Limits::default(),
        &mut |cursor| {
            review_inventory::fetch_page("gh".as_ref(), owner, name, cursor, deadline, outer_owned)
        },
    );
    match result {
        Ok(ready) => {
            println!("{}", review_inventory::render(&ready));
            ExitCode::SUCCESS
        }
        Err(_) => {
            eprintln!("GitHub review inventory unavailable or incomplete");
            ExitCode::FAILURE
        }
    }
}
