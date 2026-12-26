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
    let snapshot = repo().join(REGISTRY);
    let mut args = vec![
        "gen-registry",
        "--from",
        snapshot.to_str().unwrap(),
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
        "the imported snapshot changed"
    );
    assert!(read(root.path().join(ROUTES)) == routes);

    let out = gen_registry(root.path(), &["--check"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "gen-registry: registry and routes match the snapshot\n"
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
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        format!("gen-registry: the action registry is stale: rows.{row}, help['config set'], {ROUTES}\nfix: review {REGISTRY}, then run cargo xtask gen-registry\n")
    );
    assert_eq!(read(root.path().join(ROUTES)), "init native\n");
}

#[test]
fn an_invalid_snapshot_preserves_both_files() {
    let root = root();
    fs::write(root.path().join(REGISTRY), "saved").unwrap();
    fs::write(root.path().join(ROUTES), "init native\n").unwrap();
    let source = root.path().join("broken.json");
    let import = || {
        xtask(&[
            "gen-registry",
            "--root",
            root.path().to_str().unwrap(),
            "--from",
            source.to_str().unwrap(),
        ])
    };
    let reject = |bad: &serde_json::Value| {
        fs::write(&source, bad.to_string()).unwrap();
        let out = import();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(read(root.path().join(REGISTRY)), "saved");
        assert_eq!(read(root.path().join(ROUTES)), "init native\n");
    };
    use serde_json::json;
    reject(&json!({"rows":[]}));
    reject(&json!({"meta":{"rows":1},"rows":[{"route":null}]}));
    let mut snapshot: serde_json::Value =
        serde_json::from_str(&read(repo().join(REGISTRY))).unwrap();
    let web = json!({
        "name":"web.sample", "route":"/api/actions/web.sample", "command":"POST /api/actions/web.sample",
        "help":"Sample", "args":[], "ui":true, "terminal_only":null, "confirm":null, "agent_note":"Sample"
    });
    let rows = snapshot["rows"].as_array_mut().unwrap();
    let last = rows.len();
    rows.push(web.clone());
    snapshot["meta"]["rows"] = (last + 1).into();
    for field in [
        "name",
        "command",
        "help",
        "args",
        "ui",
        "terminal_only",
        "confirm",
        "agent_note",
    ] {
        let mut broken = web.clone();
        broken.as_object_mut().unwrap().remove(field);
        snapshot["rows"][last] = broken;
        reject(&snapshot);
    }
    for (field, value) in [
        ("route", json!(null)),
        ("route", json!(42)),
        ("route", json!("")),
        ("name", json!(false)),
        ("name", json!("")),
        ("command", json!([])),
        ("command", json!("POST /api/actions/other")),
    ] {
        snapshot["rows"][last] = web.clone();
        snapshot["rows"][last][field] = value;
        reject(&snapshot);
    }
    snapshot["rows"][last] = web;
    fs::write(&source, snapshot.to_string()).unwrap();
    let out = import();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(read(root.path().join(REGISTRY)), snapshot.to_string());
    assert!(!read(root.path().join(ROUTES)).contains("web.sample"));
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
    // Retired with Python (#304): the export reads the Python command parser.
    if careerbrew_xtask::project::retired_here() {
        return;
    }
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
        "run: cargo xtask gen-policy-tables --python .venv/bin/python crates/policy/src/tables.rs"
    );
}

/// The gate's `registry` step: no uv, no Python (PATH holds neither), and each
/// planted fault is named.
#[test]
fn check_without_python_catches_each_planted_fault() {
    let registry = read(repo().join(REGISTRY));
    let routes = read(repo().join(ROUTES));
    let parsed: serde_json::Value = serde_json::from_str(&registry).unwrap();
    let empty = tempfile::tempdir().unwrap();
    let check = |registry: &str, routes: &str| {
        let root = root();
        fs::write(root.path().join(REGISTRY), registry).unwrap();
        fs::write(root.path().join(ROUTES), routes).unwrap();
        Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
            .args(["gen-registry", "--check", "--root"])
            .arg(root.path())
            .env("PATH", empty.path())
            .output()
            .unwrap()
    };
    let clean = check(&registry, &routes);
    assert!(clean.status.success(), "{clean:?}");

    let planted = |edit: &dyn Fn(&mut serde_json::Value), named: &str| {
        let mut bad = parsed.clone();
        edit(&mut bad);
        let out = check(&bad.to_string(), &routes);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{named}: {out:?}");
        assert!(err.contains(named), "{named}: {err}");
    };
    let first = parsed["rows"][0]["name"].as_str().unwrap().to_owned();
    let page = first.replace('.', " ");
    planted(&|r| r["meta"]["rows"] = 1.into(), "meta.rows");
    planted(
        &|r| {
            let row = r["rows"][0].clone();
            r["rows"].as_array_mut().unwrap().push(row);
        },
        "(twice)",
    );
    planted(&|r| r["rows"][0]["command"] = "other".into(), ".command");
    planted(&|r| r["rows"][0]["confirm"] = "other".into(), ".confirm");
    planted(
        &|r| {
            r["help"].as_object_mut().unwrap().remove(&page);
        },
        "help['",
    );
    planted(&|r| r["help"]["gone away"] = "x".into(), "(no command)");
    planted(
        &|r| r["notes"]["confirm"]["gone.away"] = "x".into(),
        "unknown action gone.away",
    );

    let fewer = routes.replacen(&format!("\n{first} "), "\ngone.away ", 1);
    assert_ne!(fewer, routes);
    let out = check(&registry, &fewer);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains(ROUTES));
    let out = check("not json", &routes);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
}
