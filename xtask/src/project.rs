//! The project's name, version, license and authors (#2461).
//! Their home is `[workspace.metadata.careerbrew]` in the root `Cargo.toml`, and the version
//! of the vault crate, which the native program reports. Until #304 a tree may hold only
//! `pyproject.toml`, so its `[project]` table is the fallback.
use toml::{Table, Value};

pub const ROOT: &str = "Cargo.toml";
pub const VERSION: &str = "crates/vault/Cargo.toml";
pub const PYTHON: &str = "pyproject.toml";

/// The values in the shape of `[project]`. `read` takes a repository path.
pub fn table(read: impl Fn(&str) -> Option<String>) -> Table {
    let parse = |path| {
        read(path)
            .and_then(|text| toml::from_str::<Table>(&text).ok())
            .unwrap_or_default()
    };
    let inner = |table: &Table, key: &str| table.get(key).and_then(Value::as_table).cloned();
    let native = inner(&parse(ROOT), "workspace")
        .and_then(|workspace| inner(&workspace, "metadata"))
        .and_then(|metadata| inner(&metadata, "careerbrew"));
    let Some(mut native) = native else {
        return inner(&parse(PYTHON), "project").unwrap_or_default();
    };
    if let Some(version) = inner(&parse(VERSION), "package").and_then(|p| p.get("version").cloned())
    {
        native.insert("version".into(), version);
    }
    native
}
