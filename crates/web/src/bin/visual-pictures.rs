//! Exchange Linux visual evidence through workflow logs. Keep browser specs in TypeScript.
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

const SHOTS: &str = "web/visual/__screenshots__";
const INVENTORY: &str = "docs/proof/public-readiness-binaries.d";
type Result<T> = io::Result<T>;
fn error(s: impl Into<String>) -> io::Error {
    io::Error::other(s.into())
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn picture(path: &str) -> bool {
    let Some((dir, name)) = path
        .strip_prefix("web/visual/__screenshots__/")
        .and_then(|s| s.split_once('/'))
    else {
        return false;
    };
    let valid = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    };
    dir.strip_suffix(".spec.ts").is_some_and(valid)
        && ["-desktop-linux.png", "-phone-linux.png"]
            .iter()
            .any(|suffix| name.strip_suffix(suffix).is_some_and(valid))
}

// Reject symlinked parents and hard-linked outputs before any log entry is written.
fn safe(path: &Path) -> Result<()> {
    for part in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        match fs::symlink_metadata(part) {
            Ok(m)
                if m.is_symlink()
                    || (part == path && (!m.is_file() || m.nlink() != 1))
                    || (part != path && !m.is_dir()) =>
            {
                return Err(error("unsafe picture destination"))
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}
fn row(path: &str) -> PathBuf {
    Path::new(INVENTORY).join(format!("{path}.tsv"))
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    safe(path)?;
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(path, bytes)
}

fn record(path: &str, digest: &str) -> Result<()> {
    let spec = path
        .rsplit_once('/')
        .unwrap()
        .0
        .replace("/__screenshots__", "");
    write_file(
        &row(path),
        format!("generated\t{digest}\t{spec}\n").as_bytes(),
    )
}

fn block(kind: &str, path: &str) -> Result<()> {
    let bytes = fs::read(path)?;
    println!("{kind}-begin {path} {}", hash(&bytes));
    let encoded = STANDARD.encode(bytes);
    for line in encoded.as_bytes().chunks(1000) {
        println!("{}", std::str::from_utf8(line).unwrap())
    }
    println!("{kind}-end {path}");
    Ok(())
}

fn print_picture(path: &str) -> Result<()> {
    if !picture(path) {
        return Err(error(format!(
            "not a Linux picture of a visual test: {path}"
        )));
    }
    safe(Path::new(path))?;
    block("visual-picture", path)
}

fn walk(dir: &Path, items: &mut Vec<String>) -> Result<()> {
    if dir.is_symlink() || !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            walk(&entry.path(), items)?
        } else if entry.file_type()?.is_file() {
            items.push(entry.path().to_string_lossy().into_owned())
        }
    }
    Ok(())
}

fn rows() -> Result<()> {
    if !Path::new(INVENTORY).is_dir() {
        return Err(error(format!("no inventory folder: {INVENTORY}")));
    }
    let mut items = Vec::new();
    walk(Path::new(SHOTS), &mut items)?;
    let mut count = 0;
    for path in items.into_iter().filter(|s| picture(s)) {
        safe(Path::new(&path))?;
        record(&path, &hash(&fs::read(&path)?))?;
        count += 1;
    }
    let mut entries = Vec::new();
    walk(&Path::new(INVENTORY).join(SHOTS), &mut entries)?;
    let mut removed = 0;
    for file in entries {
        let Some(name) = file.strip_suffix(".tsv") else {
            continue;
        };
        let content = Path::new(name).strip_prefix(INVENTORY).unwrap();
        if !content.is_file() {
            safe(Path::new(&file))?;
            fs::remove_file(file)?;
            removed += 1;
        }
    }
    println!("visual-pictures: wrote {count} row(s) in {INVENTORY} and removed {removed} row(s) of pictures that are gone");
    Ok(())
}

fn failures() -> Result<()> {
    let dir = Path::new("web/test-results");
    if !dir.is_dir() {
        println!("visual-pictures: no web/test-results folder: no visual test failed");
        return Ok(());
    }
    let mut items = Vec::new();
    walk(dir, &mut items)?;
    items.sort();
    let mut count = 0;
    for path in items {
        if path.ends_with("/error-context.md") {
            println!("visual-failure-text-begin {path}");
            io::stdout().write_all(&fs::read(&path)?)?;
            println!("\nvisual-failure-text-end {path}");
        } else if ["-actual.png", "-expected.png", "-diff.png"]
            .iter()
            .any(|s| path.ends_with(s))
        {
            block("visual-failure", &path)?
        } else {
            continue;
        }
        count += 1;
    }
    println!("visual-pictures: printed {count} file(s) of failed visual tests");
    Ok(())
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    out.status.success().then(|| {
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_owned()
    })
}

