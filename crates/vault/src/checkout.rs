//! Which checkout a program serves. A downloaded program was built on a release
//! runner, so no run may read the build machine's folders.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The file of this program, asked once; `main` asks at its start. Linux adds
/// " (deleted)" to the path of a program that an update or a build replaced, so
/// that ending is cut when a file is at the rest of the path.
pub fn exe() -> Option<PathBuf> {
    static EXE: OnceLock<Option<PathBuf>> = OnceLock::new();
    EXE.get_or_init(|| std::env::current_exe().ok().map(at_its_path))
        .clone()
}

fn at_its_path(named: PathBuf) -> PathBuf {
    let rest = named
        .to_str()
        .and_then(|path| path.strip_suffix(" (deleted)"))
        .map(PathBuf::from);
    match rest {
        // A file whose own name has that ending stays.
        Some(rest) if !named.is_file() && rest.is_file() => rest,
        _ => named,
    }
}

/// The checkout that holds this program: `<root>/target/<profile>/<program>`.
/// A program elsewhere (a test binary, a custom target folder) was built here,
/// so the folder it was built from answers.
pub fn program() -> PathBuf {
    around_program().unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

/// [`program`] without the build-time answer.
pub fn around_program() -> Option<PathBuf> {
    let binary = exe()?.canonicalize().ok()?;
    let target = binary.parent()?.parent()?;
    if target.file_name()? != "target" {
        return None;
    }
    let root = target.parent()?;
    is_checkout(root).then(|| root.to_owned())
}

pub fn is_checkout(root: &Path) -> bool {
    root.join("Cargo.toml").is_file() && root.join("config/native-routes.txt").is_file()
}

/// The checkout the launcher named (`CAREERBREW_NATIVE_REPO`), else [`program`].
pub fn root() -> PathBuf {
    std::env::var_os("CAREERBREW_NATIVE_REPO")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(program)
}
