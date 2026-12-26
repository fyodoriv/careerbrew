//! The project's name, version, license and authors (#2461).
//! Their home is `[workspace.metadata.careerbrew]` in the root `Cargo.toml`, and the version
//! of the vault crate, which the native program reports. Until #304 a tree may hold only
//! `pyproject.toml`, so its `[project]` table is the fallback.
use std::{fs, path::Path};
use toml::{Table, Value};

pub const ROOT: &str = "Cargo.toml";
pub const VERSION: &str = "crates/vault/Cargo.toml";
pub const PYTHON: &str = "pyproject.toml";

fn inner(table: &Table, key: &str) -> Option<Table> {
    table.get(key).and_then(Value::as_table).cloned()
}

fn metadata(read: &impl Fn(&str) -> Option<String>) -> Option<Table> {
    let root = toml::from_str::<Table>(&read(ROOT)?).ok()?;
    inner(
        &inner(&inner(&root, "workspace")?, "metadata")?,
        "careerbrew",
    )
}

/// The file a message about these values names.
pub fn home(read: impl Fn(&str) -> Option<String>) -> &'static str {
    if metadata(&read).is_some() {
        ROOT
    } else {
        PYTHON
    }
}

/// The values in the shape of `[project]`. `read` takes a repository path.
pub fn table(read: impl Fn(&str) -> Option<String>) -> Table {
    let parse = |path| {
        read(path)
            .and_then(|text| toml::from_str::<Table>(&text).ok())
            .unwrap_or_default()
    };
    let Some(mut native) = metadata(&read) else {
        return inner(&parse(PYTHON), "project").unwrap_or_default();
    };
    if let Some(version) = inner(&parse(VERSION), "package").and_then(|p| p.get("version").cloned())
    {
        native.insert("version".into(), version);
    }
    native
}

/// True once #304 removed the Python package: the Cargo manifests name the project and
/// there is no `pyproject.toml`. Checks that only compare with Python retire then. A tree
/// without the Cargo names (a test fixture, a damaged checkout) is still checked.
pub fn python_retired(root: &Path) -> bool {
    !root.join(PYTHON).exists()
        && fs::read_to_string(root.join(ROOT))
            .is_ok_and(|text| text.contains("\n[workspace.metadata.careerbrew]\n"))
}

/// `python_retired` for the checkout this program was built from: what a test asks.
pub fn retired_here() -> bool {
    python_retired(&Path::new(env!("CARGO_MANIFEST_DIR")).join(".."))
}
