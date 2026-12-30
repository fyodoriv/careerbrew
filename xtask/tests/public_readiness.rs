//! scripts/public-readiness.sh: one planted defect per machine check fails its surface; a clean tree passes.
//!
//! Each test runs the real script in a tiny scratch repo. Every name, pattern, marker and secret here is
//! synthetic, and the proof files are built inside the scratch repo. A text that a check would count on the
//! real tree is joined at run time.
//!
//! The S11 tests need gitleaks. Without it they fail, so a runner without gitleaks cannot look green.
//! Set PUBLIC_READINESS_TESTS_ALLOW_NO_GITLEAKS=1 to skip them on purpose.

use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::{OsStr, OsString},
    fs,
    io::Write,
    os::unix::fs::{symlink, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        RwLock,
    },
    thread,
    time::Duration,
};

const ALLOW: &str = "config/public-readiness-allow.txt";
const EXCLUDE: &str = "config/public-release-exclude.txt";
const BINARIES: &str = "docs/proof/public-readiness-binaries.d/";
const BINARIES_BEFORE: &str = "docs/proof/public-readiness-binaries.tsv";
const SIGNATURES: &str = "docs/proof/public-readiness.md";
const SIGNATURES_HEADER: &str = "# Public readiness review signatures

One line per review surface: `<surface> <reviewer> <date> <findings-left> <tree-hash>`.
`scripts/public-readiness.sh --tree-hash` prints the hash. No other text may follow this header.

";
const REVIEW: [&str; 7] = ["S4", "S5", "S6", "S7", "S8", "S9", "S18"];
const JOURNAL: &str = "docs/journal/";
const GIVEN: &str = "Zedrick";
const FAMILY: &str = "Quillfeather";
const EMAIL: &str = "zq@quill.example";
const HANDLE: &str = "zedquill";
const ACCOUNT: &str = "qzaccount";
const SECRET_WORD: &str = "plumbago";
const CLEAN_SCAN: &str = "#!/bin/sh\necho 'privacy scan: 4 file(s), 0 finding(s)'\n";
const NO_MATCH: &str = "OSS_READINESS_INTERNAL_PATTERN=zzznothing\n";
const PASSING: &str = "#!/bin/sh\nexit 0\n";
const ZONE: &str = "Pacific/Auckland";
const CITY: &str = "Auckland";
const COUNTRY: &str = "New Zealand";
const PLUGIN: &str = "samplebrew-zorgcorp";
const LOCAL: &str = concat!("loc", "al");
const LOADER: &str = concat!("launch", "ctl");

fn owner() -> String {
    format!("{GIVEN} {FAMILY}")
}
/// A fake token in a shape that the default gitleaks rules know. It is joined, so no scanner reads it here.
fn fake_token() -> String {
    ["gh", "p_", "x7Kq2mVn9RtB4wLz8PcJ5hYd3FgS6aEu1NiO"].concat()
}
/// The name of the variable that marks the dotfiles pre-push hook.
fn hook_mark() -> String {
    ["OSS_READINESS_", "INTERNAL_PATTERN"].concat()
}
fn workspace() -> String {
    format!(
        "[workspace.metadata.careerbrew]\nname = \"samplebrew\"\nlicense = \"MIT\"\nauthors = [{{ name = \"{}\", email = \"{EMAIL}\" }}]\n",
        owner()
    )
}
/// Python's `str.title` for one word.
fn title(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().map(|c| c.to_ascii_uppercase());
    first
        .into_iter()
        .chain(letters.map(|c| c.to_ascii_lowercase()))
        .collect()
}
fn hex_sha256(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn project() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

/// A child must not inherit the write handle of a script that another thread writes (ETXTBSY).
static EXEC_FILES: RwLock<()> = RwLock::new(());

fn output(cmd: &mut Command) -> Output {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = {
        let _spawn = EXEC_FILES.read().unwrap_or_else(|e| e.into_inner());
        cmd.spawn().unwrap()
    };
    child.wait_with_output().unwrap()
}

fn chmod(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn put(path: &Path, content: &[u8], mode: Option<u32>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let _write = EXEC_FILES.write().unwrap_or_else(|e| e.into_inner());
    let mut file = fs::File::create(path).unwrap();
    file.write_all(content).unwrap();
    if let Some(mode) = mode {
        chmod(path, mode);
    }
}

/// The first executable of this name in the folders of a PATH value.
fn which(name: &str, path: &OsStr) -> Option<PathBuf> {
    env::split_paths(path)
        .map(|folder| folder.join(name))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}
fn which_here(name: &str) -> Option<PathBuf> {
    which(name, &env::var_os("PATH").unwrap())
}
fn prefixed(folder: &Path, path: &OsStr) -> OsString {
    env::join_paths(std::iter::once(folder.to_path_buf()).chain(env::split_paths(path))).unwrap()
}

/// Run each case on a few threads. A failed case prints its number.
fn each_case<T: Sync>(cases: &[T], check: impl Fn(&T) + Sync) {
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(case) = cases.get(at) else { break };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(case)));
                if let Err(failure) = result {
                    eprintln!("failed case number {at}");
                    std::panic::resume_unwind(failure);
                }
            });
        }
    });
}

struct Run {
    code: i32,
    got: BTreeMap<String, (String, u32)>,
    summary: String,
}
impl Run {
    fn at(&self, sid: &str) -> (&str, u32) {
        let (status, count) = &self.got[sid];
        (status, *count)
    }
    fn status(&self, sid: &str) -> &str {
        self.at(sid).0
    }
    fn all(&self, sids: &[&str], want: (&str, u32)) {
        for sid in sids {
            assert_eq!(self.at(sid), want, "{sid}: {}", self.summary);
        }
    }
}

fn text(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

struct Repo {
    root: PathBuf,
    tmp: PathBuf,
    env: BTreeMap<OsString, OsString>,
    planted: Vec<String>,
}

impl Repo {
    fn at(root: PathBuf, tmp: PathBuf) -> Repo {
        // Shell startup files can replace fixture tools before the child script runs.
        let vars: BTreeMap<OsString, OsString> = env::vars_os()
            .filter(|(key, _)| {
                let key = key.to_string_lossy();
                !["GIT_", "OSS_READINESS", "PUBLIC_READINESS"]
                    .iter()
                    .any(|p| key.starts_with(p))
                    && !["BASH_ENV", "ENV", "CAREERBREW_HOME"].contains(&key.as_ref())
            })
            .collect();
        let mut repo = Repo {
            root,
            tmp: tmp.clone(),
            env: vars,
            planted: vec![SECRET_WORD.into(), fake_token()],
        };
        repo.set("HOME", tmp.join("home"));
        repo.set("PUBLIC_READINESS_ACCOUNT", ACCOUNT);
        // Owner mode reads the machine. These keep it away from the real zone, push list and Cargo registry.
        repo.set("PUBLIC_READINESS_ZONE", ZONE);
        repo.set("DOTFILES_PUBLIC_PUSH_ALLOWLIST", tmp.join("no-push-list"));
        repo.set("CARGO_HOME", tmp.join("cargo"));
        repo
    }

    fn set(&mut self, key: &str, value: impl Into<OsString>) {
        self.env.insert(key.into(), value.into());
    }
    fn unset(&mut self, key: &str) {
        self.env.remove(&OsString::from(key));
    }
    fn var(&self, key: &str) -> OsString {
        self.env[&OsString::from(key)].clone()
    }

    fn command(&self, program: &str) -> Command {
        // Resolve on the fixture's PATH, as the child itself would.
        let found = which(program, &self.var("PATH")).unwrap_or_else(|| program.into());
        let mut cmd = Command::new(found);
        cmd.current_dir(&self.root).env_clear().envs(&self.env);
        cmd
    }

    fn write(&self, rel: &str, content: impl AsRef<[u8]>) {
        put(&self.root.join(rel), content.as_ref(), None);
    }
    fn script(&self, rel: &str, content: &str) {
        put(&self.root.join(rel), content.as_bytes(), Some(0o755));
    }
    fn read(&self, rel: &str) -> Vec<u8> {
        fs::read(self.root.join(rel)).unwrap()
    }
    fn remove(&self, rel: &str) {
        fs::remove_file(self.root.join(rel)).unwrap();
    }

    fn installed(&self, name: &str, licence: &str, version: &str) {
        let meta = self.tmp.join(format!(
            "cargo/registry/src/index-1/{name}-{version}/Cargo.toml"
        ));
        let body =
            format!("[package]\nname = {name:?}\nversion = {version:?}\nlicense = {licence:?}\n");
        put(&meta, body.as_bytes(), None);
    }

    fn allow(&self, lines: &[&str]) {
        let lines: String = lines.iter().map(|line| format!("{line}\n")).collect();
        self.write(ALLOW, format!("# comment\nCargo.toml\nREADME.md\n{lines}"));
        self.commit();
    }

    fn sha(&self, rel: &str) -> String {
        hex_sha256(&self.read(rel))
    }

    /// The whole inventory: one row file per (path, provenance, generator), with the hash of the file as it is now.
    fn inventory(&self, rows: &[(&str, &str, &str)]) {
        let _ = fs::remove_dir_all(self.root.join(BINARIES));
        for (path, word, generator) in rows {
            self.write(
                &format!("{BINARIES}{path}.tsv"),
                format!("{word}\t{}\t{generator}\n", self.sha(path)),
            );
        }
        self.commit();
    }

    /// What owner mode reads from the machine: the guards, the CLI and the time zone. All synthetic, outside the tree.
    fn owner_machine(&mut self) {
        let tools = self.tmp.join("dotfiles");
        put(
            &tools.join("bin/gh"),
            b"#!/bin/sh\n# gh_public_leak_guard\nexit 0\n",
            Some(0o755),
        );
        put(
            &tools.join("config/public-push-remotes.txt"),
            format!("# list\ngithub.com/{HANDLE}/samplebrew  # ours\n").as_bytes(),
            None,
        );
        let hooks = self.tmp.join("hooks");
        put(
            &hooks.join("pre-push"),
            format!("{PASSING}# {}\n", hook_mark()).as_bytes(),
            Some(0o755),
        );
        self.git(&["config", "core.hooksPath", hooks.to_str().unwrap()]);
        let path = prefixed(&tools.join("bin"), &self.var("PATH"));
        self.set("PATH", path);
        self.unset("DOTFILES_PUBLIC_PUSH_ALLOWLIST");
        self.cli(Some(&format!(
            "echo '{PLUGIN}   1.0   provides=work exec=False'\necho 'effective policy: {{}}'\n"
        )));
        for planted in [ZONE, CITY, COUNTRY, PLUGIN] {
            self.planted.push(planted.into());
        }
    }

    /// The checkout's own CLI, never tracked. None removes it.
    fn cli(&self, body: Option<&str>) {
        match body {
            None => self.remove("scripts/native.sh"),
            Some(body) => self.script("scripts/native.sh", &format!("#!/bin/sh\n{body}")),
        }
    }

    fn git_out(&self, args: &[&str]) -> String {
        let out = output(
            self.command("git")
                .args([
                    "-c",
                    "core.hooksPath=/dev/null",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.com",
                ])
                .args(args),
        );
        assert!(out.status.success(), "git {args:?}: {}", text(&out.stderr));
        text(&out.stdout)
    }
    fn git(&self, args: &[&str]) {
        self.git_out(args);
    }
    fn commit_as(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
    }
    fn commit(&self) {
        self.commit_as("fixture");
    }

    fn pattern_file(&mut self, content: &str) {
        let path = self.tmp.join("pattern.env");
        put(&path, content.as_bytes(), None);
        self.set("OSS_READINESS_ENV", path);
    }

    fn raw(&self, args: &[&str]) -> Output {
        let r = output(
            self.command("bash")
                .arg("scripts/public-readiness.sh")
                .args(args),
        );
        let both = (text(&r.stdout) + &text(&r.stderr)).to_lowercase();
        for planted in &self.planted {
            assert!(
                !both.contains(&planted.to_lowercase()),
                "the output holds planted text"
            );
        }
        r
    }
    fn stdout(&self, args: &[&str]) -> String {
        text(&self.raw(args).stdout)
    }
    /// A run that must end with status 2 and print nothing on standard output.
    fn refused(&self, args: &[&str]) {
        let r = self.raw(args);
        assert_eq!(r.status.code(), Some(2), "{args:?}");
        assert!(r.stdout.is_empty(), "{args:?}: {}", text(&r.stdout));
    }
    /// The one line of a surface.
    fn line(&self, sid: &str, args: &[&str]) -> String {
        let start = format!("{sid} ");
        self.stdout(args)
            .lines()
            .find(|line| line.starts_with(&start))
            .unwrap()
            .to_string()
    }

    /// Exit status, {surface: (status, count)}, and the summary line.
    fn run(&self, args: &[&str]) -> Run {
        let r = self.raw(args);
        let stdout = text(&r.stdout);
        let lines: Vec<_> = stdout.lines().collect();
        let both = format!("{stdout}{}", text(&r.stderr));
        let (summary, surfaces) = lines.split_last().unwrap_or_else(|| panic!("{both}"));
        let ids: Vec<_> = surfaces
            .iter()
            .map(|line| line.split_whitespace().next().unwrap().to_string())
            .collect();
        let want: Vec<_> = (1..=22).map(|n| format!("S{n}")).collect();
        assert_eq!(ids, want, "{both}");
        let got = surfaces
            .iter()
            .map(|line| {
                let cells: Vec<_> = line.split_whitespace().collect();
                (
                    cells[0].to_string(),
                    (cells[2].to_string(), cells[3].parse().unwrap()),
                )
            })
            .collect();
        Run {
            code: r.status.code().unwrap(),
            got,
            summary: summary.to_string(),
        }
    }
    fn public(&self) -> Run {
        self.run(&[])
    }
    fn release(&self) -> Run {
        self.run(&["--release"])
    }

    /// Write one entry per surface. An entry for the same surface is replaced, never added twice.
    fn sign_with(&self, surfaces: &[&str], extra: &str, findings: u32, hash: Option<&str>) {
        let hash = hash.map_or_else(
            || self.stdout(&["--tree-hash"]).trim().to_string(),
            str::to_string,
        );
        let old = text(&self.read(SIGNATURES));
        let surfaces = if surfaces.is_empty() {
            &REVIEW[..]
        } else {
            surfaces
        };
        let mut body = String::from(SIGNATURES_HEADER);
        for line in old[SIGNATURES_HEADER.len()..].lines() {
            if !surfaces.contains(&line.split(' ').next().unwrap()) {
                body += &format!("{line}\n");
            }
        }
        for sid in surfaces {
            body += &format!("{sid} judge-1 2026-11-10 {findings} {hash}\n");
        }
        body += extra;
        self.write(SIGNATURES, body);
        self.commit();
    }
    fn sign(&self) {
        self.sign_with(&[], "", 0, None);
    }
    fn review(&self, want: (&str, u32)) {
        self.release().all(&REVIEW, want);
    }
}

struct Fixture {
    repo: Repo,
    _tmp: tempfile::TempDir,
}
impl std::ops::Deref for Fixture {
    type Target = Repo;
    fn deref(&self) -> &Repo {
        &self.repo
    }
}
impl std::ops::DerefMut for Fixture {
    fn deref_mut(&mut self) -> &mut Repo {
        &mut self.repo
    }
}

/// A clean tree: owner identity only in allowlisted files, no binary, no old link, one journal file left out.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    // The script and git report real paths; macOS puts temporary folders behind a link.
    let tmp = dir.path().canonicalize().unwrap();
    let root = tmp.join("repo");
    fs::create_dir_all(root.join("scripts")).unwrap();
    let mut r = Repo::at(root, tmp);
    let wrapper = "scripts/public-readiness.sh";
    let source = fs::read(project().join(wrapper)).unwrap();
    put(&r.root.join(wrapper), &source, Some(0o755));
    r.set("PUBLIC_READINESS_BIN", env!("CARGO_BIN_EXE_release-tree"));
    r.script("scripts/leak-check.sh", CLEAN_SCAN);
    r.write("Cargo.toml", workspace());
    r.write(
        "README.md",
        format!(
            "Install from https://github.com/{HANDLE}/samplebrew. By {} <{EMAIL}>.\n",
            owner()
        ),
    );
    r.write(ALLOW, "# comment\nCargo.toml\nREADME.md\n");
    r.write(SIGNATURES, SIGNATURES_HEADER);
    r.write("src/app.py", "print('hello')\n");
    r.write("docs/journal/seed.md", "seed\n");
    r.write(EXCLUDE, "docs/journal/\n");
    r.write("LICENSE", "MIT License\n");
    r.write("Cargo.lock", dependency("samplelib", "1.0"));
    r.installed("samplelib", "MIT", "1.0");
    r.script("scripts/check-docs.sh", PASSING);
    r.git(&["init", "-q"]);
    put(
        &r.root.join(".git/info/exclude"),
        b"scripts/native.sh\n",
        None,
    );
    r.commit();
    let owner = owner();
    r.planted.extend(
        [owner.as_str(), GIVEN, FAMILY, EMAIL, HANDLE, ACCOUNT]
            .iter()
            .map(|s| s.to_string()),
    );
    Fixture { repo: r, _tmp: dir }
}

