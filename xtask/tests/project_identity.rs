//! The project's name, version, license and authors have one home in the Cargo manifests.
use careerbrew_xtask::project::{self, PYTHON, ROOT, VERSION};
use std::{fs, path::Path};
use toml::Table;

#[test]
fn the_cargo_manifests_and_lock_agree() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let read = |path: &str| fs::read_to_string(root.join(path)).ok();
    assert!(read(ROOT)
        .unwrap()
        .contains("\n[workspace.metadata.careerbrew]\n"));
    let native = project::table(read);
    for key in ["name", "version", "license", "authors"] {
        assert!(native.contains_key(key), "no {key} in the Cargo manifests");
    }
    let lock: Table = toml::from_str(&read("Cargo.lock").unwrap()).unwrap();
    let versions: Vec<_> = lock["package"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["name"].as_str() == Some("careerbrew-vault"))
        .map(|p| &p["version"])
        .collect();
    assert_eq!(versions, [&native["version"]]);
    if let Some(text) = read(PYTHON) {
        let bridge: Table = toml::from_str(&text).unwrap();
        assert_eq!(bridge["project"]["version"], native["version"]);
        assert_eq!(bridge["tool"]["uv"]["package"].as_bool(), Some(false));
        assert!(project::python_retired(root));
    }
}

#[test]
fn only_cargo_can_supply_identity_and_only_vault_supplies_version() {
    for root in [
        None,
        Some("invalid"),
        Some("[workspace.metadata.careerbrew]\nname=\"native\"\nversion=\"old\""),
    ] {
        let native = project::table(|path| match path {
            ROOT => root.map(str::to_owned),
            VERSION => None,
            PYTHON => panic!("attempted Python fallback"),
            _ => panic!("unexpected manifest"),
        });
        assert!(!native.contains_key("version"));
        assert_eq!(
            native.get("name").and_then(toml::Value::as_str),
            root.filter(|s| s.starts_with('[')).map(|_| "native")
        );
    }
}

#[test]
fn one_python_file_left_keeps_the_python_checks() {
    let tree = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(tree.path())
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    git(&["init", "-q"]);
    let write = |path: &str, text: &str| {
        let path = tree.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("Cargo.toml", "\n[workspace.metadata.careerbrew]\n");
    write("src/careerbrew/__pycache__/old.py", "");
    assert!(project::python_retired(tree.path()));
    for left in ["src/careerbrew/work/left.py", "src/careerbrew/day/left.py"] {
        write(left, "");
        assert!(!project::python_retired(tree.path()), "{left}");
        std::fs::remove_file(tree.path().join(left)).unwrap();
    }
    let bridge =
        "[project]\nname = \"careerbrew\"\nversion = \"0.1.0\"\n[tool.uv]\npackage = false\n";
    write(PYTHON, bridge);
    assert!(project::python_retired(tree.path()));
    for extra in [
        "[project.scripts]\napp = 'app:main'",
        "[build-system]\nrequires = []",
        "[dependency-groups]\ndev = ['fixture']",
    ] {
        write(PYTHON, &format!("{bridge}{extra}"));
        assert!(!project::python_retired(tree.path()), "{extra}");
    }
    write(PYTHON, bridge);
    write("scripts/x.py", "");
    assert!(project::python_retired(tree.path()));
    git(&["add", "-f", "--", "scripts/x.py"]);
    assert!(!project::python_retired(tree.path()));
    // A missing working copy does not remove the file from the index.
    fs::remove_file(tree.path().join("scripts/x.py")).unwrap();
    assert!(!project::python_retired(tree.path()));
}
