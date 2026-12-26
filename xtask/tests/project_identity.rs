//! The project's name, version, license and authors have one home in the Cargo manifests.
//! Until #304 `pyproject.toml` holds them too, and both must agree (#2461).
use careerbrew_xtask::project::{self, PYTHON, ROOT};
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