// Pictures and sounds.

fn chunk_with(kind: &[u8; 4], body: &[u8], check: Option<&[u8]>) -> Vec<u8> {
    let mut crc = crc32fast::Hasher::new();
    crc.update(kind);
    crc.update(body);
    let sum = crc.finalize().to_be_bytes();
    [
        &(body.len() as u32).to_be_bytes()[..],
        kind,
        body,
        check.unwrap_or(&sum),
    ]
    .concat()
}
fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    chunk_with(kind, body, None)
}
fn zlib(data: &[u8]) -> Vec<u8> {
    let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    out.write_all(data).unwrap();
    out.finish().unwrap()
}
fn ihdr(width: u32, height: u32, colour: u8, interlace: u8) -> Vec<u8> {
    let body = [
        &width.to_be_bytes()[..],
        &height.to_be_bytes(),
        &[8, colour, 0, 0, interlace],
    ]
    .concat();
    chunk(b"IHDR", &body)
}
/// A real picture of one grey pixel, with the given chunks before the pixel data.
struct Png {
    extra: Vec<Vec<u8>>,
    head: Vec<u8>,
    pixels: Vec<u8>,
    idat: Option<Vec<u8>>,
    end: Vec<u8>,
}
impl Png {
    fn new(extra: &[Vec<u8>]) -> Png {
        Png {
            extra: extra.to_vec(),
            head: ihdr(1, 1, 0, 0),
            pixels: vec![0, 0],
            idat: None,
            end: chunk(b"IEND", b""),
        }
    }
    fn head(mut self, head: Vec<u8>) -> Png {
        self.head = head;
        self
    }
    fn pixels(mut self, pixels: &[u8]) -> Png {
        self.pixels = pixels.to_vec();
        self
    }
    fn idat(mut self, idat: Vec<u8>) -> Png {
        self.idat = Some(idat);
        self
    }
    fn end(mut self, end: Vec<u8>) -> Png {
        self.end = end;
        self
    }
    fn bytes(self) -> Vec<u8> {
        let data = self
            .idat
            .unwrap_or_else(|| chunk(b"IDAT", &zlib(&self.pixels)));
        [
            b"\x89PNG\r\n\x1a\n".to_vec(),
            self.head,
            self.extra.concat(),
            data,
            self.end,
        ]
        .concat()
    }
}
fn png(extra: &[Vec<u8>]) -> Vec<u8> {
    Png::new(extra).bytes()
}

const NOTE: &[u8] = b"a note in a place for picture data";

fn hiding() -> Vec<(&'static str, Vec<u8>)> {
    let zeros = [0u8; 6];
    let stream = zlib(&[0, 0]);
    vec![
        (
            "end-with-bytes",
            Png::new(&[]).end(chunk(b"IEND", NOTE)).bytes(),
        ),
        (
            "wrong-checksum",
            Png::new(&[])
                .end(chunk_with(b"IEND", b"", Some(b"note")))
                .bytes(),
        ),
        ("long-colour-space", png(&[chunk(b"sRGB", NOTE)])),
        ("long-gamma", png(&[chunk(b"gAMA", NOTE)])),
        ("long-size", png(&[chunk(b"pHYs", NOTE)])),
        ("long-transparency", png(&[chunk(b"tRNS", NOTE)])),
        ("long-background", png(&[chunk(b"bKGD", NOTE)])),
        (
            "palette-in-grey-transparency",
            png(&[chunk(b"PLTE", &zeros), chunk(b"tRNS", &zeros[..3])]),
        ),
        ("odd-palette", png(&[chunk(b"PLTE", &NOTE[..4])])),
        (
            "bytes-after-the-pixels",
            Png::new(&[])
                .idat(chunk(b"IDAT", &[&stream[..], NOTE].concat()))
                .bytes(),
        ),
        (
            "more-pixels-than-the-header",
            Png::new(&[]).pixels(&[&[0, 0], NOTE].concat()).bytes(),
        ),
        (
            "fewer-pixels-than-the-header",
            Png::new(&[]).pixels(&[0]).bytes(),
        ),
        (
            "not-a-zlib-stream",
            Png::new(&[]).idat(chunk(b"IDAT", NOTE)).bytes(),
        ),
        ("no-pixels", Png::new(&[]).idat(Vec::new()).bytes()),
        ("two-headers", png(&[ihdr(1, 1, 0, 0)])),
        ("no-width", Png::new(&[]).head(ihdr(0, 1, 0, 0)).bytes()),
        (
            "header-of-another-size",
            Png::new(&[])
                .head(chunk(b"IHDR", &[&[0; 4][..], NOTE].concat()))
                .bytes(),
        ),
    ]
}

fn clean_pictures() -> Vec<(&'static str, Vec<u8>)> {
    let zeros = [0u8; 15];
    let stream = zlib(&[0, 0]);
    vec![
        (
            "palette",
            Png::new(&[
                chunk(b"PLTE", &zeros[..6]),
                chunk(b"tRNS", &zeros[..2]),
                chunk(b"bKGD", b"\0"),
            ])
            .head(ihdr(1, 1, 3, 0))
            .bytes(),
        ),
        (
            "colour",
            Png::new(&[chunk(b"tRNS", &zeros[..6]), chunk(b"sBIT", &zeros[..3])])
                .head(ihdr(2, 2, 2, 0))
                .pixels(&zeros[..14])
                .bytes(),
        ),
        (
            "interlaced",
            Png::new(&[]).head(ihdr(3, 3, 0, 1)).pixels(&zeros).bytes(),
        ),
        (
            "two-data-chunks",
            Png::new(&[])
                .idat([chunk(b"IDAT", &stream[..3]), chunk(b"IDAT", &stream[3..])].concat())
                .bytes(),
        ),
    ]
}

/// Inventory rows that call each named picture under web/ generated by web/shot.spec.ts.
fn generated(r: &Repo, names: &[&str]) {
    let paths: Vec<_> = names.iter().map(|n| format!("web/{n}.png")).collect();
    let rows: Vec<_> = paths
        .iter()
        .map(|p| (p.as_str(), "generated", "web/shot.spec.ts"))
        .collect();
    r.inventory(&rows);
}

#[test]
fn a_picture_with_any_chunk_outside_the_allowed_set_or_bytes_after_its_end_fails_s7() {
    let repo = fixture();
    repo.write("web/shot.spec.ts", "test()\n");
    let plain = png(&[]);
    let extra = [
        ("time", png(&[chunk(b"tIME", &[0; 7])])),
        ("profile", png(&[chunk(b"iCCP", b"name")])),
        ("private", png(&[chunk(b"prVt", b"hi")])),
        ("after-end", [&plain[..], b"a note after the end"].concat()),
        ("cut", plain[..plain.len() - 6].to_vec()),
    ];
    for (name, data) in &extra {
        repo.write(&format!("web/{name}.png"), data);
    }
    // Chunks that hold picture data only stay clean.
    repo.write(
        "web/clean.png",
        png(&[chunk(b"sRGB", b"\0"), chunk(b"pHYs", &[0; 9])]),
    );
    let mut names: Vec<_> = extra.iter().map(|(name, _)| *name).collect();
    names.push("clean");
    generated(&repo, &names);
    let r = repo.public();
    assert_eq!((r.code, r.at("S7")), (1, ("fail", extra.len() as u32)));
}

#[test]
fn a_picture_with_room_for_other_bytes_in_an_allowed_chunk_fails_s7() {
    let cases = hiding();
    assert_eq!(cases.len(), 17);
    each_case(&cases, |(name, data)| {
        let repo = fixture();
        repo.write("web/shot.spec.ts", "test()\n");
        repo.write("web/shot.png", data);
        repo.inventory(&[("web/shot.png", "generated", "web/shot.spec.ts")]);
        let r = repo.public();
        assert_eq!((r.code, r.at("S7")), (1, ("fail", 1)), "{name}");
        assert!(repo.stdout(&[]).contains("metadata=1"), "{name}");
    });
}

#[test]
fn pictures_of_each_colour_type_with_exact_chunks_are_clean_for_s7() {
    let repo = fixture();
    repo.write("web/shot.spec.ts", "test()\n");
    let clean = clean_pictures();
    for (name, data) in &clean {
        repo.write(&format!("web/{name}.png"), data);
    }
    let names: Vec<_> = clean.iter().map(|(name, _)| *name).collect();
    generated(&repo, &names);
    assert_eq!(repo.public().at("S7"), ("unsigned", 0));
}

fn wav(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut body = b"WAVE".to_vec();
    for (kind, data) in chunks {
        body.extend_from_slice(*kind);
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(data);
    }
    [
        b"RIFF".to_vec(),
        (body.len() as u32).to_le_bytes().to_vec(),
        body,
    ]
    .concat()
}

#[test]
fn a_sound_file_with_a_text_chunk_fails_s7_and_one_with_samples_only_is_clean() {
    let repo = fixture();
    let samples: [(&[u8; 4], &[u8]); 2] = [(b"fmt ", &[0; 16]), (b"data", &[0; 8])];
    let noted: [(&[u8; 4], &[u8]); 3] = [samples[0], samples[1], (b"LIST", b"INFOINAMname")];
    let cases = [
        (wav(&samples), ("unsigned", 0)),
        (wav(&noted), ("fail", 1)),
        ([wav(&samples), b"tail".to_vec()].concat(), ("fail", 1)),
    ];
    for (data, want) in cases {
        repo.write("tests/tone.wav", data);
        repo.inventory(&[("tests/tone.wav", "synthetic", "-")]);
        assert_eq!(repo.public().at("S7"), want);
    }
}

#[test]
fn a_media_file_without_a_nul_byte_is_a_binary_that_only_a_reviewed_provenance_clears() {
    let repo = fixture();
    let files: [(&str, &[u8]); 6] = [
        ("docs/photo.jpg", b"\xff\xd8\xff plain bytes"), // by name and by first bytes
        ("docs/renamed.txt", b"GIF89a plain bytes"),     // by first bytes only
        ("docs/paper.pdf", b"%PDF-1.4 plain bytes"),
        ("web/font.woff2", b"plain bytes"), // by name only
        ("docs/bundle.zip", b"PK\x03\x04plain bytes"),
        ("docs/anim.webp", b"RIFF\x04\x00\x00\x00WEBP"),
    ];
    for (path, data) in files {
        assert!(!data.contains(&0) || path.ends_with(".webp"));
        repo.write(path, data);
    }
    repo.write("web/make.ts", "draw()\n");
    repo.commit();
    let count = files.len() as u32;
    let r = repo.public();
    assert_eq!((r.code, r.at("S7")), (1, ("fail", count)));
    let listed: Vec<_> = repo
        .stdout(&["--list-binaries"])
        .lines()
        .map(|line| line.split('\t').next().unwrap().to_string())
        .collect();
    let sorted: BTreeSet<_> = files.iter().map(|(path, _)| path.to_string()).collect();
    assert_eq!(listed, sorted.into_iter().collect::<Vec<_>>());
    let rows = |word: &'static str, generator: &'static str| {
        files.map(|(path, _)| (path, word, generator))
    };
    // This script cannot read their metadata, so "generated" and "synthetic" prove nothing for them.
    repo.inventory(&rows("generated", "web/make.ts"));
    assert_eq!(repo.public().at("S7"), ("fail", count));
    repo.inventory(&rows("synthetic", "-"));
    assert_eq!(repo.public().at("S7"), ("fail", count));
    let mut reviewed = rows("own-recording", "-");
    for (n, row) in reviewed.iter_mut().enumerate() {
        if n % 2 == 1 {
            row.1 = "third-party-licensed";
        }
    }
    repo.inventory(&reviewed);
    assert_eq!(repo.public().at("S7"), ("unsigned", 0));
}

/// S11 tests need gitleaks. Its absence fails them unless the runner opts out by name.
fn gitleaks() -> bool {
    if which_here("gitleaks").is_some() {
        return true;
    }
    if env::var_os("PUBLIC_READINESS_TESTS_ALLOW_NO_GITLEAKS").is_some_and(|v| v == "1") {
        eprintln!("skipped: gitleaks is not installed and PUBLIC_READINESS_TESTS_ALLOW_NO_GITLEAKS=1 is set");
        return false;
    }
    panic!("gitleaks is not installed, so S11 is untested. Install it, or set PUBLIC_READINESS_TESTS_ALLOW_NO_GITLEAKS=1 to skip on purpose.");
}

#[test]
fn a_clean_tree_passes_in_public_mode_and_never_claims_an_owner_or_review_check() {
    if !gitleaks() {
        return;
    }
    let repo = fixture();
    let r = repo.public();
    assert_eq!(r.code, 0, "{}", r.summary);
    r.all(&["S3", "S10", "S11", "S13", "S21", "S22"], ("pass", 0));
    assert_eq!(r.at("S7"), ("unsigned", 0));
    for sid in ["S1", "S2", "S14", "S16", "S20"] {
        assert_eq!(r.status(sid), "owner-only", "{sid}");
    }
    for sid in ["S12", "S15", "S19"] {
        assert_eq!(r.status(sid), "release-day", "{sid}");
    }
    // The cheap self-checks can fail S17. Only the full first run passes it.
    for sid in ["S4", "S5", "S6", "S8", "S9", "S17", "S18"] {
        assert_eq!(r.status(sid), "unmeasured", "{sid}");
    }
    for part in ["mode=public", " pass=6 ", " unsigned=1 "] {
        assert!(r.summary.contains(part), "{part}: {}", r.summary);
    }
    // Public mode runs no owner check and reads no signature, so it never says "ready".
    assert!(r.summary.contains("result=no-failures") && !r.summary.contains("result=ready"));
}

#[test]
fn owner_identity_outside_the_allowlist_fails_s3() {
    let markers = [
        owner(),
        owner().to_uppercase(),
        GIVEN.to_string(),
        FAMILY.to_lowercase(),
        EMAIL.to_string(),
        format!("github.com/{HANDLE}/other"),
        format!("user {ACCOUNT} ran it"),
        ["/", "Users/someone/apps"].concat(),
        ["/", "home/someone/apps"].concat(),
    ];
    each_case(&markers, |marker| {
        let repo = fixture();
        repo.write("tests/fixture.txt", format!("written by {marker}\n"));
        repo.commit();
        let r = repo.public();
        assert_eq!((r.code, r.at("S3")), (1, ("fail", 1)));
    });
}

#[test]
fn s3_matches_whole_words_and_file_names_and_skips_the_allowlist() {
    let repo = fixture();
    repo.write(
        "tests/fixture.txt",
        format!("{GIVEN}son and {FAMILY}s and x{ACCOUNT} are other words\n"),
    );
    repo.write(
        "README.md",
        format!(
            "By {}, also known as {ACCOUNT}. See github.com/{HANDLE}/samplebrew.\n",
            owner()
        ),
    );
    repo.commit();
    assert_eq!(repo.public().at("S3"), ("pass", 0));
    repo.write(
        &format!("docs/{}_notes.md", GIVEN.to_lowercase()),
        "clean\n",
    );
    repo.commit();
    assert_eq!(repo.public().at("S3"), ("fail", 1));
}

#[test]
fn a_tree_with_no_author_fails_s3_instead_of_passing_empty() {
    let repo = fixture();
    repo.write(
        "Cargo.toml",
        "[workspace.metadata.careerbrew]\nname = \"samplebrew\"\n",
    );
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S3")), (1, ("fail", 0)));
}

#[test]
fn a_link_to_an_old_pull_request_or_issue_fails_s13() {
    let repo = fixture();
    repo.write(
        "docs/a.md",
        "see https://github.com/acme/samplebrew/pull/12\n",
    );
    repo.write("docs/b.md", "see samplebrew/issues/7\n");
    repo.write("docs/c.md", "see samplebrew/pull/ and otherbrew/pull/3\n");
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S13")), (1, ("fail", 2)));
}

#[test]
fn a_tree_with_no_project_name_is_an_error_for_s13_in_both_modes() {
    let repo = fixture();
    repo.write(
        "Cargo.toml",
        format!(
            "[workspace.metadata.careerbrew]\nauthors = [{{ name = \"{}\", email = \"{EMAIL}\" }}]\n",
            owner()
        ),
    );
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S13")), (1, ("error", 0)));
    assert!(r.summary.contains("result=not-ready"));
    assert_eq!(repo.release().at("S13"), ("error", 0));
}

