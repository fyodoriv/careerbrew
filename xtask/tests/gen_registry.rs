//! The two generators keep the bytes their Python scripts wrote. The committed
//! files are that recorded output (`scripts/gen-registry.py` and
//! `crates/policy/gen_tables.py`, run once more before their removal).

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const REGISTRY: &str = "crates/cbcli/registry/registry.json";
const ROUTES: &str = "config/native-routes.txt";

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn xtask(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .args(args)
        .current_dir(repo())
        .env("CAREERBREW_EVENTS", "off")
        .env("COLUMNS", "200")
        .output()
        .unwrap()
}

fn python() -> String {
    repo().join(".venv/bin/python").to_str().unwrap().to_owned()
}

fn gen_registry(root: &Path, more: &[&str]) -> Output {
    let python = python();
    let mut args = vec![
        "gen-registry",
        "--python",
        &python,
        "--root",
        root.to_str().unwrap(),
    ];
    args.extend(more);
    xtask(&args)
}

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap()
}

fn root() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("config")).unwrap();
    fs::create_dir_all(root.path().join("crates/cbcli/registry")).unwrap();
    root
}

#[test]
fn the_registry_and_routes_keep_the_recorded_bytes() {
    let root = root();
    let routes = read(repo().join(ROUTES));
    // A native line must stay; a gone action must go.
    fs::write(
        root.path().join(ROUTES),
        format!("{routes}gone.away native\n"),
    )
    .unwrap();
    let out = gen_registry(root.path(), &[]);
    assert!(out.status.success(), "{out:?}");
    assert!(
        read(root.path().join(REGISTRY)) == read(repo().join(REGISTRY)),
        "run: cargo xtask gen-registry"
    );
    assert!(read(root.path().join(ROUTES)) == routes);
    // The help text is that of the pinned Python: a new pin needs a new export.
    let meta: serde_json::Value = serde_json::from_str(&read(root.path().join(REGISTRY))).unwrap();
    let pin = read(repo().join(".python-version"));
    let minor: Vec<_> = pin.trim().split('.').take(2).collect();
    assert_eq!(meta["meta"]["python"], minor.join("."));
    assert_eq!(meta["meta"]["columns"], 80);
    let out = gen_registry(root.path(), &["--check"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "gen-registry: registry and routes match the CLI parser\n"
    );
}

#[test]
fn stale_check_reports_the_row_page_route_file_and_repair() {
    let root = root();
    let mut registry: serde_json::Value =
        serde_json::from_str(&read(repo().join(REGISTRY))).unwrap();
    let row = registry["rows"][0]["name"].as_str().unwrap().to_owned();
    registry["rows"][0]["help"] = "changed by hand".into();
    registry["help"]
        .as_object_mut()
        .unwrap()
        .remove("config set")
        .unwrap();
    fs::write(root.path().join(REGISTRY), registry.to_string()).unwrap();
    fs::write(root.path().join(ROUTES), "init native\n").unwrap();
    let out = gen_registry(root.path(), &["--check"]);
    assert_eq!(out.status.code(), Some(1));
    // The line the Python script printed for this damage, with the new command.
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        format!("gen-registry: the action registry is stale: rows.{row}, help['config set'], {ROUTES}\nfix: cargo xtask gen-registry\n")
    );
    assert_eq!(read(root.path().join(ROUTES)), "init native\n");
}

#[test]
fn a_bad_route_line_stops_the_write() {
    let root = root();
    fs::write(root.path().join(ROUTES), "init ruby\n").unwrap();
    let out = gen_registry(root.path(), &[]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "gen-registry: bad route line 'init ruby'; expected `<action> <python|native>`\n"
    );
    assert!(!root.path().join(REGISTRY).exists());
}

#[test]
fn the_policy_tables_keep_the_recorded_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let out_file = dir.path().join("tables.rs");
    let python = python();
    let out = xtask(&[
        "gen-policy-tables",
        "--python",
        &python,
        out_file.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{out:?}");
    assert!(
        read(&out_file) == read(repo().join("crates/policy/src/tables.rs")),
        "run: cargo xtask gen-policy-tables crates/policy/src/tables.rs"
    );
}