fn fetch(args: &[String]) -> Result<()> {
    let log = match args {
        [flag, file] if flag == "--log" => fs::read_to_string(file)?,
        [id] if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) => {
            let origin=output("gh",&["api",&format!("repos/{{owner}}/{{repo}}/actions/runs/{id}"),"--jq",r#"[.path, .event, (.head_repository.full_name == .repository.full_name | tostring)] | join(" ")"#]).ok_or_else(||error(format!("cannot read run {id}")))?;
            if origin != ".github/workflows/visual-pictures.yml workflow_dispatch true" {
                return Err(error(format!("run {id} is not a drawing run of this repository (gh run list --workflow visual-pictures.yml)")));
            }
            output("gh", &["run", "view", id, "--log"])
                .ok_or_else(|| error(format!("cannot read the log of run {id}")))?
        }
        _ => {
            return Err(error(
                "fetch needs a run id (gh run list --workflow visual-pictures.yml) or --log <file>",
            ))
        }
    };
    let mut pending = None;
    let mut checked = Vec::new();
    let inventory = Path::new(INVENTORY).is_dir();
    for line in log.lines() {
        if let Some((_, data)) = line.rsplit_once("visual-picture-begin ") {
            if pending.is_some() {
                return Err(error("incomplete picture block"));
            }
            let mut fields = data.split_whitespace();
            let path = fields.next().unwrap_or_default();
            let want = fields.next().unwrap_or_default();
            if !picture(path) {
                return Err(error(format!("refused path in the log: {path}")));
            }
            if want.len() != 64
                || !want
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                return Err(error(format!("no SHA-256 for {path}")));
            }
            safe(Path::new(path))?;
            if inventory {
                safe(&row(path))?
            }
            pending = Some((path, want, String::new()));
        } else if let Some((_, end)) = line.rsplit_once("visual-picture-end ") {
            let Some((path, want, body)) = pending.take() else {
                continue;
            };
            if end != path {
                return Err(error("mismatched picture block"));
            }
            let bytes = STANDARD
                .decode(body)
                .map_err(|_| error(format!("bad base64 for {path}")))?;
            if hash(&bytes) != want {
                return Err(error(format!(
                    "{path} does not have the SHA-256 the run printed (a cut log?)"
                )));
            }
            if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err(error(format!("{path} is not a PNG")));
            }
            checked.push((path, want, bytes));
        } else if let Some((_, _, body)) = &mut pending {
            body.push_str(line.split_whitespace().last().unwrap_or_default())
        }
    }
    if pending.is_some() {
        return Err(error("incomplete picture block"));
    }
    if checked.is_empty() {
        return Err(error(
            "the log holds no picture (a run prints only new or changed pictures)",
        ));
    }
    for (path, want, bytes) in &checked {
        write_file(Path::new(path), bytes)?;
        if inventory {
            record(path, want)?;
        }
    }
    println!("visual-pictures: wrote {} picture(s) and their rows in {INVENTORY}; open each picture before you commit it",checked.len());
    Ok(())
}

fn draw(args: &[String]) -> Result<bool> {
    let mode = args.first().map(String::as_str).unwrap_or("changed");
    let pattern = args.get(1).map(String::as_str).unwrap_or_default();
    if !matches!(mode, "changed" | "all" | "none") {
        return Err(error(format!(
            "draw takes changed, all or none (got: {mode})"
        )));
    }
    if !pattern
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b" _:|.-".contains(&b))
    {
        return Err(error(
            "the test name pattern may hold only letters, digits, spaces and _ : | . -",
        ));
    }
    let root = env::current_dir()?;
    env::set_current_dir("web")?;
    if output("node", &["-p", "process.platform"]).as_deref() != Some("linux") {
        return Err(error("draw runs on the hosted Linux runner only: gh workflow run visual-pictures.yml --ref <branch>"));
    }
    let info = |key| {
        env::var(key)
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".into())
    };
    println!(
        "visual-environment image {} {}",
        info("ImageOS"),
        info("ImageVersion")
    );
    println!(
        "visual-environment playwright {}",
        output("npx", &["playwright", "--version"]).unwrap_or_default()
    );
    for (family, font) in [
        ("sans-serif", "Liberation Sans"),
        ("monospace", "monospace"),
    ] {
        println!(
            "visual-environment {family} {}",
            output(
                "fc-match",
                &["-f", "%{family} %{fontversion} %{file}", font]
            )
            .unwrap_or_default()
        );
    }
    let run = |update: bool| {
        let mut cmd = Command::new("npx");
        cmd.args([
            "playwright",
            "test",
            "-c",
            "playwright.visual.config.ts",
            "--reporter=line",
        ]);
        if update {
            cmd.arg(format!("--update-snapshots={mode}"));
        }
        if !pattern.is_empty() {
            cmd.args(["--grep", pattern]);
        }
        cmd.status().is_ok_and(|s| s.success())
    };
    if mode != "none" && !run(true) {
        println!("visual-pictures: the drawing run failed; the comparison below decides")
    }
    let ok = run(false);
    env::set_current_dir(root)?;
    let paths = output(
        "git",
        &[
            "status",
            "--porcelain",
            "--untracked-files=all",
            "--",
            SHOTS,
        ],
    )
    .ok_or_else(|| error("cannot list changed pictures"))?;
    let mut count = 0;
    for path in paths
        .lines()
        .filter_map(|s| s.get(3..))
        .filter(|s| s.ends_with("-linux.png") && Path::new(s).is_file())
    {
        print_picture(path)?;
        count += 1;
    }
    let result = if ok {
        "ok, every screen matches its picture"
    } else {
        "FAILED, a screen differs from its picture"
    };
    println!("visual-pictures: {result} (mode {mode}, {count} new or changed picture(s) printed)");
    Ok(ok)
}

fn run() -> Result<bool> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let root = env::var_os("VISUAL_PICTURES_ROOT")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let mut rest = args.get(1..).unwrap_or_default().to_vec();
    if let [flag, file] = rest.as_mut_slice() {
        if flag == "--log" {
            *file = env::current_dir()?
                .join(&*file)
                .to_string_lossy()
                .into_owned();
        }
    }
    env::set_current_dir(root)?;
    match args.first().map(String::as_str) {
        Some("fetch") => fetch(&rest)?,
        Some("rows") => rows()?,
        Some("print") => {
            for path in rest {
                print_picture(&path)?
            }
        }
        Some("failures") => failures()?,
        Some("draw") => return draw(&rest),
        _ => return Err(error("expected draw, fetch, print, rows or failures")),
    }
    Ok(true)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("visual-pictures: {e}");
            ExitCode::FAILURE
        }
    }
}