#[test]
fn an_unlisted_binary_fails_s7_and_only_a_known_provenance_with_its_hash_clears_it() {
    let repo = fixture();
    repo.write("web/shot.png", png(&[]));
    repo.write("web/shot.spec.ts", "test()\n");
    repo.write("web/other.bin", b"\0\x01\x02");
    repo.write("web/voice.wav", b"RIFF\0\0");
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S7")), (1, ("fail", 3)));
    let listed: Vec<_> = repo
        .stdout(&["--list-binaries"])
        .lines()
        .map(str::to_string)
        .collect();
    let want = ["web/other.bin", "web/shot.png", "web/voice.wav"]
        .map(|path| format!("{path}\t{}", repo.sha(path)));
    assert_eq!(listed, want);
    let shot = ("web/shot.png", "generated", "web/shot.spec.ts");
    repo.inventory(&[
        shot,
        ("web/other.bin", "", "-"),
        ("web/voice.wav", "someone said it is fine", "-"),
    ]);
    assert_eq!(repo.public().at("S7"), ("fail", 2));
    // A file that is listed but not cleared still counts.
    repo.inventory(&[
        shot,
        ("web/other.bin", "third-party-licensed", "-"),
        ("web/voice.wav", "pending", "-"),
    ]);
    assert_eq!(repo.public().at("S7"), ("fail", 1));
    repo.inventory(&[
        shot,
        ("web/other.bin", "third-party-licensed", "-"),
        ("web/voice.wav", "own-recording", "-"),
    ]);
    assert_eq!(repo.public().at("S7"), ("unsigned", 0));
}

fn utf16(text: &str, mark: bool) -> Vec<u8> {
    mark.then_some(0xfeffu16)
        .into_iter()
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}
fn utf32(text: &str) -> Vec<u8> {
    std::iter::once(0xfeffu32)
        .chain(text.chars().map(u32::from))
        .flat_map(u32::to_le_bytes)
        .collect()
}

#[test]
fn a_binary_of_a_format_that_the_script_cannot_read_fails_s7_until_a_person_reviews_it() {
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("docs/.DS_Store", b"\0\0\0\x01Bud1\0\0\x10\0".to_vec()),
        (
            "data/cache.db",
            [&b"SQLite format 3\0"[..], &[0; 20]].concat(),
        ),
        ("docs/blob", b"\0\x01\x02\x03".to_vec()),
        ("docs/icon.icns", [&b"icns\0\0\0\x10"[..], &[0; 8]].concat()),
        // A film under another name.
        (
            "docs/clip.dat",
            [&b"\0\0\0\x18ftypmp42"[..], &[0; 12]].concat(),
        ),
        ("docs/scan.dat", [&b"II*\0"[..], &[0; 8]].concat()),
        // A tar file without an extension.
        (
            "docs/archive",
            [&b"notes.txt"[..], &[0; 248], b"ustar\0"].concat(),
        ),
        ("docs/state.pkl", b"\x80\x04\x95\x05\0\0\0\0\0\0\0".to_vec()),
        ("docs/notes16.txt", utf16("plain words", true)),
        ("docs/notes16le.txt", utf16("plain words", false)),
        ("docs/notes32.txt", utf32("plain words")),
        // No NUL byte in the first 8000 bytes: the whole content decides.
        (
            "docs/cjk.txt",
            utf16(&("\u{4e2d}".repeat(4100) + "plain words"), false),
        ),
        (
            "docs/late.txt",
            [vec![b'a'; 8001], utf16("plain words", false)].concat(),
        ),
    ];
    assert_eq!(cases.len(), 13);
    each_case(&cases, |(path, data)| {
        let repo = fixture();
        repo.write(path, data);
        repo.write("web/make.ts", "draw()\n");
        repo.commit();
        let listed = repo.stdout(&["--list-binaries"]);
        assert_eq!(listed.split('\t').next(), Some(*path));
        for row in [
            (*path, "synthetic", "-"),
            (*path, "generated", "web/make.ts"),
        ] {
            repo.inventory(&[row]);
            let r = repo.public();
            assert_eq!((r.code, r.at("S7")), (1, ("fail", 1)), "{path}");
            assert!(repo.stdout(&[]).contains("unverified=1"), "{path}");
        }
        repo.inventory(&[(*path, "own-recording", "-")]);
        assert_eq!(repo.public().at("S7"), ("unsigned", 0), "{path}");
    });
}

#[test]
fn text_in_utf_16_cannot_hide_an_identifier_because_s7_counts_the_file() {
    let mut repo = fixture();
    let content = format!("ssh zed-macbook-pro.{LOCAL} as {}\n", owner());
    repo.planted.push(content.clone());
    repo.write("docs/notes.txt", utf16(&content, true));
    repo.inventory(&[("docs/notes.txt", "synthetic", "-")]);
    let r = repo.public();
    assert_eq!((r.code, r.at("S7")), (1, ("fail", 1)));
}

#[test]
fn a_binary_whose_content_changed_after_its_inventory_row_fails_s7() {
    let repo = fixture();
    let row = [("web/shot.png", "generated", "web/shot.spec.ts")];
    repo.write("web/shot.png", png(&[]));
    repo.write("web/shot.spec.ts", "test()\n");
    repo.inventory(&row);
    assert_eq!(repo.public().at("S7"), ("unsigned", 0));
    // The picture was drawn again.
    repo.write("web/shot.png", Png::new(&[]).pixels(&[0, 1]).bytes());
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S7")), (1, ("fail", 1)));
    repo.inventory(&row);
    assert_eq!(repo.public().at("S7"), ("unsigned", 0));
}

#[test]
fn an_inventory_row_that_proves_nothing_fails_s7() {
    const GOOD: &str = "generated\t{sha}\tweb/shot.spec.ts\n";
    let shot = "web/shot.png";
    let cases: Vec<Vec<(&str, String)>> = vec![
        // The generator is not in the tree.
        vec![(shot, "generated\t{sha}\tweb/gone.spec.ts\n".into())],
        vec![(shot, "generated\t{sha}\t-\n".into())],
        // Only a generated row names a generator.
        vec![(shot, "synthetic\t{sha}\tsomeone said so\n".into())],
        // A row without a generator.
        vec![(shot, "generated\t{sha}\n".into())],
        // A row of the single file of before: the path comes first.
        vec![(shot, format!("web/shot.png\t{GOOD}"))],
        // A row that does not end its line.
        vec![(shot, GOOD.trim_end_matches('\n').into())],
        // Two rows for one file.
        vec![(shot, format!("{GOOD}synthetic\t{{sha}}\t-\n"))],
        // A row for no file.
        vec![(shot, GOOD.into()), ("web/gone.png", GOOD.into())],
    ];
    each_case(&cases, |rows| {
        let repo = fixture();
        repo.write(shot, png(&[]));
        repo.write("web/shot.spec.ts", "test()\n");
        for (path, row) in rows {
            repo.write(
                &format!("{BINARIES}{path}.tsv"),
                row.replace("{sha}", &hex_sha256(&png(&[]))),
            );
        }
        repo.commit();
        let r = repo.public();
        assert_eq!((r.code, r.status("S7")), (1, "fail"), "{rows:?}");
        assert!(r.at("S7").1 >= 1, "{rows:?}");
    });
}

/// #934: one row file per binary, so the rows of two files share no line of any file.
#[test]
fn two_branches_that_add_different_binaries_change_different_inventory_files() {
    let repo = fixture();
    for name in ["one", "two"] {
        repo.write(&format!("web/{name}.png"), png(&[]));
    }
    repo.write("web/shot.spec.ts", "test()\n");
    generated(&repo, &["one", "two"]);
    assert_eq!(repo.public().at("S7"), ("unsigned", 0));
    let entries = |folder: PathBuf| -> BTreeSet<String> {
        fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    };
    let inventory = repo.root.join(BINARIES);
    assert_eq!(entries(inventory.clone()), ["web".to_string()].into());
    assert_eq!(
        entries(inventory.join("web")),
        ["one.png.tsv", "two.png.tsv"].map(String::from).into()
    );
}

#[test]
fn the_single_inventory_file_of_before_and_a_picture_with_a_text_chunk_fail_s7() {
    let repo = fixture();
    repo.write(BINARIES_BEFORE, "path\tprovenance\tsha256\tgenerator\n");
    repo.commit();
    assert_eq!(repo.public().at("S7"), ("fail", 1));
    repo.remove(BINARIES_BEFORE);
    repo.write("web/shot.png", png(&[chunk(b"tEXt", b"note")]));
    repo.write("web/shot.spec.ts", "test()\n");
    repo.inventory(&[("web/shot.png", "generated", "web/shot.spec.ts")]);
    assert_eq!(repo.public().at("S7"), ("fail", 1));
}

/// The run fails S11 with at least one finding.
fn secret_found(repo: &Repo) {
    let r = repo.public();
    assert_eq!((r.code, r.status("S11")), (1, "fail"));
    assert!(r.at("S11").1 >= 1);
}

#[test]
fn a_planted_secret_fails_s11() {
    if !gitleaks() {
        return;
    }
    let repo = fixture();
    repo.write("config/settings.txt", format!("token = {}\n", fake_token()));
    repo.commit();
    secret_found(&repo);
}

#[test]
fn an_allow_comment_does_not_hide_a_secret_from_s11() {
    if !gitleaks() {
        return;
    }
    let repo = fixture();
    repo.write(
        "config/settings.txt",
        format!("token = {} # gitleaks:allow\n", fake_token()),
    );
    repo.commit();
    secret_found(&repo);
}

#[test]
fn the_callers_gitleaks_settings_do_not_hide_a_secret_from_s11() {
    if !gitleaks() {
        return;
    }
    let mut repo = fixture();
    let allow_all = repo.tmp.join("allow-all.toml");
    let config = "[extend]\nuseDefault = true\n[allowlist]\npaths = ['.*']\n";
    put(&allow_all, config.as_bytes(), None);
    repo.set("GITLEAKS_CONFIG", allow_all);
    repo.set("GITLEAKS_CONFIG_TOML", config);
    repo.write("config/settings.txt", format!("token = {}\n", fake_token()));
    repo.commit();
    secret_found(&repo);
}

#[test]
fn an_untracked_export_ignore_rule_does_not_hide_a_secret_from_s11() {
    if !gitleaks() {
        return;
    }
    let repo = fixture();
    repo.write("config/settings.txt", format!("token = {}\n", fake_token()));
    repo.write(".gitattributes", "docs/** export-ignore\n");
    repo.commit();
    repo.write(
        ".git/info/attributes",
        "config/settings.txt export-ignore\nconfig export-ignore\n",
    );
    secret_found(&repo);
}

#[test]
fn an_owner_marker_that_cannot_be_checked_is_an_error_for_s3() {
    let short = format!(
        "[workspace.metadata.careerbrew]\nname = \"samplebrew\"\nauthors = [{{ name = \"Al {FAMILY}\", email = \"{EMAIL}\" }}]\n"
    );
    let unlinked = format!("By {}. No project link here.\n", owner());
    for (path, content) in [("Cargo.toml", short), ("README.md", unlinked)] {
        let repo = fixture();
        repo.write(path, content);
        repo.commit();
        let r = repo.public();
        assert_eq!((r.code, r.at("S3")), (1, ("error", 0)), "{path}");
        assert!(r.summary.contains("result=not-ready"), "{path}");
    }
}

#[test]
fn an_owner_name_with_other_letters_fails_s3_in_any_letter_case() {
    let mut repo = fixture();
    let family = "\u{c5}ngstra\u{df}e";
    repo.planted.push(family.into());
    repo.write("Cargo.toml", workspace().replace(FAMILY, family));
    repo.write(
        "docs/a.md",
        format!("written by {}\n", family.to_uppercase()),
    );
    repo.write(
        "docs/b.md",
        format!("written by {}\n", family.to_lowercase()),
    );
    repo.write(&format!("docs/{}/c.md", family.to_uppercase()), "clean\n");
    // Another word.
    repo.write(
        "docs/d.md",
        format!("the {}n list\n", family.to_lowercase()),
    );
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S3")), (1, ("fail", 3)));
}

#[test]
fn a_short_account_name_is_an_error_for_s3() {
    let mut repo = fixture();
    repo.set("PUBLIC_READINESS_ACCOUNT", "qz");
    assert_eq!(repo.public().at("S3"), ("error", 0));
}

fn system_path() -> OsString {
    "/usr/bin:/bin".into()
}
fn bare_tools(repo: &mut Repo) -> PathBuf {
    let tools = repo.tmp.join("tools");
    fs::create_dir(&tools).unwrap();
    repo.set("PATH", prefixed(&tools, &system_path()));
    tools
}

#[test]
fn a_missing_gitleaks_is_an_error_that_blocks_both_modes() {
    if which("gitleaks", &system_path()).is_some() {
        if env::var_os("PUBLIC_READINESS_TESTS_ALLOW_SYSTEM_GITLEAKS").is_some_and(|v| v == "1") {
            eprintln!("skipped: gitleaks is in a system folder and PUBLIC_READINESS_TESTS_ALLOW_SYSTEM_GITLEAKS=1 is set");
            return;
        }
        panic!("gitleaks is in a system folder, so no PATH here lacks it and the missing-gitleaks case is untested. Set PUBLIC_READINESS_TESTS_ALLOW_SYSTEM_GITLEAKS=1 to skip on purpose.");
    }
    let mut repo = fixture();
    bare_tools(&mut repo);
    repo.pattern_file(NO_MATCH);
    for mode in [&[][..], &["--release"]] {
        let r = repo.run(mode);
        assert_eq!((r.code, r.at("S11")), (1, ("error", 0)));
        assert!(r.summary.contains("result=not-ready"));
    }
}

#[test]
fn a_file_that_could_hide_content_from_the_secret_scan_is_an_error() {
    for (path, content) in [
        (".gitleaks.toml", "[allowlist]\n"),
        ("docs/.gitleaksignore", "x\n"),
    ] {
        let repo = fixture();
        repo.write(path, content);
        repo.commit();
        let r = repo.public();
        assert_eq!((r.code, r.at("S11")), (1, ("error", 1)), "{path}");
    }
}

#[test]
fn the_script_reads_the_ref_not_the_working_tree() {
    let repo = fixture();
    repo.write("tests/fixture.txt", format!("written by {}\n", owner()));
    assert_eq!(repo.public().at("S3"), ("pass", 0));
    repo.commit();
    assert_eq!(repo.run(&["--tree", "HEAD~1"]).at("S3"), ("pass", 0));
    assert_eq!(repo.run(&["--tree", "HEAD"]).at("S3"), ("fail", 1));
}

#[test]
fn a_ref_that_is_not_a_commit_is_a_usage_error() {
    for name in ["--output=x", "no-such-ref", "HEAD:README.md"] {
        let repo = fixture();
        repo.refused(&[&format!("--tree={name}")]);
        assert!(!repo.root.join("x").exists());
    }
}

#[test]
fn release_mode_counts_private_pattern_hits_in_text_and_file_names() {
    let mut repo = fixture();
    repo.pattern_file(&format!(
        "export OSS_READINESS_INTERNAL_PATTERN='{SECRET_WORD}|zzznothing'\n"
    ));
    let r = repo.release();
    assert_eq!((r.code, r.at("S1")), (1, ("pass", 0)));
    repo.write(
        "docs/notes.md",
        format!(
            "one {} line\nclean line\nanother {SECRET_WORD}\n",
            SECRET_WORD.to_uppercase()
        ),
    );
    repo.write(&format!("docs/{SECRET_WORD}.md"), "clean\n");
    repo.commit();
    let r = repo.release();
    assert_eq!((r.code, r.at("S1")), (1, ("fail", 3)));
    assert_eq!(repo.public().at("S1"), ("owner-only", 0));
}

#[test]
fn release_mode_counts_a_private_pattern_hit_in_the_commit_message() {
    let mut repo = fixture();
    repo.pattern_file(&format!("OSS_READINESS_INTERNAL_PATTERN='{SECRET_WORD}'\n"));
    repo.commit_as(&format!("chore: a note about {SECRET_WORD}"));
    assert_eq!(repo.release().at("S1"), ("fail", 1));
}

#[test]
fn an_invalid_private_pattern_is_an_error() {
    let mut repo = fixture();
    repo.pattern_file("OSS_READINESS_INTERNAL_PATTERN='(unclosed'\n");
    let r = repo.release();
    assert_eq!((r.code, r.at("S1")), (1, ("error", 0)));
    assert!(r.summary.contains("result=not-ready"));
}

#[test]
fn release_mode_fails_s1_when_the_pattern_file_is_missing_or_empty() {
    for content in [
        None,
        Some(""),
        Some("OSS_READINESS_INTERNAL_PATTERN=''\n"),
        Some("OTHER=1\n"),
        Some("exit 3\n"),
    ] {
        let mut repo = fixture();
        match content {
            None => {
                let absent = repo.tmp.join("absent.env");
                repo.set("OSS_READINESS_ENV", absent);
            }
            Some(content) => repo.pattern_file(content),
        }
        // A value from the caller's shell must not stand in for the file.
        repo.set("OSS_READINESS_INTERNAL_PATTERN", SECRET_WORD);
        let r = repo.release();
        assert_eq!((r.code, r.at("S1")), (1, ("fail", 0)), "{content:?}");
    }
}

