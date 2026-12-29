//! The project's name, version, license and authors (#2461).
//! Their home is `[workspace.metadata.careerbrew]` in the root `Cargo.toml`, and the version
//! of the vault crate, which the native program reports.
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

/// Read only the workspace identity and the version reported by the native program.
pub fn table(read: impl Fn(&str) -> Option<String>) -> Table {
    let parse = |path| {
        read(path)
            .and_then(|text| toml::from_str::<Table>(&text).ok())
            .unwrap_or_default()
    };
    let Some(mut native) = metadata(&read) else {
        return Table::new();
    };
    native.remove("version");
    if let Some(version) = inner(&parse(VERSION), "package").and_then(|p| p.get("version").cloned())
    {
        native.insert("version".into(), version);
    }
    native
}

/// The trees #304 deletes the Python code from.
pub const PYTHON_TREES: [&str; 1] = ["src/careerbrew"];

/// True when `folder` still holds a `.py` file. A folder that cannot be read
/// counts as holding one, so an unsure answer keeps the checks.
fn holds_python(folder: &Path) -> bool {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => return error.kind() != std::io::ErrorKind::NotFound,
    };
    entries.into_iter().any(|entry| {
        let Ok(entry) = entry else { return true };
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            entry.file_name() != "__pycache__" && holds_python(&path)
        } else {
            path.extension().is_some_and(|kind| kind == "py")
        }
    })
}

/// Only the dependency-free December sync bridge may remain (#3240).
fn no_python_package(root: &Path) -> bool {
    let text = match fs::read_to_string(root.join(PYTHON)) {
        Ok(text) => text,
        Err(error) => return error.kind() == std::io::ErrorKind::NotFound,
    };
    let Ok(mut manifest) = toml::from_str::<Table>(&text) else {
        return false;
    };
    let Some(Value::Table(mut project)) = manifest.remove("project") else {
        return false;
    };
    matches!(project.remove("version"), Some(Value::String(_)))
        && project.len() == 1
        && project.get("name").and_then(Value::as_str) == Some("careerbrew")
        && manifest == toml::from_str::<Table>("[tool.uv]\npackage = false").unwrap()
}

/// True once #304 removed the Python package: the Cargo manifests name the project,
/// no installable project remains and no `.py` file is tracked anywhere or left
/// in [`PYTHON_TREES`]. An unreadable Git index keeps the checks active.
/// Checks that only compare with Python retire then. Any other tree (a test fixture,
/// a half-done delete, a damaged checkout) is still checked.
pub fn python_retired(root: &Path) -> bool {
    no_python_package(root)
        && fs::read_to_string(root.join(ROOT))
            .is_ok_and(|text| text.contains("\n[workspace.metadata.careerbrew]\n"))
        && !PYTHON_TREES
            .iter()
            .any(|tree| holds_python(&root.join(tree)))
        && std::process::Command::new("git")
            .current_dir(root)
            .args(["ls-files", "-z", "--", "*.py"])
            .output()
            .is_ok_and(|out| out.status.success() && out.stdout.is_empty())
}

/// `python_retired` for the checkout this program was built from: what a test asks.
pub fn retired_here() -> bool {
    python_retired(&Path::new(env!("CARGO_MANIFEST_DIR")).join(".."))
}
