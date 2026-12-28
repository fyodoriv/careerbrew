//! Compatibility entry for existing checkout scripts.
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    std::process::exit(careerbrew_cli::checkup_runs::execute(&args));
}
