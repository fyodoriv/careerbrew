//! Which checkout a program serves. A downloaded program was built on a release
//! runner, so no run may read the build machine's folders.

use std::path::{Path, PathBuf};

/// The checkout that holds this program: `<root>/target/<profile>/<program>`.
/// A program elsewhere (a test binary, a custom target folder) was built here,
/// so the folder it was built from answers.
pub fn program() -> PathBuf {
    around_program().unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

/// [`program`] without the build-time answer.
pub fn around_program() -> Option<PathBuf> {
    let binary = std::env::current_exe().ok()?.canonicalize().ok()?;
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
