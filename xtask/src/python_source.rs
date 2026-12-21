//! Read public source through directory descriptors. Do not follow symlinks.
use ruff_python_ast::{visitor::Visitor, Mod, PythonVersion};
use ruff_python_parser::{parse_unchecked, Mode, ParseOptions};
use rustix::fs::{open, openat, statat, AtFlags, FileType, Mode as FileMode, OFlags};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

fn invalid() -> io::Error {
    io::Error::other("expected a regular public source file")
}

fn inspect(root: &Path, path: &str, read: bool) -> io::Result<Option<File>> {
    let mut parts = path.split('/');
    if parts
        .clone()
        .any(|part| matches!(part, "" | "." | ".." | ".git" | "private" | "data"))
    {
        return Err(invalid());
    }
    let file = parts.next_back().ok_or_else(invalid)?;
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let dirs = flags | OFlags::DIRECTORY;
    let mut parent = open(root, dirs, FileMode::empty())?;
    for part in parts {
        parent = openat(&parent, part, dirs, FileMode::empty())?;
    }
    let info = statat(&parent, file, AtFlags::SYMLINK_NOFOLLOW)?;
    if FileType::from_raw_mode(info.st_mode) != FileType::RegularFile {
        return Err(invalid());
    }
    if !read {
        return Ok(None);
    }
    let source = File::from(openat(
        &parent,
        file,
        flags | OFlags::NONBLOCK,
        FileMode::empty(),
    )?);
    if !source.metadata()?.is_file() {
        return Err(invalid());
    }
    Ok(Some(source))
}

pub fn regular(root: &Path, path: &str) -> io::Result<()> {
    inspect(root, path, false).map(|_| ())
}

pub fn read(root: &Path, path: &str) -> io::Result<String> {
    let mut text = String::new();
    inspect(root, path, true)?
        .ok_or_else(invalid)?
        .read_to_string(&mut text)?;
    Ok(text)
}

/// Use the same parser and target version as the teaching example checks.
pub fn visit(source: &str, visitor: &mut impl for<'a> Visitor<'a>) -> io::Result<()> {
    let options = ParseOptions::from(Mode::Module).with_target_version(PythonVersion::PY312);
    let parsed = parse_unchecked(source, options);
    let Mod::Module(module) = parsed.syntax() else {
        return Err(invalid());
    };
    if !parsed.has_no_syntax_errors() {
        return Err(io::Error::other("invalid Python syntax"));
    }
    visitor.visit_body(&module.body);
    Ok(())
}
