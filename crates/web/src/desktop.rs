//! The relay to the desktop daemon (`web/src/desktop/server.ts`). The daemon
//! listens only on a Unix socket in a folder that only the owner can open.
//! This side sends a fixed set of operations built here: no command, path or
//! host id from the browser reaches it.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The daemon folder under a home folder.
fn folder(home: &Path) -> PathBuf {
    home.join(".local/state/careerbrew/desktop")
}

/// The socket, when the folder and the socket belong to this user alone.
fn socket(home: &Path) -> Option<PathBuf> {
    // SAFETY: geteuid has no preconditions and cannot fail.
    let me = unsafe { libc::geteuid() };
    let dir = folder(home);
    let meta = std::fs::symlink_metadata(&dir).ok()?;
    if !meta.is_dir() || meta.uid() != me || meta.mode() & 0o077 != 0 {
        return None;
    }
    let path = dir.join("panel-v2.sock");
    let meta = std::fs::symlink_metadata(&path).ok()?;
    (meta.file_type().is_socket() && meta.uid() == me).then_some(path)
}

/// One request line, one reply line. `None` when no trusted daemon answers.
pub(crate) fn ask(home: &Path, request: &Value) -> Option<Value> {
    let mut stream = UnixStream::connect(socket(home)?).ok()?;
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
        "/api/desktop/vim" => Some(json!({
            "op": "vim",
            "window": field("window").unwrap_or(""),
            "general": corporate,
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(tab_secret(&"0f".repeat(32)));
        assert!(!tab_secret(&"0F".repeat(32)));
        assert!(!tab_secret("abc"));
    }

    #[test]
    fn a_folder_others_can_open_is_not_trusted() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(ask(home.path(), &json!({"op": "list"})), None);
        let dir = folder(home.path());
        std::fs::create_dir_all(&dir).unwrap();
        let listener = UnixListener::bind(dir.join("panel-v2.sock")).unwrap();
        let mode = |bits| {
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(bits)).unwrap();
        };
        mode(0o755);
        assert_eq!(socket(home.path()), None);
        mode(0o700);
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = [0; 14];
            stream.read_exact(&mut line).unwrap();
            stream.write_all(b"{\"ok\":true}\n").unwrap();
        });
        assert_eq!(
            ask(home.path(), &json!({"op": "list"})),
            Some(json!({"ok": true}))
        );
        server.join().unwrap();
    }
}