#[test]
fn the_private_pattern_never_reaches_a_child_process_or_a_trace() {
    let mut repo = fixture();
    let seen = repo.tmp.join("seen-by-child");
    let probe = format!(
        "[ -z \"${{PUBLIC_READINESS_PATTERN:-}}${{OSS_READINESS_INTERNAL_PATTERN:-}}${{EXTRA_FROM_FILE:-}}\" ] || echo leaked > \"{}\"\n",
        seen.display()
    );
    repo.script("scripts/leak-check.sh", &format!("{CLEAN_SCAN}{probe}"));
    repo.commit();
    repo.pattern_file(&format!(
        "export OSS_READINESS_INTERNAL_PATTERN='{SECRET_WORD}'\nexport EXTRA_FROM_FILE=1\n"
    ));
    repo.set("OSS_READINESS_INTERNAL_PATTERN", SECRET_WORD);
    repo.set("SHELLOPTS", "xtrace"); // a caller that traces every bash script
    let r = repo.release();
    assert_eq!((r.at("S1"), r.at("S2")), (("pass", 0), ("pass", 0)));
    assert!(!seen.exists());
}

#[test]
fn release_mode_uses_the_privacy_scan_status_and_count_and_rejects_an_empty_scan() {
    let mut repo = fixture();
    repo.pattern_file(NO_MATCH);
    assert_eq!(repo.release().at("S2"), ("pass", 0));
    let found = format!("#!/bin/sh\necho 'LEAK  a.md:1: {SECRET_WORD}'\necho 'privacy scan: 4 file(s), 2 finding(s)'\nexit 1\n");
    let cases = [
        (found, ("fail", 2)),
        (format!("{CLEAN_SCAN}exit 1\n"), ("fail", 0)),
        (
            "#!/bin/sh\necho 'privacy scan: 0 file(s), 0 finding(s)'\n".to_string(),
            ("fail", 0),
        ),
        (PASSING.to_string(), ("error", 0)),
    ];
    for (scan, want) in cases {
        repo.script("scripts/leak-check.sh", &scan);
        repo.commit();
        assert_eq!(repo.release().at("S2"), want);
    }
}

#[test]
fn the_privacy_scan_is_trusted_only_when_checkout_and_index_equal_the_ref() {
    let mut repo = fixture();
    repo.pattern_file(NO_MATCH);
    let scan = "scripts/leak-check.sh";
    repo.script(scan, &format!("{CLEAN_SCAN}# edited after the commit\n"));
    let r = repo.release();
    assert_eq!((r.code, r.at("S2")), (1, ("unmeasured", 0)));
    repo.git(&["add", scan]);
    repo.script(scan, CLEAN_SCAN); // the checkout equals the ref again; only the index differs
    assert_eq!(repo.release().at("S2"), ("unmeasured", 0));
    repo.git(&["reset", "-q"]);
    assert_eq!(repo.release().at("S2"), ("pass", 0));
}

#[test]
fn review_surfaces_need_a_signature_for_this_tree_with_no_findings_left() {
    let mut repo = fixture();
    repo.pattern_file(NO_MATCH);
    let r = repo.release();
    assert_eq!(r.code, 1);
    r.all(&REVIEW, ("fail", 1));
    repo.sign();
    let r = repo.release();
    r.all(&REVIEW, ("pass", 0));
    r.all(&["S1", "S2"], ("pass", 0));
    // This machine has no guard, no CLI and no first run yet, so owner mode is not ready.
    assert_eq!(r.code, 1);
    assert!(["fail", "error"].contains(&r.status("S14")));
    assert_eq!(r.status("S16"), "error");
    assert_eq!(r.status("S17"), "unmeasured");
    assert!(r.summary.contains("result=not-ready"));
    // Public mode never reads a signature: S7 stays unsigned there.
    assert_eq!(repo.public().at("S7"), ("unsigned", 0));
}

#[test]
fn a_signed_s7_still_fails_while_a_binary_has_no_provenance() {
    let mut repo = fixture();
    repo.pattern_file(NO_MATCH);
    repo.write("web/shot.png", png(&[]));
    repo.commit();
    repo.sign();
    let r = repo.release();
    assert_eq!((r.at("S7"), r.at("S4")), (("fail", 1), ("pass", 0)));
}

#[test]
fn a_new_signature_replaces_the_entry_for_its_surface() {
    let mut repo = fixture();
    repo.pattern_file(NO_MATCH);
    repo.sign();
    repo.sign_with(&["S4"], "", 2, None);
    let signed = text(&repo.read(SIGNATURES));
    let mut lines: Vec<_> = signed[SIGNATURES_HEADER.len()..]
        .lines()
        .map(|line| line.split(' ').next().unwrap())
        .collect();
    lines.sort_unstable();
    let mut review = REVIEW;
    review.sort_unstable();
    assert_eq!(lines, review);
    let r = repo.release();
    assert_eq!((r.at("S4"), r.at("S5")), (("fail", 2), ("pass", 0)));
    repo.sign_with(&["S4"], "", 0, None);
    repo.review(("pass", 0));
}

#[test]
fn a_signature_does_not_change_the_hash_it_signs_but_any_other_change_does() {
    let mut repo = fixture();
    repo.pattern_file(NO_MATCH);
    repo.sign();
    repo.sign();
    repo.review(("pass", 0));
    repo.write("src/app.py", "print('changed after the review')\n");
    repo.commit();
    repo.review(("fail", 1));
}

#[test]
fn a_signature_with_another_hash_or_with_findings_left_fails() {
    let mut repo = fixture();
    repo.pattern_file(NO_MATCH);
    repo.sign_with(&[], "", 0, Some(&"0".repeat(64)));
    repo.review(("fail", 1));
    repo.sign_with(&[], "", 3, None);
    repo.review(("fail", 3));
}

#[test]
fn any_other_text_or_a_second_entry_in_the_signature_file_fails_every_review_surface() {
    let zeros = "0".repeat(64);
    let extras = [
        format!("S4 found a note about {SECRET_WORD}\n"),
        "\n".to_string(),
        format!("S4 {} 2026-11-10 0 {zeros}\n", owner()),
        format!("S3 judge-1 2026-11-10 0 {zeros}\n"),
        format!("S4 judge-2 2026-13-40 0 {zeros}\n"),
        "trailing".to_string(),
    ];
    each_case(&extras, |extra| {
        let mut repo = fixture();
        repo.pattern_file(NO_MATCH);
        repo.sign_with(&[], extra, 0, None);
        repo.review(("fail", 1));
    });
}

fn exclude(repo: &Repo, lines: &[&str]) {
    let lines: String = lines.iter().map(|line| format!("{line}\n")).collect();
    repo.write(
        EXCLUDE,
        format!("# reason\n  # a comment after spaces\n{lines}"),
    );
    repo.commit();
}

#[test]
fn a_hit_inside_an_excluded_folder_does_not_count_and_the_same_hit_outside_does() {
    if !gitleaks() {
        return;
    }
    let mut repo = fixture();
    repo.pattern_file(&format!("OSS_READINESS_INTERNAL_PATTERN='{SECRET_WORD}'\n"));
    let defect = format!(
        "by {}, see samplebrew/pull/12, token = {}, {SECRET_WORD}\n",
        owner(),
        fake_token()
    );
    repo.write(&format!("{JOURNAL}old.md"), &defect);
    repo.write(&format!("{JOURNAL}shot.png"), b"\x89PNG\0");
    exclude(&repo, &[JOURNAL]);
    let r = repo.public();
    assert_eq!(r.code, 0);
    r.all(&["S3", "S11", "S13"], ("pass", 0));
    assert_eq!(r.at("S7"), ("unsigned", 0));
    assert!(r.summary.contains(" excluded=3 "), "{}", r.summary);
    assert_eq!(repo.release().at("S1"), ("pass", 0));
    repo.write("docs/kept.md", &defect);
    repo.write("docs/shot.png", b"\x89PNG\0");
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S3")), (1, ("fail", 1)));
    assert_eq!(r.status("S11"), "fail");
    assert_eq!((r.at("S13"), r.at("S7")), (("fail", 1), ("fail", 1)));
    assert!(r.summary.contains(" excluded=3 "), "{}", r.summary);
    assert_eq!(repo.release().at("S1"), ("fail", 1));
}

#[test]
fn an_excluded_file_name_does_not_count_for_s1_or_s3() {
    let mut repo = fixture();
    repo.pattern_file(&format!("OSS_READINESS_INTERNAL_PATTERN='{SECRET_WORD}'\n"));
    repo.write(
        &format!("{JOURNAL}{SECRET_WORD}-{}.md", GIVEN.to_lowercase()),
        "clean\n",
    );
    exclude(&repo, &[JOURNAL]);
    repo.release().all(&["S1", "S3"], ("pass", 0));
}

#[test]
fn a_folder_line_needs_its_slash_and_a_keep_line_puts_one_file_back() {
    let repo = fixture();
    let by = format!("by {}\n", owner());
    repo.write(&format!("{JOURNAL}old.md"), &by);
    repo.write(&format!("{JOURNAL}data.csv"), &by);
    repo.write("docs/journal-notes.md", &by);
    exclude(&repo, &[JOURNAL, &format!("!{JOURNAL}data.csv")]);
    let r = repo.public();
    // The folder line leaves out old.md only: data.csv is kept, and journal-notes.md is another path.
    assert_eq!((r.code, r.at("S3")), (1, ("fail", 2)));
    assert!(r.summary.contains(" excluded=2 "), "{}", r.summary);
}

#[test]
fn a_stale_line_in_the_exclusion_list_is_an_error_that_blocks_both_modes() {
    for stale in ["docs/gone/", "docs/journal", "!docs/gone.md", "!src/app.py"] {
        let mut repo = fixture();
        repo.pattern_file(NO_MATCH);
        repo.write(&format!("{JOURNAL}old.md"), "clean\n");
        exclude(&repo, &[JOURNAL, stale]);
        for mode in [&[][..], &["--release"]] {
            let r = repo.run(mode);
            assert_eq!(r.code, 1, "{stale}");
            assert!(r.summary.contains("result=not-ready"), "{stale}");
            r.all(&["S3", "S7", "S11", "S13"], ("error", 1));
        }
        assert_eq!(repo.public().at("S1"), ("owner-only", 0), "{stale}");
        assert_eq!(repo.release().at("S1"), ("error", 1), "{stale}");
        let out = repo.tmp.join("out");
        repo.refused(&["--tree-hash"]);
        repo.refused(&["--release-tree-id"]);
        repo.refused(&["--write-release-tree", out.to_str().unwrap()]);
        assert!(!out.exists(), "{stale}");
    }
}

#[test]
fn the_tree_hash_covers_the_release_tree_only() {
    let repo = fixture();
    repo.write(&format!("{JOURNAL}old.md"), "one\n");
    exclude(&repo, &[JOURNAL]);
    let before = repo.stdout(&["--tree-hash"]);
    repo.write(&format!("{JOURNAL}old.md"), "two\n");
    repo.write(&format!("{JOURNAL}new.md"), "three\n");
    repo.commit();
    assert_eq!(repo.stdout(&["--tree-hash"]), before);
    repo.write("src/app.py", "print('changed')\n");
    repo.commit();
    assert_ne!(repo.stdout(&["--tree-hash"]), before);
}

fn executable(path: &Path) -> bool {
    fs::metadata(path).unwrap().permissions().mode() & 0o111 != 0
}

/// A written release tree as its own repository, with no commit yet.
fn released_copy(repo: &Repo, out: &Path) -> Repo {
    let mut released = Repo::at(out.to_path_buf(), repo.tmp.clone());
    released.set("PUBLIC_READINESS_BIN", repo.var("PUBLIC_READINESS_BIN"));
    released.git(&["init", "-q"]);
    released
}

fn write_tree(repo: &Repo) -> (PathBuf, Output) {
    let out = repo.tmp.join("out");
    let r = repo.raw(&["--write-release-tree", out.to_str().unwrap()]);
    (out, r)
}

#[test]
fn export_accepts_an_alias_outside_the_checkout_and_refuses_one_inside_it() {
    let repo = fixture();
    let alias = repo.tmp.join("alias");
    symlink(&repo.tmp, &alias).unwrap();
    let out = alias.join("release");
    assert!(repo
        .raw(&["--write-release-tree", out.to_str().unwrap()])
        .status
        .success());
    assert!(repo.tmp.join("release").join(EXCLUDE).is_file());

    let link = repo.tmp.join("checkout-alias");
    symlink(&repo.root, &link).unwrap();
    let into_checkout = link.join("release");
    repo.refused(&["--write-release-tree", into_checkout.to_str().unwrap()]);
    assert!(!into_checkout.exists());
}

/// The list stays in the release tree, so a --released run on a commit of that tree signs the same hash.
#[test]
fn the_written_release_tree_is_the_tree_the_checks_read_and_a_run_inside_it_gives_the_same_hash() {
    let repo = fixture();
    repo.write(&format!("{JOURNAL}old.md"), format!("by {}\n", owner()));
    repo.script("scripts/tool.sh", "#!/bin/sh\n");
    symlink("README.md", repo.root.join("LINK.md")).unwrap();
    exclude(&repo, &[JOURNAL]);
    let (out, r) = write_tree(&repo);
    assert_eq!(r.status.code(), Some(0));
    assert_eq!(
        text(&r.stdout).trim(),
        "public-readiness: wrote 13 file(s), left out 2"
    );
    assert!(!out.join("docs/journal").exists() && out.join(EXCLUDE).exists());
    assert!(out.join("LINK.md").is_symlink());
    assert!(executable(&out.join("scripts/tool.sh")) && !executable(&out.join("src/app.py")));
    // Never into a folder that holds files.
    let again = repo.raw(&["--write-release-tree", out.to_str().unwrap()]);
    assert_eq!(again.status.code(), Some(2));
    let released = released_copy(&repo, &out);
    released.commit();
    let written = released.git_out(&["rev-parse", "HEAD^{tree}"]);
    assert_eq!(repo.stdout(&["--release-tree-id"]), written);
    assert_eq!(
        released.stdout(&["--released", "--tree-hash"]),
        repo.stdout(&["--tree-hash"])
    );
    let r = released.run(&["--released"]);
    assert_eq!(r.code, 0);
    r.all(&["S3", "S21"], ("pass", 0));
    assert!(r.summary.contains(" excluded=0 "), "{}", r.summary);
    // Without --released the list leaves out no file there, and that blocks.
    let r = released.public();
    assert_eq!((r.code, r.status("S3")), (1, "error"));
    assert_eq!(released.raw(&["--tree-hash"]).status.code(), Some(2));
    // A left-out file that comes back into the release commit blocks a --released run.
    released.write(&format!("{JOURNAL}back.md"), "clean\n");
    released.commit();
    let r = released.run(&["--released"]);
    assert_eq!(r.code, 1);
    r.all(&["S3", "S7", "S11", "S13", "S21"], ("error", 1));
    let id = released.raw(&["--released", "--release-tree-id"]);
    assert_eq!(id.status.code(), Some(2));
}

/// The tree-reading surfaces of a blocked run. Both modes are not ready, and no tree action runs.
fn blocked(repo: &Repo) -> BTreeSet<(String, u32)> {
    let out = repo.tmp.join("blocked-out");
    for action in [
        &["--tree-hash"][..],
        &["--release-tree-id"],
        &["--list-dangling"],
        &["--write-release-tree", out.to_str().unwrap()],
    ] {
        repo.refused(action);
    }
    assert!(!out.exists());
    let [_, release] = [&[][..], &["--release"]].map(|mode| {
        let r = repo.run(mode);
        assert_eq!(r.code, 1);
        assert!(r.summary.contains("result=not-ready"), "{}", r.summary);
        r
    });
    ["S1", "S3", "S7", "S11", "S13", "S21"]
        .iter()
        .map(|sid| release.got[*sid].clone())
        .collect()
}
fn errors(count: u32) -> BTreeSet<(String, u32)> {
    [("error".to_string(), count)].into()
}

#[test]
fn a_list_that_does_not_work_is_an_error_that_blocks_both_modes_and_every_tree_action() {
    let everything = "config/\ndocs/\nscripts/\nsrc/\nCargo.toml\nREADME.md\nLICENSE\nCargo.lock\n";
    let cases: [(Option<String>, u32); 8] = [
        // The list is missing.
        (None, 0),
        // The list is empty.
        (Some(String::new()), 0),
        (Some("# only a comment\n\n   \n".into()), 0),
        // No line leaves a path out.
        (Some("!docs/journal/seed.md\n".into()), 0),
        // Every left-out file is kept again: 0 files left out.
        (Some("docs/journal/\n!docs/journal/seed.md\n".into()), 0),
        (Some("docs/journal/\n!docs/journal/\n".into()), 0),
        // The list leaves every file out.
        (Some(everything.into()), 12),
        // The list leaves itself out.
        (Some(format!("docs/journal/\n{EXCLUDE}\n")), 1),
    ];
    each_case(&cases, |(content, count)| {
        let mut repo = fixture();
        repo.pattern_file(NO_MATCH);
        match content {
            None => repo.remove(EXCLUDE),
            Some(content) => repo.write(EXCLUDE, content),
        }
        repo.commit();
        assert_eq!(blocked(&repo), errors(*count), "{content:?}");
    });
}

