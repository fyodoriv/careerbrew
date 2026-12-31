//! The relay to the desktop daemon (`web/src/desktop/server.ts`). The daemon
//! listens only on a Unix socket in a folder that only the owner can open.
//! Each data root has its own socket and daemon, and every request names it.
//! This side sends a fixed set of operations built here: no command, path or
//! host id from the browser reaches it.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// macOS holds 104 bytes in a socket address, and the last one is a NUL.
const SOCKET_BYTES: usize = 103;

/// Names one data root by its real path, so a link or a relative spelling of
/// it reaches the same daemon. `target` in `web/src/desktop/work.ts` agrees.
fn root_id(root: &Path) -> Option<String> {
    let real = std::fs::canonicalize(root).ok()?;
    let mut id = format!("{:x}", Sha256::digest(real.as_os_str().as_bytes()));
    id.truncate(32);
    Some(id)
}

fn user() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

/// Where the daemon of one data root listens. A home folder too long for a
/// socket address uses a private folder under `/tmp`.
fn location(home: &Path, id: &str) -> PathBuf {
    let name = format!("p4-{}.sock", &id[..16]);
    let path = home.join(".local/state/careerbrew/desktop").join(&name);
    if path.as_os_str().len() <= SOCKET_BYTES {
        return path;
    }
    PathBuf::from(format!("/tmp/careerbrew-desktop-{}", user())).join(name)
}

/// The socket, when the folder and the socket belong to this user alone.
fn socket(path: PathBuf) -> Option<PathBuf> {
    let meta = std::fs::symlink_metadata(path.parent()?).ok()?;
    if !meta.is_dir() || meta.uid() != user() || meta.mode() & 0o077 != 0 {
        return None;
    }
    let meta = std::fs::symlink_metadata(&path).ok()?;
    (meta.file_type().is_socket() && meta.uid() == user()).then_some(path)
}

/// One request line, one reply line, to the daemon of this data root only.
/// `None` when no trusted daemon answers.
pub(crate) fn ask(home: &Path, root: &Path, request: &Value) -> Option<Value> {
    let id = root_id(root)?;
    let mut stream = UnixStream::connect(socket(location(home, &id))?).ok()?;
    let mut request = request.clone();
    request["root"] = id.into();
    // A focus or a terminal request can run several host commands.
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .ok()?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .ok()?;
    stream.write_all(format!("{request}\n").as_bytes()).ok()?;
    let mut reply = Vec::new();
    stream.take(1 << 20).read_to_end(&mut reply).ok()?;
    serde_json::from_slice(&reply).ok()
}

fn hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The shape of an exercise id.
fn exercise_id(text: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    text.len() <= 96
        && text.bytes().next().is_some_and(plain)
        && text.bytes().all(|b| plain(b) || b == b'_' || b == b'-')
}

/// A tab's pairing secret: 32 random bytes in hex.
pub(crate) fn tab_secret(text: &str) -> bool {
    hex(text, 64)
}

