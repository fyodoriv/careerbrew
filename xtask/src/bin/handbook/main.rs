fn main() -> std::process::ExitCode {
    careerbrew_xtask::handbook::command(&std::env::args().skip(1).collect::<Vec<_>>())
}
