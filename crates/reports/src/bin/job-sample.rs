//! The job-market posting sample (#1293): prints `knowledge/job-market.yaml`
//! rows from public job boards. `careerbrew_reports::job_sample` does the work.
use careerbrew_reports::job_sample;
use std::process::ExitCode;

const RULES: &str = include_str!("../../../../config/job-sample.yaml");

fn main() -> ExitCode {
    // A job-hunt read: a corporate machine refuses it, like `jobs market`.
    if !matches!(careerbrew_setup::machine::role(), Ok(role) if role != "corporate") {
        eprintln!("job-sample is personal-only: this machine's role refuses it.");
        return ExitCode::from(2);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    match job_sample::run(&args, RULES, &today) {
        Ok(out) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("job-sample: {error}");
            ExitCode::from(2)
        }
    }
}