/// Add one tree entry without a file in the checkout, then commit only the index.
fn plant(repo: &Repo, mode: &str, oid: &str, path: &str) {
    repo.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("{mode},{oid},{path}"),
    ]);
    repo.git(&["commit", "-q", "-m", "planted entry"]);
}

/// A folder line is exact. A case variant of it would stay in the release tree without a sign.
#[test]
fn a_path_that_differs_from_a_list_line_only_by_letter_case_is_an_error() {
    let mut repo = fixture();
    repo.pattern_file(NO_MATCH);
    let source = repo.tmp.join("clean");
    put(&source, b"clean\n", None);
    let blob = repo.git_out(&["hash-object", "-w", source.to_str().unwrap()]);
    plant(&repo, "100644", blob.trim(), "Docs/Journal/variant.md");
    assert_eq!(blocked(&repo), errors(1));
}

#[test]
fn a_submodule_is_an_error_for_the_checks_the_hash_and_the_written_tree_alike() {
    let mut repo = fixture();
    repo.pattern_file(NO_MATCH);
    let head = repo.git_out(&["rev-parse", "HEAD"]);
    plant(&repo, "160000", head.trim(), "vendor/lib");
    assert_eq!(blocked(&repo), errors(1));
}

#[test]
fn a_keep_line_for_a_folder_and_paths_with_spaces() {
    let repo = fixture();
    let by = format!("by {}\n", owner());
    for path in [
        "docs/journal/data/kept.csv",
        "docs/journal/data/deep/also kept.csv",
        "docs/old notes/a b.md",
        "docs/old notes/keep me.csv",
        "docs/old notes.md",
    ] {
        repo.write(path, &by);
    }
    exclude(
        &repo,
        &[
            JOURNAL,
            &format!("!{JOURNAL}data/"),
            "docs/old notes/",
            "! docs/old notes/keep me.csv",
        ],
    );
    let r = repo.public();
    // Left out: seed.md and "a b.md". Kept: the data folder (2 files), "keep me.csv", and "old notes.md" (another path).
    assert_eq!((r.code, r.at("S3")), (1, ("fail", 4)));
    assert!(r.summary.contains(" excluded=2 "), "{}", r.summary);
    let (out, written) = write_tree(&repo);
    assert_eq!(written.status.code(), Some(0));
    assert!(out.join("docs/old notes/keep me.csv").is_file());
    assert!(out.join("docs/journal/data/deep/also kept.csv").is_file());
    assert!(!out.join("docs/old notes/a b.md").exists());
    assert!(!out.join("docs/journal/seed.md").exists());
}

fn dangling(repo: &Repo) -> BTreeMap<String, u32> {
    let r = repo.raw(&["--list-dangling"]);
    assert_eq!(r.status.code(), Some(0), "{}", text(&r.stderr));
    text(&r.stdout)
        .lines()
        .map(|line| {
            let (count, path) = line.split_once('\t').unwrap();
            (path.to_string(), count.parse().unwrap())
        })
        .collect()
}
fn paths(want: &[(&str, u32)]) -> BTreeMap<String, u32> {
    want.iter().map(|(p, n)| (p.to_string(), *n)).collect()
}

#[test]
fn a_link_into_an_excluded_folder_fails_s21_and_a_link_to_a_kept_file_passes() {
    let repo = fixture();
    repo.write(&format!("{JOURNAL}old.md"), "clean\n");
    repo.write(&format!("{JOURNAL}data.csv"), "clean\n");
    exclude(&repo, &[JOURNAL, &format!("!{JOURNAL}data.csv")]);
    // Links to a kept file, to a folder that still holds a file, to the web, to a path pattern and to a file outside the list.
    repo.write(
        "docs/guide.md",
        format!("[data](journal/data.csv) [folder](journal/) [web](https://example.com/{JOURNAL}old.md) [app](../src/app.py)\n"),
    );
    repo.write(
        "notes.md",
        format!("See `{JOURNAL}data.csv`, a new `{JOURNAL}YYYY-MM-DD-<slug>.md`, the folder `{JOURNAL}` and [top](#top).\n"),
    );
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S21")), (0, ("pass", 0)));
    assert_eq!(dangling(&repo), BTreeMap::new());
    // One path, two links.
    repo.write(
        "docs/guide.md",
        "[old](journal/old.md#part) and again [old](./journal/old.md)\n",
    );
    repo.write(
        "docs/deep/page.md",
        "[seed](../journal/seed.md) [old](/docs/journal/old.md)\n",
    );
    // A plain path in a file that is not Markdown.
    repo.write("src/tool.py", format!("# the plan is {JOURNAL}old.md.\n"));
    repo.write("other.md", format!("not a path: x{JOURNAL}old.md\n"));
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S21")), (1, ("fail", 3)));
    let want = [
        ("docs/guide.md", 1),
        ("docs/deep/page.md", 2),
        ("src/tool.py", 1),
    ];
    assert_eq!(dangling(&repo), paths(&want));
}

#[test]
fn s21_counts_a_link_to_a_folder_with_no_file_left_and_a_symbolic_link_and_never_the_list_itself() {
    let repo = fixture();
    repo.write("docs/index.md", "[journal](journal/)\n");
    symlink("docs/journal/seed.md", repo.root.join("latest.md")).unwrap();
    repo.commit();
    assert_eq!(repo.public().at("S21"), ("fail", 2));
    assert_eq!(
        dangling(&repo),
        paths(&[("docs/index.md", 1), ("latest.md", 1)])
    );
    // A plain mention of the folder is not a link, and the list names its own lines.
    repo.write(
        "docs/index.md",
        "The release tree leaves out `docs/journal/`.\n",
    );
    repo.remove("latest.md");
    repo.commit();
    assert_eq!(repo.public().at("S21"), ("pass", 0));
}

/// The list leaves out the journal but data.csv. Returns the repository of the written tree.
fn released_with_data(repo: &Repo, data: &str) -> Repo {
    repo.write(&format!("{JOURNAL}data.csv"), data);
    exclude(repo, &[JOURNAL, &format!("!{JOURNAL}data.csv")]);
    let (out, written) = write_tree(repo);
    assert_eq!(written.status.code(), Some(0));
    released_copy(repo, &out)
}

#[test]
fn s21_on_the_release_commit_counts_a_path_that_the_list_covers_and_the_commit_does_not_hold() {
    let repo = fixture();
    let released = released_with_data(&repo, "clean\n");
    released.write(
        "docs/ok.md",
        format!(
            "[data](journal/data.csv) and a new `{JOURNAL}YYYY-MM-DD-<slug>.md` in `{JOURNAL}`\n"
        ),
    );
    released.commit();
    assert_eq!(released.run(&["--released"]).at("S21"), ("pass", 0));
    released.write("docs/bad.md", "[seed](journal/seed.md)\n");
    released.write("src/tool.py", format!("# see {JOURNAL}seed.md\n"));
    released.commit();
    assert_eq!(released.run(&["--released"]).at("S21"), ("fail", 2));
}

/// A release rehearsal failed on a kept data table: `rows[i](raw)` read as a link to a left-out `raw`.
#[test]
fn s21_on_the_release_commit_does_not_read_code_text_in_a_kept_data_file_as_a_link() {
    let repo = fixture();
    let data = "call,rows[i](raw)\n";
    repo.write(&format!("{JOURNAL}data.csv"), data);
    exclude(&repo, &[JOURNAL, &format!("!{JOURNAL}data.csv")]);
    assert_eq!(repo.public().at("S21"), ("pass", 0));
    let released = released_with_data(&repo, data);
    released.commit();
    assert_eq!(released.run(&["--released"]).at("S21"), ("pass", 0));
    // A real link from a Markdown file in the same folder still counts.
    released.write(&format!("{JOURNAL}data.md"), "[seed](seed.md)\n");
    exclude(
        &released,
        &[
            JOURNAL,
            &format!("!{JOURNAL}data.csv"),
            &format!("!{JOURNAL}data.md"),
        ],
    );
    assert_eq!(released.run(&["--released"]).at("S21"), ("fail", 1));
}

/// The one way to exit 0 in owner mode: guards, CLI, zone, the full first run and the signatures.
#[test]
fn owner_mode_is_ready_when_every_machine_check_passes_and_every_review_is_signed() {
    if !gitleaks() {
        return;
    }
    let mut repo = fixture();
    for name in ["setup.sh", "doctor.sh", "check.sh"] {
        repo.script(&format!("scripts/{name}"), PASSING);
    }
    repo.commit();
    repo.owner_machine();
    repo.pattern_file(NO_MATCH);
    repo.sign();
    let r = repo.release();
    assert_eq!((r.code, r.at("S17")), (1, ("unmeasured", 0)));
    r.all(&["S10", "S14", "S16", "S20", "S22"], ("pass", 0));
    let r = repo.run(&["--release", "--first-run"]);
    assert_eq!((r.code, r.at("S17")), (0, ("pass", 0)), "{}", r.summary);
    let done = " fail=0 error=0 unmeasured=0 unsigned=0 owner-only=0 release-day=3 ";
    assert!(r.summary.contains(done), "{}", r.summary);
    assert!(r.summary.contains("result=ready"), "{}", r.summary);
}

fn dependency(name: &str, version: &str) -> String {
    format!("[[package]]\nname = {name:?}\nversion = {version:?}\nsource = \"registry+https://example.invalid/index\"\n")
}
fn lock(repo: &Repo, packages: &[(&str, &str)]) {
    let body: String = packages
        .iter()
        .map(|(name, version)| dependency(name, version))
        .collect();
    repo.write("Cargo.lock", body);
    repo.commit();
}
const TWO: [(&str, &str); 2] = [("samplelib", "1.0"), ("otherlib", "2.0")];

#[test]
fn a_locked_crate_fails_s10_unless_its_licence_is_known_and_accepted() {
    let cases = [
        ("GPL-3.0-only", 1),
        ("MIT AND GPL-3.0-only", 1),
        ("MIT OR GPL-3.0-only", 0),
        ("Apache-2.0 WITH LLVM-exception", 0),
        ("MIT License", 0),
        // Which BSD licence? Unknown until an allow line names it.
        ("BSD", 1),
        ("BSD License", 1),
        // Not a licence name: unknown.
        ("read the file named COPYING", 1),
        ("", 1),
    ];
    each_case(&cases, |(licence, count)| {
        let repo = fixture();
        repo.installed("otherlib", licence, "2.0");
        lock(&repo, &TWO);
        let r = repo.public();
        let want = if *count > 0 {
            ("fail", *count)
        } else {
            ("pass", 0)
        };
        assert_eq!(
            (r.at("S10"), r.code),
            (want, i32::from(*count > 0)),
            "{licence}"
        );
    });
}

#[test]
fn s10_checks_cargo_without_a_python_lock() {
    let repo = fixture();
    assert!(!repo.root.join("uv.lock").exists());
    repo.allow(&["S10 python:oldlib unknown retired dependency"]);
    lock(&repo, &[("samplelib", "1.0"), ("deep-lib", "3.0")]);
    repo.installed("deep-lib", "ISC", "3.1");
    assert_eq!(repo.public().at("S10"), ("fail", 1));
    repo.installed("deep-lib", "ISC", "3.0");
    assert_eq!(repo.public().at("S10"), ("pass", 0));
}

fn python_fixture() -> Fixture {
    let repo = fixture();
    repo.write("uv.lock", "[[package]]\nname='app'\nsource={editable='.'}\ndependencies=[{name='examplelib'}]\n[[package]]\nname='examplelib'\nversion='1.0'\n");
    repo.commit();
    repo
}

const PY_META: &str = ".venv/lib/python3.12/site-packages/examplelib-1.0.dist-info/METADATA";

#[test]
fn s10_blocks_missing_python_metadata_even_with_zero_unknown_licences() {
    let repo = python_fixture();
    let r = repo.public();
    assert_eq!((r.code, r.at("S10")), (1, ("fail", 1)));
    let line = s10_line(&repo);
    assert!(line.contains("python=1 rust=1 web=0 unknown=0 "), "{line}");
    assert!(line.contains("not-fetched=1"), "{line}");
    assert!(line.contains("uv sync --locked"), "{line}");
    assert!(!line.contains("cargo fetch"), "{line}");

    repo.write("Cargo.lock", OKCRATE);
    repo.commit();
    assert_eq!(repo.public().at("S10"), ("fail", 2));
    let line = s10_line(&repo);
    assert!(line.contains("not-fetched=2"), "{line}");
    assert!(line.contains("uv sync --locked"), "{line}");
    assert!(line.contains("cargo fetch --locked"), "{line}");
}

#[test]
fn s10_only_counts_an_installed_package_without_a_licence_as_unknown() {
    let repo = python_fixture();
    repo.write(PY_META, "Name: examplelib\nVersion: 1.0\n");
    let r = repo.public();
    assert_eq!((r.code, r.at("S10")), (1, ("fail", 1)));
    let line = s10_line(&repo);
    assert!(line.contains("unknown=1 "), "{line}");
    assert!(!line.contains("uv sync"), "{line}");

    // An exception for an unknown licence cannot cover an absent locked version.
    repo.remove(PY_META);
    repo.allow(&["S10 python:examplelib unknown reviewed licence"]);
    let r = repo.public();
    assert_eq!((r.code, r.at("S10")), (1, ("fail", 1)));
}

#[test]
fn s10_blocks_unreadable_python_inputs() {
    let repo = python_fixture();
    // A file in place of a directory fails even under a privileged test runner.
    repo.write(".venv/lib/python3.12/site-packages", "");
    assert_eq!(repo.public().at("S10"), ("error", 0));
    repo.remove(".venv/lib/python3.12/site-packages");
    repo.write("uv.lock", [0xff]);
    repo.commit();
    assert_eq!(repo.public().at("S10"), ("error", 0));
}

#[test]
fn s10_rejects_a_prohibited_python_runtime_dependency_alongside_cargo() {
    let repo = python_fixture();
    let path = repo.root.join(PY_META);
    for (licence, want) in [("GPL-3.0-only", ("fail", 1)), ("MIT", ("pass", 0))] {
        put(
            &path,
            format!("Name: examplelib\nVersion: 1.0\nLicense-Expression: {licence}\n").as_bytes(),
            None,
        );
        assert_eq!(repo.public().at("S10"), want);
    }
    repo.write("uv.lock", "invalid");
    repo.commit();
    assert_eq!(repo.public().at("S10"), ("error", 0));
}

#[test]
fn an_s10_allow_line_needs_a_licence_a_reason_and_a_dependency_that_needs_it() {
    let repo = fixture();
    repo.installed("otherlib", "MPL-2.0", "2.0");
    lock(&repo, &TWO);
    assert_eq!(repo.public().at("S10"), ("fail", 1));
    repo.allow(&["S10 rust:otherlib@2.0 MPL-2.0 used as an unchanged dependency"]);
    let r = repo.public();
    assert_eq!(r.code, 0);
    r.all(&["S10", "S3"], ("pass", 0));
    for line in ["S10 rust:otherlib@2.0", "S10 rust:otherlib@2.0 MPL-2.0"] {
        repo.allow(&[line]);
        let r = repo.public();
        assert_eq!((r.code, r.at("S10")), (1, ("error", 0)), "{line}");
    }
    repo.allow(&[
        "S10 rust:otherlib@2.0 MPL-2.0 a reason",
        "S10 rust:samplelib@1.0 MIT its licence is accepted, so this line is stale",
    ]);
    assert_eq!(repo.public().at("S10"), ("error", 1));
}

#[test]
fn an_allowed_dependency_fails_s10_again_when_its_licence_is_not_the_recorded_one() {
    let repo = fixture();
    repo.installed("otherlib", "Mozilla Public License 2.0 (MPL 2.0)", "2.0");
    lock(&repo, &TWO);
    repo.allow(&["S10 rust:otherlib@2.0 MPL-2.0 used as an unchanged dependency"]);
    assert_eq!(repo.public().at("S10"), ("pass", 0));
    // The same package under another licence.
    repo.installed("otherlib", "AGPL-3.0-only", "2.0");
    let r = repo.public();
    assert_eq!((r.code, r.at("S10")), (1, ("fail", 1)));
    repo.installed("otherlib", "", "2.0");
    assert_eq!(repo.public().at("S10"), ("fail", 1));
    repo.allow(&["S10 rust:otherlib@2.0 unknown the owner read its licence file"]);
    assert_eq!(repo.public().at("S10"), ("pass", 0));
}

#[test]
fn s10_fails_closed_on_a_missing_or_empty_lock_and_on_a_missing_own_licence() {
    let repo = fixture();
    repo.remove("LICENSE");
    repo.write("Cargo.toml", workspace().replace("license = \"MIT\"\n", ""));
    repo.commit();
    assert_eq!(repo.public().at("S10"), ("fail", 2));
    // No dependency read: an empty input never passes.
    repo.write("Cargo.lock", local_crate("tool"));
    repo.commit();
    assert_eq!(repo.public().at("S10"), ("error", 0));
    repo.write("Cargo.lock", "not a lock file [");
    repo.commit();
    assert_eq!(repo.public().at("S10"), ("error", 0));
    repo.remove("Cargo.lock");
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S10")), (1, ("error", 1)));
    assert!(r.summary.contains("result=not-ready"));
}

