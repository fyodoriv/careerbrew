//! The project's name, version, license and authors have one home in the Cargo manifests.
//! Until #304 `pyproject.toml` holds them too, and both must agree (#2461).
use careerbrew_xtask::project::{self, PYTHON, ROOT, VERSION};
use std::{fs, path::Path};
use toml::Table;

#[test]
fn the_cargo_manifests_and_pyproject_name_the_same_project() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let read = |path: &str| fs::read_to_string(root.join(path)).ok();
    assert!(read(ROOT)
        .unwrap()
        .contains("\n[workspace.metadata.careerbrew]\n"));
    let native = project::table(read);
    for key in ["name", "version", "license", "authors"] {
        assert!(native.contains_key(key), "no {key} in the Cargo manifests");
    }
    let Some(python) = read(PYTHON) else {
        return;
    };
    let python: Table = toml::from_str(&python).unwrap();
    for (key, value) in &native {
        assert_eq!(
            python["project"].get(key),
            Some(value),
            "`{key}` differs between {PYTHON} and the Cargo manifests"
        );
    }
}

#[test]
fn the_cargo_values_win_and_need_no_pyproject() {
    for python in [true, false] {
        let native = project::table(|path| match path {
            ROOT => Some("[workspace.metadata.careerbrew]\nname = \"native\"\n".into()),
            VERSION => Some("[package]\nversion = \"2.0.0\"\n".into()),
            PYTHON if python => Some("[project]\nname = \"old\"\nversion = \"1.0.0\"\n".into()),
            _ => None,
        });
        assert_eq!(native["name"].as_str(), Some("native"));
        assert_eq!(native["version"].as_str(), Some("2.0.0"));
    }
}

#[test]
fn one_python_file_left_keeps_the_python_checks() {
    let tree = tempfile::tempdir().unwrap();
    let write = |path: &str, text: &str| {
        let path = tree.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("Cargo.toml", "\n[workspace.metadata.careerbrew]\n");
    write("src/careerbrew/__pycache__/old.py", "");
    write("tests/unit/data.json", "{}");
    assert!(project::python_retired(tree.path()));
    for left in ["src/careerbrew/work/left.py", "tests/unit/test_left.py"] {
        write(left, "");
        assert!(!project::python_retired(tree.path()), "{left}");
        std::fs::remove_file(tree.path().join(left)).unwrap();
    }
}
