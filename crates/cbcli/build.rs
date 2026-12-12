//! Collects the native step modules in `src/steps/`, so that a step pull
//! request adds its own file and edits no shared list (issue #350).
//!
//! Each `.rs` file in that folder becomes `pub mod <name>;` in
//! `steps/mod.rs`, unless another file there loads it with
//! `#[path = "<file>"]` (a part of a bigger module). A module that serves
//! commands declares `pub const STEP: super::Step` and lands in `STEPS`, in
//! file-name order; a module without one is a helper other modules call.
use std::collections::BTreeSet;
use std::path::Path;

const STEP_LINE: &str = "pub const STEP: super::Step";

fn main() {
    let dir = Path::new("src/steps");
    println!("cargo:rerun-if-changed=src/steps");
    let mut files: Vec<(String, String)> = std::fs::read_dir(dir)
        .expect("src/steps is readable")
        .map(|entry| entry.expect("src/steps entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).expect("step module is UTF-8");
            (name, text)
        })
        .collect();
    files.sort();
    let parts: BTreeSet<&str> = files
        .iter()
        .flat_map(|(_, text)| text.lines())
        .filter_map(|line| line.trim().strip_prefix("#[path = \""))
        .filter_map(|rest| rest.strip_suffix("\"]"))
        .collect();
    let mut modules = Vec::new();
    let mut steps = Vec::new();
    for (name, text) in &files {
        if name == "mod.rs" || parts.contains(name.as_str()) {
            continue;
        }
        let module = name.trim_end_matches(".rs").to_owned();
        if text.lines().any(|line| line.starts_with(STEP_LINE)) {
            steps.push(module.clone());
        }
        modules.push(module);
    }
    // A `mod` line in an `include!`d file looks for its file next to the
    // generated one, so the generated file only lists names: `mod.rs` passes
    // a macro that declares the modules there, beside their files.
    let out = format!(
        "macro_rules! step_modules {{\n    ($then:ident) => {{\n        $then!({}; {});\n    }};\n}}\n",
        modules.join(", "),
        steps.join(", ")
    );
    let target = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("steps.rs");
    if std::fs::read_to_string(&target).ok().as_deref() != Some(out.as_str()) {
        std::fs::write(&target, out).expect("write steps.rs");
    }
}