/// The daemon request for a signed-in route, or `None` for a bad one. A work
/// computer asks only for general practice, never the current lesson.
pub(crate) fn request(path: &str, body: &[u8], corporate: bool) -> Option<Value> {
    let body: Value = serde_json::from_slice(body).ok()?;
    let field = |name: &str| {
        body.get(name)
            .and_then(Value::as_str)
            .filter(|text| hex(text, 32))
    };
    match path {
        "/api/desktop/sessions" => Some(json!({"op": "list"})),
        "/api/desktop/focus" => Some(json!({"op": "focus", "key": field("key")?})),
        "/api/desktop/vim" => {
            let mut request = json!({
                "op": "vim",
                "window": field("window").unwrap_or(""),
                "general": corporate,
            });
            // The exercise the page shows. The daemon only compares it with
            // the current one: it never chooses what to open.
            if let Some(expected) = body.get("expected") {
                request["expected"] = expected.as_str().filter(|id| exercise_id(id))?.into();
            }
            Some(request)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    #[test]
    fn only_fixed_operations_with_opaque_keys_are_built() {
        let key = "a".repeat(32);
        let body = json!({"key": key, "op": "approve", "command": "x"}).to_string();
        assert_eq!(
            request("/api/desktop/focus", body.as_bytes(), false),
            Some(json!({"op": "focus", "key": key}))
        );
        for bad in ["{}", r#"{"key":"../x"}"#, "not json"] {
            assert_eq!(request("/api/desktop/focus", bad.as_bytes(), false), None);
        }
        for path in ["/api/desktop/approve", "/api/desktop/track", "/api/desktop"] {
            assert_eq!(request(path, b"{}", false), None);
        }
        assert_eq!(
            request("/api/desktop/vim", br#"{"general":false}"#, true),
            Some(json!({"op": "vim", "window": "", "general": true}))
        );
        assert_eq!(
            request("/api/desktop/vim", br#"{"expected":"two-sum"}"#, false),
            Some(json!({"op": "vim", "window": "", "general": false, "expected": "two-sum"}))
        );
        for bad in [r#""../x""#, r#""-x""#, r#""""#, "1", "null"] {
            let body = format!(r#"{{"expected":{bad}}}"#);
            assert_eq!(request("/api/desktop/vim", body.as_bytes(), false), None);
        }
        assert!(tab_secret(&"0f".repeat(32)));
        assert!(!tab_secret(&"0F".repeat(32)));
        assert!(!tab_secret("abc"));
    }

    fn listen(home: &Path, root: &Path) -> UnixListener {
        let path = location(home, &root_id(root).unwrap());
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir).unwrap();
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let _ = std::fs::remove_file(&path);
        UnixListener::bind(path).unwrap()
    }

    /// One accepted request, answered with ok.
    fn answer(listener: UnixListener) -> std::thread::JoinHandle<Value> {
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            stream.write_all(b"{\"ok\":true}\n").unwrap();
            serde_json::from_str(&line).unwrap()
        })
    }

    #[test]
    fn a_folder_others_can_open_is_not_trusted() {
        // Short, so the socket stays under this home and not in the shared folder.
        let home = tempfile::tempdir_in("/tmp").unwrap();
        let root = home.path();
        assert_eq!(ask(home.path(), root, &json!({"op": "list"})), None);
        let listener = listen(home.path(), root);
        let path = location(home.path(), &root_id(root).unwrap());
        let mode = |bits| {
            let dir = path.parent().unwrap();
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(bits)).unwrap();
        };
        mode(0o755);
        assert_eq!(socket(path.clone()), None);
        mode(0o700);
        let server = answer(listener);
        assert_eq!(
            ask(home.path(), root, &json!({"op": "list", "root": "forged"})),
            Some(json!({"ok": true}))
        );
        assert_eq!(
            server.join().unwrap(),
            json!({"op": "list", "root": root_id(root).unwrap()})
        );
    }

    #[test]
    fn each_data_root_has_its_own_daemon_under_one_home() {
        let home = tempfile::tempdir_in("/tmp").unwrap();
        let (a, b) = (home.path().join("a"), home.path().join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let link = home.path().join("link");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        assert_eq!(root_id(&link), root_id(&a));
        assert_eq!(root_id(&b.join("../a")), root_id(&a));
        assert_ne!(root_id(&a), root_id(&b));
        assert_eq!(root_id(&home.path().join("missing")), None);
        // Only the daemon of the first root runs: the second gets nothing.
        let server = answer(listen(home.path(), &a));
        assert_eq!(ask(home.path(), &b, &json!({"op": "list"})), None);
        assert!(ask(home.path(), &link, &json!({"op": "list"})).is_some());
        assert_eq!(server.join().unwrap()["root"], json!(root_id(&a).unwrap()));
    }

    #[test]
    fn a_long_home_folder_still_fits_a_socket_address() {
        let id = "0123456789abcdef".repeat(2);
        let short = location(Path::new("/h/a"), &id);
        assert!(short.starts_with("/h/a/.local/state/careerbrew/desktop"));
        let long = location(Path::new(&format!("/h/{}", "a".repeat(100))), &id);
        assert!(long.starts_with(format!("/tmp/careerbrew-desktop-{}", user())));
        assert!(long.as_os_str().len() <= SOCKET_BYTES);
    }
}