const OKCRATE: &str = "[[package]]\nname = \"okcrate\"\nversion = \"1.2.3\"\nsource = \"registry+https://example.invalid/index\"\n";
const WEB_PACKAGE: &str = "{\"name\": \"web\", \"license\": \"MIT\"}";

/// The manifest of `okcrate` in the fixture's Cargo registry.
fn okcrate(repo: &Repo, licence: &str) {
    let manifest = repo
        .tmp
        .join("cargo/registry/src/index-1/okcrate-1.2.3/Cargo.toml");
    let body =
        format!("[package]\nname = \"okcrate\"\nversion = \"1.2.3\"\nlicense = \"{licence}\"\n");
    put(&manifest, body.as_bytes(), None);
}
fn web_lock(repo: &Repo, packages: &serde_json::Value) {
    repo.write(
        "web/package-lock.json",
        serde_json::json!({"lockfileVersion": 3, "packages": packages}).to_string(),
    );
}
fn member(repo: &Repo, folder: &str, name: &str, licence: bool) {
    let licence = if licence { "license = \"MIT\"\n" } else { "" };
    repo.write(
        &format!("{folder}/Cargo.toml"),
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{licence}{}",
            if folder == "." {
                workspace()
            } else {
                String::new()
            }
        ),
    );
}
fn local_crate(name: &str) -> String {
    format!("[[package]]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n")
}

/// The S10 line of a run, with its note.
fn s10_line(repo: &Repo) -> String {
    let out = text(&repo.raw(&[]).stdout);
    let line = out.lines().find(|line| line.starts_with("S10 "));
    line.unwrap().to_string()
}

#[test]
fn s10_tells_a_crate_that_is_not_fetched_from_an_unknown_licence() {
    let repo = fixture();
    repo.write("Cargo.lock", OKCRATE);
    repo.commit();
    // Allowed or not, a crate that was never read blocks.
    for allow in [false, true] {
        if allow {
            repo.allow(&["S10 rust:okcrate@1.2.3 unknown a reason"]);
        }
        let r = repo.public();
        assert_eq!((r.code, r.at("S10")), (1, ("fail", 1)), "{allow}");
        let line = s10_line(&repo);
        assert!(line.contains("unknown=0 "), "{line}");
        assert!(
            line.contains("not-fetched=1 (run `cargo fetch --locked`)"),
            "{line}"
        );
    }
    // Fetched, with a licence that is not a licence name: unknown, and no fetch hint.
    repo.allow(&[]);
    okcrate(&repo, "see the file");
    assert_eq!(repo.public().at("S10"), ("fail", 1));
    let line = s10_line(&repo);
    assert!(line.contains("unknown=1 "), "{line}");
    assert!(!line.contains("not-fetched"), "{line}");
}

#[test]
fn s10_reads_the_rust_lock_from_the_local_registry_and_the_web_lock_without_its_dev_packages() {
    let repo = fixture();
    repo.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"tool\"]\n".to_owned() + &workspace(),
    );
    member(&repo, "tool", "tool", true);
    repo.write("Cargo.lock", local_crate("tool") + OKCRATE);
    repo.write("web/package.json", WEB_PACKAGE);
    let mut packages = serde_json::json!({
        "": {"name": "web"},
        "node_modules/oklib": {"version": "1.0.0", "license": "ISC"},
        "node_modules/devlib": {"version": "1.0.0", "dev": true, "license": "GPL-3.0"},
    });
    web_lock(&repo, &packages);
    repo.commit();
    assert_eq!(repo.public().at("S10"), ("fail", 1)); // the crate is not fetched
    okcrate(&repo, "MIT/Apache-2.0");
    assert_eq!(repo.public().at("S10"), ("pass", 0));
    okcrate(&repo, "AGPL-3.0-only");
    assert_eq!(repo.public().at("S10"), ("fail", 1));
    okcrate(&repo, "MIT");
    packages["node_modules/@scope/badlib"] =
        serde_json::json!({"version": "1.0.0", "license": "GPL-3.0"});
    packages["node_modules/nolicence"] = serde_json::json!({"version": "1.0.0"});
    web_lock(&repo, &packages);
    member(&repo, "tool", "tool", false); // a crate that names no licence
    repo.commit();
    assert_eq!(repo.public().at("S10"), ("fail", 3));
    // A web allow line names the version: the same name at another version counts again.
    repo.allow(&[
        "S10 web:@scope/badlib@1.0.0 GPL-3.0 a reason",
        "S10 web:nolicence@1.0.0 unknown a reason",
    ]);
    assert_eq!(repo.public().at("S10"), ("fail", 1));
    packages["node_modules/@scope/badlib"]["version"] = "1.0.1".into();
    web_lock(&repo, &packages);
    repo.commit();
    assert_eq!(repo.public().at("S10"), ("error", 1)); // the line for 1.0.0 covers nothing now
}

/// `members = ["crates/*"]` (issue #350) checks each crate's licence, not one missing `crates/*` manifest.
#[test]
fn s10_expands_a_glob_workspace_member_to_each_crate_folder() {
    let repo = fixture();
    repo.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\n".to_owned() + &workspace(),
    );
    for name in ["a", "b"] {
        member(&repo, &format!("crates/{name}"), name, true);
    }
    repo.write("Cargo.lock", local_crate("a") + OKCRATE);
    repo.write("web/package.json", WEB_PACKAGE);
    web_lock(
        &repo,
        &serde_json::json!({"": {"name": "web"}, "node_modules/oklib": {"version": "1.0.0", "license": "ISC"}}),
    );
    okcrate(&repo, "MIT");
    repo.commit();
    assert_eq!(repo.public().at("S10"), ("pass", 0));
    member(&repo, "crates/b", "b", false); // names no licence
    repo.commit();
    assert_eq!(repo.public().at("S10"), ("fail", 1));
}

#[test]
fn a_lock_that_names_no_package_is_an_error_for_s10_even_when_another_lock_is_fine() {
    let web = |body: serde_json::Value| ("web/package-lock.json", body.to_string());
    let cases = [
        // No `packages`.
        web(
            serde_json::json!({"lockfileVersion": 1, "dependencies": {"oklib": {"version": "1.0.0"}}}),
        ),
        web(serde_json::json!({"lockfileVersion": 3, "packages": {"": {"name": "web"}}})),
        // No version.
        web(
            serde_json::json!({"lockfileVersion": 3, "packages": {"node_modules/oklib": {"license": "ISC"}}}),
        ),
        // The workspace crate only.
        (
            "Cargo.lock",
            "[[package]]\nname = \"tool\"\nversion = \"0.1.0\"\n".to_string(),
        ),
    ];
    each_case(&cases, |(path, content)| {
        let repo = fixture();
        repo.write("web/package.json", WEB_PACKAGE);
        web_lock(
            &repo,
            &serde_json::json!({"node_modules/oklib": {"version": "1.0.0", "license": "ISC"}}),
        );
        member(&repo, ".", "tool", true);
        repo.write("Cargo.lock", OKCRATE);
        okcrate(&repo, "MIT");
        repo.commit();
        assert_eq!(repo.public().at("S10"), ("pass", 0), "{content}");
        repo.write(path, content);
        repo.commit();
        let r = repo.public();
        assert_eq!((r.code, r.at("S10")), (1, ("error", 0)), "{content}");
    });
}

#[test]
fn s10_checks_transitive_crates_even_when_the_direct_dependency_passes() {
    let repo = fixture();
    let lock = dependency("samplelib", "1.0")
        + "dependencies = [\"speedlib\"]\n"
        + &dependency("speedlib", "4.0");
    repo.write("Cargo.lock", lock);
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S10")), (1, ("fail", 1)));
    repo.installed("speedlib", "GPL-3.0-only", "4.0");
    assert_eq!(repo.public().at("S10"), ("fail", 1));
    repo.installed("speedlib", "MIT", "4.0");
    assert_eq!(repo.public().at("S10"), ("pass", 0));
}

#[test]
fn s14_needs_the_text_guard_the_push_list_entry_and_a_pre_push_hook() {
    let mut repo = fixture();
    repo.owner_machine();
    repo.pattern_file(NO_MATCH);
    assert_eq!(repo.release().at("S14"), ("pass", 0));
    assert_eq!(repo.public().at("S14"), ("owner-only", 0));
    let tools = repo.tmp.join("dotfiles");
    let list = format!("github.com/{HANDLE}/another\n# github.com/{HANDLE}/samplebrew\n");
    put(
        &tools.join("config/public-push-remotes.txt"),
        list.as_bytes(),
        None,
    );
    let gaps = |n: u32| assert_eq!(repo.release().at("S14"), ("fail", n));
    gaps(1);
    put(&tools.join("bin/gh"), PASSING.as_bytes(), None); // a plain gh with no guard
    gaps(2);
    let hook = repo.tmp.join("hooks/pre-push");
    put(&hook, PASSING.as_bytes(), None); // another pre-push hook, without the leak gate
    gaps(3);
    let gated = format!("{PASSING}# {}\n", hook_mark());
    put(&hook, gated.as_bytes(), None);
    gaps(2);
    chmod(&hook, 0o644);
    gaps(3);
    fs::remove_file(&hook).unwrap();
    gaps(3);
}

#[test]
fn s14_is_an_error_without_gh_or_without_a_link_to_the_repository() {
    let mut repo = fixture();
    repo.owner_machine();
    repo.pattern_file(NO_MATCH);
    repo.write("README.md", format!("By {}.\n", owner()));
    repo.commit();
    assert_eq!(repo.release().at("S14"), ("error", 0));
    if which("gh", &system_path()).is_some() {
        if env::var_os("PUBLIC_READINESS_TESTS_ALLOW_SYSTEM_GH").is_some_and(|v| v == "1") {
            eprintln!("skipped: gh is in a system folder and PUBLIC_READINESS_TESTS_ALLOW_SYSTEM_GH=1 is set");
            return;
        }
        panic!("gh is in a system folder, so no PATH here lacks it and the missing-gh case is untested. Set PUBLIC_READINESS_TESTS_ALLOW_SYSTEM_GH=1 to skip on purpose.");
    }
    repo.git(&["checkout", "-q", "HEAD~1", "--", "README.md"]);
    repo.commit();
    let tools = bare_tools(&mut repo);
    if let Some(found) = which_here("gitleaks") {
        symlink(found, tools.join("gitleaks")).unwrap();
    }
    let r = repo.release();
    assert_eq!((r.code, r.at("S14")), (1, ("error", 0)));
}

#[test]
fn a_plugin_name_in_text_or_in_a_file_name_fails_s16() {
    let mut repo = fixture();
    repo.owner_machine();
    repo.pattern_file(NO_MATCH);
    assert_eq!(repo.release().at("S16"), ("pass", 0));
    repo.write(
        "docs/setup.md",
        format!("Install {} first.\n", PLUGIN.to_uppercase()),
    );
    repo.write(&format!("tests/{PLUGIN}/case.txt"), "clean\n");
    repo.write("docs/other.md", format!("{PLUGIN}x is another word\n"));
    repo.commit();
    let r = repo.release();
    assert_eq!((r.code, r.at("S16")), (1, ("fail", 2)));
    assert_eq!(repo.public().at("S16"), ("owner-only", 0));
}

#[test]
fn the_company_word_of_a_plugin_name_fails_s16_alone_and_a_generic_word_does_not() {
    let mut repo = fixture();
    repo.owner_machine();
    repo.pattern_file(NO_MATCH);
    let company = PLUGIN.split('-').nth(1).unwrap();
    repo.planted.push(company.into());
    repo.cli(Some(&format!(
        "echo '{PLUGIN}   1.0   provides=work exec=False'\necho 'careerbrew_corporate-plugin-abc 1.0'\necho 'effective policy: {{}}'\n"
    )));
    // The project name, generic words and short words of a name are not searched alone.
    repo.write(
        "docs/setup.md",
        "samplebrew has a plugin for corporate work. abc.\n",
    );
    repo.commit();
    assert_eq!(repo.release().at("S16"), ("pass", 0));
    repo.write(
        "docs/setup.md",
        format!("Ask the {} help desk.\n", title(company)),
    );
    repo.write(&format!("tests/{company}_case.txt"), "clean\n");
    repo.write("docs/other.md", format!("{company}s is another word\n"));
    repo.commit();
    let r = repo.release();
    assert_eq!((r.code, r.at("S16")), (1, ("fail", 2)));
}

#[test]
fn s16_and_s20_do_not_trust_a_data_home_from_the_callers_shell_without_the_flag() {
    let mut repo = fixture();
    repo.owner_machine();
    repo.pattern_file(NO_MATCH);
    let default = repo.stdout(&["--release"]);
    assert_eq!(default.matches("home=default").count(), 2);
    assert!(!default.contains("home=overridden"));
    let other = repo.tmp.join("other-data");
    repo.set("CAREERBREW_HOME", other);
    let r = repo.release();
    assert_eq!(r.code, 1);
    r.all(&["S16", "S20"], ("unmeasured", 0));
    let flags = ["--release", "--allow-home-override"];
    repo.run(&flags).all(&["S16", "S20"], ("pass", 0));
    assert_eq!(repo.stdout(&flags).matches("home=overridden").count(), 2);
    assert!(!repo
        .stdout(&["--release"])
        .contains(repo.tmp.to_str().unwrap()));
}

const EMPTY_LIST: &str = "echo 'no plugins installed'; echo 'effective policy: {}'";

#[test]
fn an_empty_plugin_list_passes_s16_only_in_a_data_folder_with_a_profile() {
    let mut repo = fixture();
    repo.owner_machine();
    repo.pattern_file(NO_MATCH);
    // The owner's data folder: the list is empty and the profile is there.
    repo.cli(Some(&format!(
        "[ \"$1\" = plugin ] && {{ {EMPTY_LIST}; exit 0; }}\n[ \"$1 $2 $3 $4\" = \"data show profile.yaml --keys\" ] && echo \"name: str\"\n"
    )));
    assert_eq!(repo.release().at("S16"), ("pass", 0));
    // A worktree with no data: the list is empty because nothing is there. That blocks owner mode.
    repo.cli(Some(&format!(
        "[ \"$1\" = plugin ] && {{ {EMPTY_LIST}; exit 0; }}\necho \"no such data file\" >&2\nexit 1\n"
    )));
    let r = repo.release();
    assert_eq!((r.code, r.at("S16")), (1, ("unmeasured", 0)));
    assert!(r.summary.contains("result=not-ready"));
}

#[test]
fn s16_is_an_error_when_the_plugin_list_cannot_be_read() {
    let mut repo = fixture();
    repo.owner_machine();
    repo.pattern_file(NO_MATCH);
    for body in [
        Some("echo 'ab 1.0 provides= exec=False'\n"),
        Some("exit 3\n"),
        None,
    ] {
        repo.cli(body);
        assert_eq!(repo.release().at("S16"), ("error", 0), "{body:?}");
    }
}

#[test]
fn the_owners_zone_city_or_country_in_any_file_fails_s20() {
    let code2 = ["N", "Z"].concat();
    let code3 = ["NZ", "L"].concat();
    let lower = COUNTRY.to_lowercase();
    let zone = format!("ZONE = \"{ZONE}\"\n");
    let swapped: String = ZONE
        .chars()
        .map(|c| {
            if c.is_ascii_uppercase() {
                c.to_ascii_lowercase()
            } else {
                c.to_ascii_uppercase()
            }
        })
        .collect();
    let notes = "docs/notes.md";
    let words = "src/words.py";
    let case = |path: &str, content: String, count: u32| (path.to_string(), content, count);
    let cases = [
        case("src/clock.py", zone.clone(), 1),
        case("scripts/jobs.py", format!("where = '{}'\n", CITY.to_lowercase()), 1),
        case("profile/examples/criteria.yaml", format!("locations: [Remote, {COUNTRY}]\n"), 1),
        case("web/src/view.tsx", format!("const key = '{}_presence';\n", lower.replace(' ', "_")), 1),
        case("README.md", format!("Install from https://github.com/{HANDLE}/samplebrew. By {} <{EMAIL}>. Made in {CITY}.\n", owner()), 1),
        // Every folder counts.
        case("tests/unit/test_zone.py", zone, 1),
        case(notes, format!("met in {CITY}\n"), 1),
        // A file name.
        case(&format!("tests/fixtures/{}-office/case.txt", CITY.to_lowercase()), "clean\n".into(), 1),
        // Another form of the country.
        case(notes, "also called Aotearoa\n".into(), 1),
        // Three letters: capitals only.
        case(notes, format!("team {code3} plays\n"), 1),
        case(notes, format!("the {} tool and the {}x tool\n", code3.to_lowercase(), title(&code3)), 0),
        // Two letters: only where the text speaks of a place.
        case(notes, format!("based in Wellington, {code2}\n"), 1),
        case("profile/examples/criteria.yaml", format!("country: \"{code2}\"\n"), 1),
        case("web/src/view.tsx", format!("const tag = 'en-{code2}';\n"), 1),
        case(words, format!("{code2} = 1  # the {code2} flag, also {}\n", code2.to_lowercase()), 0),
        // Another word.
        case(words, format!("x = '{CITY}er'\n"), 0),
        // Any letter case.
        case(notes, format!("MET IN {}\n", CITY.to_uppercase()), 1),
        case(notes, format!("zone {swapped}\n"), 1),
        // Two words joined.
        case(words, format!("tag = '{}'\n", lower.replace(' ', "")), 1),
        case(words, format!("TAG = '{}'\n", COUNTRY.to_uppercase().replace(' ', "-")), 1),
        case(&format!("docs/{}/notes.md", COUNTRY.replace(' ', "")), "clean\n".into(), 1),
    ];
    assert_eq!(cases.len(), 21);
    each_case(&cases, |(path, content, count)| {
        let mut repo = fixture();
        repo.owner_machine();
        repo.pattern_file(NO_MATCH);
        repo.write(path, content);
        repo.commit();
        let want = if *count > 0 {
            ("fail", *count)
        } else {
            ("pass", 0)
        };
        assert_eq!(repo.release().at("S20"), want, "{path}: {content}");
        assert_eq!(repo.public().at("S20"), ("owner-only", 0));
    });
}

