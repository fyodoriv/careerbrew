//! The day start home of the `day run` cases: a fake git, uv and bash, a
//! ready launcher and no Python behind the native binary.
use crate::common::*;

/// A fake git: careerbrew's own checkout (`FAKE_TOP`, origin `FAKE_URL`),
/// and a second one at `FAKE_OTHER` (origin `FAKE_OTHER_URL`), told apart
/// by the `-C` folder. Both are current; any other git call fails.
const GIT: &str = r#"dir=""
while [ "$1" = -C ]; do dir="$2"; shift 2; done
top="$FAKE_TOP"; url="$FAKE_URL"
if [ -n "$FAKE_OTHER" ]; then
  case "$dir" in "$FAKE_OTHER"|"$FAKE_OTHER"/*) top="$FAKE_OTHER"; url="$FAKE_OTHER_URL" ;; esac
fi
case "$*" in
"rev-parse --show-toplevel") echo "$top" ;;
"config --get remote.origin.url") if [ -n "$url" ]; then echo "$url"; else exit 1; fi ;;
"rev-parse --short=12 HEAD") echo 111111111111 ;;
"symbolic-ref --quiet --short HEAD") echo main ;;
"rev-parse --abbrev-ref --symbolic-full-name @{u}") echo origin/main ;;
"status --porcelain --untracked-files=no") : ;;
"fetch --quiet --no-tags") exit 0 ;;
"rev-list --left-right --count HEAD...@{u}") printf '0\t0\n' ;;
*) exit 1 ;;
esac"#;

/// Puts the synthetic tools and the launcher into a prepared home.
pub fn day_tools(h: &mut Home) {
    use std::os::unix::fs::PermissionsExt;
    // Check preflight with the same synthetic PATH on both hosts.
    h.path = "/nonexistent".into();
    fake_tools(
        h,
        &[
            ("git", GIT),
            ("uv", "exit 0"),
            ("bash", "exit 0"),
            ("true", "exit 0"),
            ("sed", "echo GNU"),
            ("sh", r#"exec /bin/sh "$@""#),
        ],
    );
    let bin = h._dir.path().join("launcher-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let launcher = bin.join("careerbrew");
    std::fs::write(
        &launcher,
        "#!/bin/sh\n# careerbrew launcher, written by scripts/install-launcher.sh\n",
    )
    .unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
    let top = repo().display().to_string();
    h.aliases.push((top.clone(), "<repo>"));
    native_checkout(h);
    with_env(h, "FAKE_TOP", &top);
    with_env(h, "FAKE_URL", "git@github.com:synth-owner/careerbrew.git");
    with_env(h, "CAREERBREW_BIN_DIR", &bin.display().to_string());
    with_env(h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
}
