use careerbrew_vault::transfer::Context;
use careerbrew_web::{cases, server};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

fn usage() -> ExitCode {
    eprintln!("usage: web-component --all | serve [--port N] [--python <python>] [--dist <dir>]");
    ExitCode::from(2)
}

fn serve(args: &[String]) -> ExitCode {
    let mut port: u16 = 8765;
    let mut python: Option<PathBuf> = None;
    let mut dist: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let Some(value) = it.next() else {
            return usage();
        };
        match flag.as_str() {
            "--port" => match value.parse() {
                Ok(p) => port = p,
                Err(_) => return usage(),
            },
            "--python" => python = Some(PathBuf::from(value)),
            "--dist" => dist = Some(PathBuf::from(value)),
            _ => return usage(),
        }
    }
    let Ok(ctx) = Context::from_env() else {
        eprintln!("web-component: CAREERBREW_HOME is required");
        return ExitCode::from(2);
    };
    let listener = match server::bind(port) {
        Ok(listener) => listener,
        Err(_) => {
            eprintln!(
                "web-component: cannot listen on 127.0.0.1:{port} (another program may use it)"
            );
            return ExitCode::from(1);
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
    let dist = dist.unwrap_or_else(|| PathBuf::from("web/dist"));
    let pinned = std::env::var("CAREERBREW_SERVE_TOKEN")
        .ok()
        .filter(|t| !t.is_empty());
    // A named front serves the owner's home, so a team home forwards here too.
    let state = Arc::new(server::State::new(ctx, port, pinned, dist).forwarding_team_homes());
    server::exit_on_signals(&[libc::SIGTERM, libc::SIGINT, libc::SIGHUP]);
    if let Some(python) = python {
        state.handler_on_demand(python);
        // This front starts it at once; early requests wait for it.
        let state = Arc::clone(&state);
        std::thread::spawn(move || state.backend_port());
    }
    state.start_asks_warmer();
    println!(
        "careerbrew web app (native): http://127.0.0.1:{port}/ (sign in with `careerbrew open`; the token never prints)"
    );
    server::run(listener, state);
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.first().map(String::as_str) {
        Some("--all") if args.len() == 1 => match cases::run_all() {
            Ok(text) => {
                print!("{text}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("web-component: {error}");
                ExitCode::from(2)
            }
        },
        Some("serve") => serve(&args[1..]),
        _ => usage(),
    }
}