#[test]
fn a_zone_that_names_no_known_place_is_an_error_for_s20() {
    for zone in ["UTC", "Nowhere/Atlantis", "not a zone"] {
        let mut repo = fixture();
        repo.owner_machine();
        repo.pattern_file(NO_MATCH);
        repo.set("PUBLIC_READINESS_ZONE", zone);
        let r = repo.release();
        assert_eq!((r.code, r.at("S20")), (1, ("error", 0)), "{zone}");
    }
}

#[test]
fn s20_also_searches_the_place_terms_that_the_owner_gives_for_this_run() {
    let mut repo = fixture();
    repo.owner_machine();
    repo.pattern_file(NO_MATCH);
    let (town, region) = ("Zorgville", "Quux Valley");
    repo.planted.push(town.into());
    repo.planted.push(region.into());
    repo.write(
        "docs/notes.md",
        format!("the office in {}\n", town.to_uppercase()),
    );
    repo.write(
        "src/app.py",
        format!("AREA = '{}'\n", region.to_lowercase().replace(' ', "_")),
    );
    repo.commit();
    assert_eq!(repo.release().at("S20"), ("pass", 0));
    repo.set("PUBLIC_READINESS_PLACE_TERMS", format!("{town}, {region}"));
    let r = repo.release();
    assert_eq!((r.code, r.at("S20")), (1, ("fail", 2)));
    assert_eq!(repo.public().at("S20"), ("owner-only", 0));
    repo.set("PUBLIC_READINESS_PLACE_TERMS", format!("{town},ab"));
    assert_eq!(repo.release().at("S20"), ("error", 0));
}

#[test]
fn an_owner_place_term_matches_in_any_letter_case_with_other_alphabets_and_joined() {
    let mut repo = fixture();
    repo.owner_machine();
    repo.pattern_file(NO_MATCH);
    let (town, region, short) = ("Z\u{fc}rgstra\u{df}e", "\u{c5}ker Valley", "Zog");
    repo.planted.push(town.into());
    repo.planted.push(region.into());
    // The capital form of the last letters is two letters.
    repo.write(
        "docs/a.md",
        format!("the office in {}\n", town.to_uppercase()),
    );
    repo.write(
        "docs/b.md",
        format!("area {}\n", region.to_lowercase().replace(' ', "")),
    );
    // The owner's own short term, in any case.
    repo.write(
        "docs/c.md",
        format!(
            "near {} and {}\n",
            short.to_lowercase(),
            short.to_uppercase()
        ),
    );
    // Other words.
    repo.write("docs/d.md", format!("the {town}n list and the {short}s\n"));
    repo.commit();
    repo.set(
        "PUBLIC_READINESS_PLACE_TERMS",
        format!("{town}, {region}, {short}"),
    );
    let r = repo.release();
    assert_eq!((r.code, r.at("S20")), (1, ("fail", 3)));
}

#[test]
fn the_s20_note_says_where_the_zone_came_from() {
    let mut repo = fixture();
    repo.owner_machine();
    repo.pattern_file(NO_MATCH);
    let line = repo.line("S20", &["--release"]);
    assert!(line.contains("zone=env") && !line.contains(ZONE), "{line}");
    repo.unset("PUBLIC_READINESS_ZONE");
    repo.cli(Some(&format!(
        "echo 'timezone      {ZONE}      file      IANA time zone'\n"
    )));
    let line = repo.line("S20", &["--release"]);
    assert!(
        line.contains("zone=machine") && !line.contains(ZONE),
        "{line}"
    );
}

#[test]
fn s20_reads_the_zone_from_the_timezone_setting_of_the_cli() {
    let mut repo = fixture();
    repo.owner_machine();
    repo.pattern_file(NO_MATCH);
    repo.unset("PUBLIC_READINESS_ZONE");
    repo.cli(Some(&format!(
        "echo 'timezone      {ZONE}      file      IANA time zone'\n"
    )));
    repo.write("src/clock.py", format!("city = '{CITY}'\n"));
    repo.commit();
    assert_eq!(repo.release().at("S20"), ("fail", 1));
}

#[test]
fn a_failing_self_check_fails_s17_and_a_missing_one_is_an_error() {
    let repo = fixture();
    // The check runs in a copy of the release tree with a scratch HOME, not in the checkout.
    let probe = format!(
        "[ ! -e docs/journal ] && [ -e src/app.py ] && [ \"$HOME\" != \"{}\" ] && [ -d \"$HOME\" ] && git rev-parse --git-dir >/dev/null\n",
        repo.var("HOME").to_str().unwrap()
    );
    repo.script("scripts/check-docs.sh", &format!("#!/bin/sh\n{probe}"));
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S17")), (0, ("unmeasured", 0)));
    repo.script("scripts/check-docs.sh", "#!/bin/sh\nexit 1\n");
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S17")), (1, ("fail", 1)));
    repo.remove("scripts/check-docs.sh");
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S17")), (1, ("error", 1)));
}

#[test]
fn s17_gives_its_steps_scratch_settings_folders_and_kills_every_process_of_a_step_that_runs_too_long(
) {
    let mut repo = fixture();
    let config = repo.tmp.join("callers-config");
    let runtime = repo.tmp.join("callers-runtime");
    repo.set("XDG_CONFIG_HOME", config);
    repo.set("XDG_RUNTIME_DIR", runtime);
    let probe = "[ \"$XDG_CONFIG_HOME\" = \"$HOME/.config\" ] && [ \"$XDG_CACHE_HOME\" = \"$HOME/.cache\" ] && [ \"$XDG_DATA_HOME\" = \"$HOME/.local/share\" ] && [ \"$XDG_STATE_HOME\" = \"$HOME/.local/state\" ] && [ -z \"${XDG_RUNTIME_DIR:-}\" ]\n";
    repo.script("scripts/check-docs.sh", &format!("#!/bin/sh\n{probe}"));
    repo.commit();
    assert_eq!(repo.public().at("S17"), ("unmeasured", 0));
    // A step that leaves a job behind and never ends: the job must die with the step.
    let mark = repo.tmp.join("left-behind");
    let job = |seconds: u32, then: &str| {
        format!(
            "#!/bin/sh\n( sleep {seconds}; touch '{}' ) &\n{then}\n",
            mark.display()
        )
    };
    repo.script("scripts/check-docs.sh", &job(3, "sleep 60"));
    repo.commit();
    repo.set("PUBLIC_READINESS_STEP_SECONDS", "1");
    let r = repo.public();
    assert_eq!((r.code, r.at("S17")), (1, ("fail", 1)));
    thread::sleep(Duration::from_secs(4));
    assert!(!mark.exists());
    // A step that ends in time but leaves a job behind: the job dies too.
    repo.script("scripts/check-docs.sh", &job(2, "exit 0"));
    repo.commit();
    assert_eq!(repo.public().at("S17"), ("unmeasured", 0));
    thread::sleep(Duration::from_secs(3));
    assert!(!mark.exists());
    repo.set("PUBLIC_READINESS_STEP_SECONDS", "soon");
    assert_eq!(repo.public().at("S17"), ("error", 0));
}

#[test]
fn the_full_first_run_counts_each_failing_command_and_needs_all_of_them_in_the_tree() {
    let repo = fixture();
    let first = || repo.run(&["--first-run"]);
    assert_eq!(first().at("S17"), ("error", 3));
    repo.script("scripts/setup.sh", PASSING);
    repo.script("scripts/doctor.sh", "#!/bin/sh\nexit 1\n");
    repo.script("scripts/check.sh", "#!/bin/sh\n[ \"$1\" = fast ]\n");
    repo.commit();
    assert_eq!(first().at("S17"), ("fail", 1));
    repo.script("scripts/doctor.sh", PASSING);
    repo.commit();
    let r = first();
    assert_eq!((r.code, r.at("S17")), (0, ("pass", 0)));
}

#[test]
fn the_s17_scratch_copy_has_one_commit_by_a_scratch_identity_like_a_real_clone() {
    let repo = fixture();
    // A real clone always has a commit, and the fast gate's leak scan needs one.
    let probe = "git rev-parse --verify -q HEAD >/dev/null && [ \"$(git rev-list --count HEAD)\" = 1 ] && [ \"$(git log -1 --format=%an/%ae)\" = release-check/release-check@example.com ] && [ -z \"$(git status --porcelain)\" ]\n";
    repo.script("scripts/check-docs.sh", &format!("#!/bin/sh\n{probe}"));
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S17")), (0, ("unmeasured", 0)));
}

#[test]
fn the_s17_note_names_each_failing_command_by_place_and_script_and_never_its_output() {
    let repo = fixture();
    let said = "words-a-step-printed";
    repo.script("scripts/setup.sh", PASSING);
    repo.script(
        "scripts/doctor.sh",
        &format!("#!/bin/sh\necho {said}\necho {said} >&2\nexit 1\n"),
    );
    repo.script("scripts/check.sh", "#!/bin/sh\nexit 1\n");
    repo.commit();
    let r = repo.raw(&["--first-run"]);
    let stdout = text(&r.stdout);
    let line = stdout.lines().find(|l| l.starts_with("S17 ")).unwrap();
    let cells: Vec<_> = line.split_whitespace().collect();
    assert_eq!(cells[2..4], ["fail", "2"], "{line}");
    assert!(
        line.ends_with("(commands=4 failed=3:doctor.sh,4:check.sh)"),
        "{line}"
    );
    assert!(!stdout.contains(said) && !text(&r.stderr).contains(said));
    repo.script("scripts/doctor.sh", PASSING);
    repo.script("scripts/check.sh", PASSING);
    repo.script("scripts/check-docs.sh", "#!/bin/sh\nexit 1\n");
    repo.commit();
    let line = repo.line("S17", &[]);
    let cells: Vec<_> = line.split_whitespace().collect();
    assert_eq!(cells[2..4], ["fail", "1"], "{line}");
    assert!(
        line.ends_with("(commands=1 failed=1:check-docs.sh)"),
        "{line}"
    );
}

// S22. Each identifier is joined at run time, so S22 does not count this file on the real tree.

fn ip(parts: [u8; 4]) -> String {
    parts.map(|p| p.to_string()).join(".")
}
fn dot(parts: &[&str]) -> String {
    parts.join(".")
}
fn colon(parts: &[&str]) -> String {
    parts.join(":")
}
fn dash(parts: &[&str]) -> String {
    parts.join("-")
}
fn link_local() -> String {
    colon(&["fe80", "", "1c2d", "3e4f"])
}
fn device_id() -> String {
    dash(&["0f8fad5b", "d9cb", "469f", "a165", "70867728950e"])
}

fn identifiers() -> Vec<String> {
    let host = format!("zed-macbook-pro.{LOCAL}");
    let link = link_local();
    let card = ["a4", "83", "e7", "1b", "2c", "3d"];
    let bare = ["a483", "e71b2c3d"].concat();
    let mut all = vec![
        format!("ssh {host}"),
        format!("open http://{host}:8765/today"), // inside a URL, before a port
        format!("scp notes.txt zed@{host}:"),     // after `@`
        format!("The server is {host}."),         // before the final dot of a sentence
        format!("curl {host}/api/today"),         // before a path
        format!("ZED-MACBOOK-PRO.{} in capitals", LOCAL.to_uppercase()),
        format!("printer at {}", dot(&["printer", &["l", "an"].concat()])),
        format!("db at {}", dot(&["db", "corp", &["inter", "nal"].concat()])),
        format!("node {}", dot(&["zedbox", "tail9f3a2", "ts", "net"])),
        format!("router {}", dot(&["router", "home", "arpa"])),
        format!("host {} is the printer", ip([192, 168, 4, 27])),
        format!("peer {}", ip([10, 20, 30, 40])),
        format!("gateway {}", ip([172, 20, 1, 9])),
        format!("tailnet {}", ip([100, 101, 102, 103])), // carrier-grade NAT, 100.64/10
        format!("self-assigned {}", ip([169, 254, 17, 3])), // link-local
        format!("link {link}"),
        format!(
            "home {}",
            colon(&["2607", "f8b0", "4005", "80a", "", "200e"])
        ),
        format!("unique {}", colon(&["fd12", "3456", "789a", "1", "", "1"])),
        format!("card {}", colon(&card)),
        format!("card {}", dash(&card).to_uppercase()),
        format!("device {}", device_id()),
        format!("{LOADER} load com.{}corp.sample.watch", &HANDLE[..3]),
        // A label with another first word.
        format!(
            "{LOADER} load {}",
            dot(&["homebrew", &HANDLE[..3], "watch"])
        ),
        format!(
            "see ~/Library/LaunchAgents/{}",
            dot(&["zq", "sample", "watch", "plist"])
        ),
        ["posthog project ", "482913"].concat(),
        ["https://eu.example.invalid/dashboard/", "7719024"].concat(),
        ["account_id: ", "\"30881207\""].concat(),
        ["key ph", "c_", "Zk3mQ9xT7vB2nL5wR8yD"].concat(),
        ["tag G-", "ZK3MQ9XT7V"].concat(),
        ["call +1 416 ", "867 5309"].concat(),
        ["call (416) ", "867-5309"].concat(),
        [
            "see https://www.notion.so/Plan-",
            "0a1b2c3d4e5f60718293a4b5c6d7e8f9",
        ]
        .concat(),
        format!("The link is {link}."), // before the final dot of a sentence
        format!("inet6:{link} scope"),  // after a colon
        format!("nat {}", colon(&["64", "ff9b", "", "8.8.4.4"])), // with an IPv4 tail
        format!("ether:{}", colon(&card)),
        format!("card {}", dot(&["a483", "e71b", "2c3d"])), // the dotted form
        format!("hwaddr={bare}"),                           // bare, after a word for it
        format!("mac_address: \"{}\"", bare.to_uppercase()),
        format!("peer {}", dot(&["010", "20", "30", "40"])), // zero-padded octets
        format!("gateway {}", dot(&["172", "016", "1", "9"])),
        format!("tailnet {}", dot(&["100", "064", "1", "1"])),
        ["job com.", "Zed_Corp.Watch_1"].concat(), // capitals and underscores
    ];
    for first in ["app", "co", "ai", "uk"] {
        all.push(format!("job {}", dot(&[first, "zedcorp", "watch"])));
    }
    all.push(format!("ssh my-example.{LOCAL}")); // `example` is only a part of the label
    all.push(format!("ssh notexample.{LOCAL}"));
    // A log file of a job.
    for last in ["log", "err", "out"] {
        all.push(format!("job com.{}", dot(&["zzname", "sync", last])));
    }
    all.extend([
        ["job com.", "zzname.dev"].concat(), // the last word is a domain ending
        ["job io.", "zzname.net"].concat(),
        ["run com.", "zzname.sync(now)"].concat(), // before a bracket
        format!("{LOADER} load {}", dot(&["homebrew", "zz", "watch", "out"])),
        format!("cert for *.zzbox.{LOCAL}"), // after a dot
        format!("cert for {}", dot(&["*", "zznet-1234", "ts", "net"])),
        format!("flag -zzbox.{}", ["l", "an"].concat()), // after a hyphen
    ]);
    for after in ["-2", "_key", "(1)", ".1"] {
        all.push(format!("see zzbox.{LOCAL}{after}"));
    }
    all.extend([
        format!("card {}", colon(&["0", "1c", "b3", "9", "85", "15"])), // without leading zeros
        format!("MAC (en0): {bare}"),
        format!("mac {}", dot(&["1234", "5678", "9012"])), // digits only, after the word
        format!("link {link}_tag"),
        format!("link {link}(en0)"),
        format!("host {}", dot(&["0192", "168", "4", "27"])),
        [
            "see https://docs.google.com/document/d/",
            "1aZ9_kQ7mX2vB5nL8wR3yD6tG0hJ4pS-uEcFi",
            "/edit",
        ]
        .concat(),
    ]);
    all
}

