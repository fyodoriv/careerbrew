use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

/// Cargo knows the target directory and build profile. Cache the path only
/// for this test process, before a fixture replaces HOME and PATH.
pub fn binary() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let built = Command::new("cargo")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args([
                "build",
                "--locked",
                "-p",
                "careerbrew-cli",
                "--bin",
                "careerbrew-native",
                "--message-format=json",
            ])
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        String::from_utf8(built.stdout)
            .unwrap()
            .lines()
            .find_map(|line| {
                let row: serde_json::Value = serde_json::from_str(line).ok()?;
                if row["target"]["name"] == "careerbrew-native" {
                    return row["executable"].as_str().map(PathBuf::from);
                }
                None
            })
            .expect("Cargo did not report the native renderer")
    })
}
