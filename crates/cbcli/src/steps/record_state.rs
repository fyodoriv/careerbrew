use crate::Outcome;
use std::io::ErrorKind;
use std::path::Path;

/// Reject non-files and redirected paths before opening a record or its lock.
pub(super) fn usable(root: &Path, path: &Path) -> bool {
    if !path
        .strip_prefix(root)
        .is_ok_and(|path| !path.as_os_str().is_empty())
    {
        return false;
    }
    for entry in path.ancestors().take_while(|entry| *entry != root) {
        match entry.symlink_metadata() {
            Ok(meta)
                if if entry == path {
                    meta.is_file()
                } else {
                    meta.is_dir()
                } => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            _ => return false,
        }
    }
    true
}

pub(super) fn refused(record: &str, next: &str) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("error: could not safely update {record}; {next}\n"),
        code: 2,
        emit_event: false,
    }
}