fn not_identifiers() -> Vec<String> {
    let ones = colon(&["", "", "1"]);
    let docs6 = colon(&["2001", "db8", "", "1"]);
    vec![
        format!("lock = threading.{LOCAL}()"),
        format!("ssh mac.example.{LOCAL} and http://app.example.{LOCAL}:8765/"),
        format!("see settings.{LOCAL}.json and ~/.{LOCAL}/bin and .env.{LOCAL}"),
        "listen on 127.0.0.1 or 192.0.2.7 or 203.0.113.9".into(),
        // Next to the ranges, not in them.
        format!(
            "public {} and {} and {}",
            ip([100, 63, 255, 1]),
            ip([100, 128, 0, 1]),
            ip([169, 253, 1, 1])
        ),
        "version 10.2.3 and 1.10.0.12.5".into(),
        // Loopback and the documentation ranges.
        format!("listen on [{ones}] or {docs6} or {}", colon(&["3fff", "", "7"])),
        "at 12:30:45 the ratio 16:9:1 and std::fmt and f64::add(x) and dead::beef".into(),
        format!(
            "card {} or {} or {}",
            colon(&["00"; 6]),
            colon(&["ff"; 6]),
            colon(&["00", "00", "5e", "00", "53", "2a"])
        ),
        format!(
            "id {} or {}",
            dash(&[
                &"0".repeat(8),
                &"0".repeat(4),
                &"0".repeat(4),
                &"0".repeat(4),
                &format!("{}1", "0".repeat(11)),
            ]),
            dash(&[
                &"a".repeat(8),
                &"b".repeat(4),
                &"c".repeat(4),
                &"d".repeat(4),
                &"e".repeat(12),
            ])
        ),
        // The example of the UUID standard.
        format!(
            "id {}",
            dash(&["123e4567", "e89b", "12d3", "a456", "426614174000"])
        ),
        "bundle org.example.com and com.example.app.watch".into(),
        format!("{LOADER} list | grep x; os.path.join(a, b); see docs.github.com and settings.{LOCAL}.json and scripts/job.sample.sh"),
        "a.b.c is no label away from a launch line".into(),
        "call 415-555-0100 or +1 415 555 0142".into(),
        "sizes 375 768 1280".into(),
        "see https://docs.google.com/document/d/doc-prd-1/edit and https://docs.google.com/spreadsheets/d/<id>/edit".into(),
        "limit 2147483647 and stamp 1792407600".into(),
        "uid \"User\":\"65534\"".into(),
        // Twelve hex digits with no word for a card.
        ["commit ", "a483", "e71b2c3d and digest ", "A483", "E71B2C3D"].concat(),
        format!(
            "words {} and version {}",
            dot(&["dead", "beef", "cafe"]),
            dot(&["1234", "5678", "9012"])
        ),
        "open app.spec.ts and co.example.watch and com.zz.log".into(),
        format!("zone = calendar.{LOCAL}_tz() and settings.{LOCAL}.json and .env.{LOCAL}.example"),
        "ratio 1:2:3:4:5:6 and f64::add(x)".into(),
        format!("{LOADER} list; pytest.mark.parametrize(x)"),
        format!(
            "mapped {} and the range {docs6}.",
            colon(&["", "", "ffff", "192.0.2.9"])
        ),
        "version 010.2.3 and 172.015.1.9".into(),
    ]
}

#[test]
fn s22_scans_the_end_of_a_large_text_file() {
    let repo = fixture();
    // The recorded answers of the damaged inputs hold 5 MB in one file.
    let mut text = "read the handbook for next steps and record a trace here\n".repeat(110_000);
    text.push_str(&format!("{}\n", ip([10, 97, 23, 1])));
    repo.write("docs/long.md", text);
    repo.commit();
    assert_eq!(repo.public().at("S22"), ("fail", 1));
}

/// A tree with one planted identifier fails S22 with one finding.
fn one_identifier(repo: &Repo) {
    let r = repo.public();
    assert_eq!((r.code, r.at("S22")), (1, ("fail", 1)));
}

#[test]
fn a_machine_or_account_identifier_fails_s22() {
    let all = identifiers();
    assert_eq!(all.len(), 70);
    each_case(&all, |planted| {
        let mut repo = fixture();
        repo.planted.push(planted.clone());
        repo.write("docs/notes.md", format!("{planted}\n"));
        repo.commit();
        one_identifier(&repo);
    });
}

#[test]
fn s22_python_attribute_reference() {
    for plant_host in [false, true] {
        let mut repo = fixture();
        let attribute = format!("calendar.{LOCAL}_tz");
        let mut source = format!("saved = {attribute}\n{attribute} = replacement\n");
        if plant_host {
            let host = format!("calendar.{LOCAL}");
            repo.planted.push(host.clone());
            source += &format!("address = \"{host}\"\n");
        }
        repo.write("src/clock.py", source);
        repo.commit();
        let r = repo.public();
        let want = if plant_host { ("fail", 1) } else { ("pass", 0) };
        assert_eq!((r.at("S22"), r.code), (want, i32::from(plant_host)));
    }
}

#[test]
fn s22_keeps_host_prefix_in_python_text() {
    let mut repo = fixture();
    let host = format!("calendar.{LOCAL}");
    repo.planted.push(host.clone());
    repo.write(
        "src/clock.py",
        format!("address = \"{host}_tz\"  # {host}_tz\n"),
    );
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S22")), (1, ("fail", 2)));
}

#[test]
fn text_that_only_looks_like_an_identifier_passes_s22() {
    let repo = fixture();
    let all = not_identifiers();
    assert_eq!(all.len(), 27);
    let notes: String = all.iter().map(|line| format!("{line}\n")).collect();
    repo.write("docs/notes.md", notes);
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S22")), (0, ("pass", 0)));
}

#[test]
fn an_s22_allow_line_covers_one_exact_text_in_one_file_and_must_match_something() {
    let repo = fixture();
    let (base, host, absent) = (ip([10, 0, 0, 0]), ip([10, 9, 8, 7]), ip([10, 5, 5, 5]));
    repo.write(
        "docs/cards.md",
        format!("A private range starts at {base}, for example {host}.\n"),
    );
    repo.commit();
    assert_eq!(repo.public().at("S22"), ("fail", 2));
    let base_line = format!("S22 docs/cards.md ip:{base} the base address of a private range");
    repo.allow(&[&base_line]);
    assert_eq!(repo.public().at("S22"), ("fail", 1));
    // A line with no reason, and a line of the old shape with no file.
    for line in [
        format!("S22 docs/cards.md ip:{host}"),
        format!("S22 ip:{host} a reason"),
    ] {
        repo.allow(&[&base_line, &line]);
        assert_eq!(repo.public().at("S22"), ("error", 0));
    }
    let first = format!("S22 docs/cards.md ip:{base} a reason");
    let second = format!("S22 docs/cards.md ip:{host} a reason");
    let unused = format!("S22 docs/cards.md ip:{absent} a reason");
    repo.allow(&[&first, &second, &unused]);
    let r = repo.public();
    assert_eq!((r.code, r.at("S22")), (1, ("error", 1)));
    // The text is there, but not in that file.
    let elsewhere = format!("S22 docs/other.md ip:{host} a reason");
    repo.allow(&[&first, &second, &elsewhere]);
    assert_eq!(repo.public().at("S22"), ("error", 1));
    repo.allow(&[&first, &second]);
    let r = repo.public();
    assert_eq!(r.code, 0);
    r.all(&["S22", "S3"], ("pass", 0));
    // The same text in another file is not covered.
    repo.write("src/config.py", format!("HOST = '{host}'\n"));
    repo.commit();
    let r = repo.public();
    assert_eq!((r.code, r.at("S22")), (1, ("fail", 1)));
    // The hash of the text stands for the text, for a text that a secret scanner would flag in the allowlist.
    let hashed = |of: &str| {
        format!(
            "S22 src/config.py ip:sha256:{} a reason",
            hex_sha256(of.as_bytes())
        )
    };
    repo.allow(&[&first, &second, &hashed(&host)]);
    assert_eq!(repo.public().at("S22"), ("pass", 0));
    repo.allow(&[&first, &second, &hashed(&absent)]);
    assert_eq!(repo.public().at("S22"), ("error", 1));
}

#[test]
fn an_identifier_in_a_file_name_fails_s22() {
    for name in [
        format!("docs/hosts/zed-macbook-pro.{LOCAL}/notes.md"),
        format!("docs/{}/notes.md", ip([192, 168, 4, 27])),
        format!("docs/{}.json", device_id()),
    ] {
        let mut repo = fixture();
        repo.planted.push(name.clone());
        repo.write(&name, "clean\n");
        repo.commit();
        one_identifier(&repo);
    }
}

#[test]
fn s22_reads_the_allowlist_except_the_one_allowed_word_of_each_s22_line() {
    let mut repo = fixture();
    let (base, host) = (ip([10, 0, 0, 0]), ip([10, 9, 8, 7]));
    let name = format!("zed-macbook-pro.{LOCAL}");
    repo.planted.push(host.clone());
    repo.planted.push(name.clone());
    repo.write(
        "docs/cards.md",
        format!("A private range starts at {base}.\n"),
    );
    let good = format!("S22 docs/cards.md ip:{base} the base address of a private range");
    repo.allow(&[&good]);
    assert_eq!(repo.public().at("S22"), ("pass", 0));
    // A comment, a reason and an S3 path line are read like any other text.
    for line in [
        format!("# my box is {name}"),
        format!("S22 docs/cards.md ip:{base} the same as {host}"),
        format!("docs/{host}.md"),
    ] {
        let first = if line.starts_with('#') || !line.starts_with("S22") {
            good.as_str()
        } else {
            "# nothing"
        };
        repo.allow(&[first, &line]);
        let r = repo.public();
        assert_eq!((r.code, r.at("S22")), (1, ("fail", 1)), "{line}");
    }
}

#[test]
fn a_rule_line_with_two_spaces_or_a_tab_is_an_error_and_never_an_s3_path() {
    let lines = [
        "S22 docs/cards.md  ip:{base} a reason",
        "S22 docs/cards.md ip:{base}  a reason",
        "S22 docs/cards.md ip:{base} a\treason",
        "S22  docs/cards.md ip:{base} a reason",
        "S22\tdocs/cards.md ip:{base} a reason",
        "S10  rust:samplelib@1.0 MIT a reason",
        "S22",
    ];
    each_case(&lines, |line| {
        let repo = fixture();
        let base = ip([10, 0, 0, 0]);
        repo.write(
            "docs/cards.md",
            format!("A private range starts at {base}.\n"),
        );
        repo.allow(&[&line.replace("{base}", &base)]);
        let r = repo.public();
        assert_eq!(r.code, 1, "{line}");
        r.all(&["S3", "S22"], ("error", 0));
    });
}

#[test]
fn an_unexpected_failure_of_the_script_ends_with_status_2_and_one_summary_line() {
    let repo = fixture();
    repo.write(
        "Cargo.toml",
        "workspace.metadata.careerbrew = \"not a table\"\n",
    );
    repo.commit();
    for mode in [&[][..], &["--release"]] {
        let r = repo.raw(mode);
        let (stdout, stderr) = (text(&r.stdout), text(&r.stderr));
        assert_eq!(r.status.code(), Some(2));
        assert!(!stdout.contains("Traceback") && !stderr.contains("Traceback"));
        let last = stdout.lines().last().unwrap();
        assert!(
            last.starts_with("public-readiness: result=error ("),
            "{last}"
        );
    }
}

#[test]
fn indented_comments_and_waivers_are_read_from_the_allowlist() {
    let repo = fixture();
    repo.installed("samplelib", "GPL-3.0-only", "1.0");
    let allow = "  # a note\n\t#another\nCargo.toml  \nREADME.md  \n";
    repo.write(ALLOW, allow);
    repo.commit();
    assert_eq!(repo.public().at("S10"), ("fail", 1));

    repo.write(
        ALLOW,
        format!("{allow}  S10 rust:samplelib@1.0 GPL-3.0-only a reason\n"),
    );
    repo.commit();
    repo.public().all(&["S3", "S10", "S22"], ("pass", 0));
    assert!(repo.line("S10", &[]).contains("allowed=1"));
}

#[test]
fn the_wrapper_builds_for_the_host_when_a_cargo_target_is_set() {
    let mut repo = fixture();
    let expected = repo.stdout(&["--tree-hash"]);
    let native = repo.var("PUBLIC_READINESS_BIN");
    repo.set("FIXTURE_RELEASE_TREE", native);
    repo.unset("PUBLIC_READINESS_BIN");
    repo.set("CARGO_BUILD_TARGET", "fixture-cross-target");
    let target = repo.tmp.join("native-build");
    repo.set("CARGO_TARGET_DIR", target);
    repo.script(
        "tools/cargo",
        r#"#!/bin/sh
set -eu
test -z "${CARGO_BUILD_TARGET+x}"
mkdir -p "$CARGO_TARGET_DIR/debug"
ln -s "$FIXTURE_RELEASE_TREE" "$CARGO_TARGET_DIR/debug/release-tree"
"#,
    );
    let path = prefixed(&repo.root.join("tools"), &repo.var("PATH"));
    repo.set("PATH", path);
    assert_eq!(repo.stdout(&["--tree-hash"]), expected);
}

#[test]
fn an_input_that_cannot_be_read_ends_with_status_2_and_a_summary_line_not_a_traceback() {
    let mut repo = fixture();
    repo.owner_machine();
    repo.pattern_file(NO_MATCH);
    put(
        &repo.tmp.join("dotfiles/config/public-push-remotes.txt"),
        b"github.com/\xff\xfe broken\n",
        None,
    );
    let r = repo.raw(&["--release"]);
    assert_eq!(r.status.code(), Some(2));
    let stdout = text(&r.stdout);
    let last = stdout.lines().last().unwrap();
    assert!(
        last.starts_with("public-readiness: result=error ("),
        "{last}"
    );
    assert!(!text(&r.stderr).contains("Traceback"));
}

/// The scratch copy is deleted after S17, so the note keeps the gate's failed step names (fixed ids).
#[test]
fn a_failed_gate_in_the_first_run_names_its_failed_steps_and_nothing_it_printed() {
    let repo = fixture();
    repo.script("scripts/setup.sh", PASSING);
    repo.script("scripts/doctor.sh", PASSING);
    let events = [
        r#"{"event":"check.step","name":"lint","seconds":1,"ok":true}"#,
        r#"{"event":"check.step","name":"unit","seconds":9,"ok":false}"#,
        r#"{"event":"check.step","name":"Secret Words Here","seconds":1,"ok":false}"#,
        r#"{"event":"other","name":"leaks","ok":false}"#,
    ];
    let writes: String = events
        .iter()
        .map(|e| format!("echo '{e}' >> .metrics/events.jsonl\n"))
        .collect();
    repo.script(
        "scripts/check.sh",
        &format!("#!/bin/sh\nmkdir -p .metrics\n{writes}echo private-canary-output\nexit 1\n"),
    );
    repo.commit();
    let stdout = repo.stdout(&["--first-run"]);
    let line = stdout.lines().find(|l| l.starts_with("S17 ")).unwrap();
    assert!(line.contains("failed=4:check.sh(unit)"), "{line}");
    assert!(!stdout.contains("Secret") && !stdout.contains("private-canary-output"));
    assert!(!line.contains("leaks"), "{line}");
}

#[test]
fn a_damaged_gate_log_never_breaks_the_failed_step_names() {
    let repo = fixture();
    let good = "{\"event\": \"check.step\", \"ok\": false, \"name\": \"unit\"}\n";
    let bad: [(&str, Vec<u8>); 6] = [
        ("number", b"5\n".to_vec()),
        ("null", b"null\n".to_vec()),
        ("list", b"[1]\n".to_vec()),
        ("invalid-utf8", b"\xff\xfe\n".to_vec()),
        (
            "deep-nesting",
            [vec![b'['; 100_000], b"\n".to_vec()].concat(),
        ),
        (
            "partial-last-line",
            b"{\"event\": \"check.step\", \"ok\": false, \"name\": \"lint\"".to_vec(),
        ),
    ];
    for (id, line) in bad {
        let after = good.replace("unit", "types");
        let log = [good.as_bytes(), &line, after.as_bytes()].concat();
        let bytes = log.iter().map(|b| format!("\\{b:03o}")).collect::<String>();
        for path in ["scripts/setup.sh", "scripts/doctor.sh"] {
            repo.script(path, PASSING);
        }
        repo.script(
            "scripts/check.sh",
            &format!(
                "#!/bin/sh\nmkdir -p .metrics\nprintf '{bytes}' > .metrics/events.jsonl\nexit 1\n"
            ),
        );
        repo.commit();
        let result = repo.line("S17", &["--first-run"]);
        let expected = if id == "partial-last-line" {
            "(unit)"
        } else {
            "(unit+types)"
        };
        assert!(result.contains(expected), "{id}: {result}");
    }
}
