//! scripts/build-native.sh, run in a made-up checkout with a fake rustc and cargo.
//! Each case is bash under `set -eux`, so a failed command is the last one in the trace. Use one
//! command per check, and `[ ... ]` for "not": `set -e` skips `! command` and all but the end of `&&`.
#![cfg(unix)]
mod common;
#[path = "common/update_checkout.rs"]
mod update_checkout;

use common::{base, fake_tools, restore, strict, with_env, Setup, BIN};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

// A temporary HOME with `checkout/` and the fake `tools/`. The fake cargo puts its output under
// CARGO_TARGET_DIR/<--target>, as cargo does. Marker files in HOME make the download or build fail,
// produce nothing, or change the source while it runs.
const SETUP: &str = r##"set -euo pipefail
mkdir -p tools checkout/scripts checkout/crates/cbcli/src; cd checkout
for name in checksum.sh build-native.sh publish-native.sh input-key.sh rust-readiness.sh rust-shipped-crates.txt install.sh install-launcher.sh telemetry-install.sh native-program.sh; do cp "$REPO/scripts/$name" scripts/; done
cp "$REPO/rust-toolchain.toml" .
listed="$(sed -n '/^sources=(/,/)$/p' scripts/build-native.sh | tr '\n' ' ')"; listed="${listed#*(}"
for name in ${listed%%)*}; do
    if [ -d "$REPO/$name" ]; then mkdir -p "$name"; elif [ ! -e "$name" ]; then mkdir -p "$(dirname "$name")"; : >"$name"; fi
done
: >crates/cbcli/Cargo.toml; : >crates/cbcli/src/lib.rs; git init -q
pin="$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)"; echo "$pin" >"$HOME/pin"
tool() { printf '#!/bin/sh\n%s\n' "$2" >"$HOME/tools/$1"; chmod +x "$HOME/tools/$1"; }
tool rustc 'pin="$(cat "$HOME/pin")"; case "$1" in -Vv|-vV) echo "release: $pin"; echo "host: fixture-host" ;; *) echo "rustc $pin (fixture)" ;; esac'
tool rustfmt "echo 'rustfmt 1'"; tool clippy-driver "echo 'clippy 1'"
tool cargo 'case "$1" in --version) echo "cargo $(cat "$HOME/pin") (fixture)" ;;
fetch) echo "$*" >>"$HOME/fetches"; [ ! -f "$HOME/no-network" ] || exit 101 ;;
build) case "$*" in *" --bin scan_cache") mkdir -p target/fixture-host/debug; cp "$HOME/selector" target/fixture-host/debug/scan_cache; exit ;; esac
  echo build >>"$HOME/builds"
  if [ -f "$HOME/pause" ]; then
    touch "$HOME/building"
    for i in $(seq 100); do
      [ ! -e "$HOME/pause" ] && break
      /bin/sleep 0.05
    done
  fi
  [ ! -f "$HOME/break-build" ] || exit 101
  [ ! -f "$HOME/no-output" ] || exit 0
  [ ! -f "$HOME/pull-during-build" ] || echo pulled >>"$HOME/checkout/Cargo.lock"
  while [ "$1" != --target ]; do shift; done; mkdir -p "$CARGO_TARGET_DIR/$2/release"
  printf "#!/bin/sh\necho built\n" >"$CARGO_TARGET_DIR/$2/release/careerbrew-native"
  chmod +x "$CARGO_TARGET_DIR/$2/release/careerbrew-native" ;; esac'
tool uv 'exit 0'
P=target/release/careerbrew-native
build() { bash scripts/build-native.sh "$@"; }
old() { rc=0; build --check || rc=$?; [ "$rc" = 1 ]; }
pull() { echo changed >>Cargo.lock; }
old_rust() { tool rustc 'case "$1" in -Vv) echo "release: 1.0.0" ;; *) echo "rustc 1.0.0 (fixture)" ;; esac'; }
says() { rc=0; out="$(build)" || rc=$?; [ "$rc" = "$1" ]; grep -qF -- "$2" <<<"$out"; }
builds() { [ "$(grep -c . "$HOME/builds")" = "$1" ]; }
no_partial_file() { [ -z "$(find target -name '.careerbrew-native.*')" ]; }
install() {
    tool uv 'exit 0'; tool stub 'exit 0'
    out="$(CAREERBREW_BIN="$HOME/tools/stub" HW_ARCH=x86_64 bash scripts/install.sh --role corporate)"
    last="$(tail -n 1 <<<"$out")"
}
set -x
"##;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

#[test]
fn shellcheck_reads_publication_in_the_builders_context() {
    // -x follows sources. -a reports warnings inside them too.
    let status = Command::new("shellcheck")
        .current_dir(repo())
        .args(["-ax", "--severity=warning", "scripts/build-native.sh"])
        .status()
        .expect("install ShellCheck to lint the native builder");
    assert!(status.success(), "shellcheck failed: {status}");
}

fn env(home: &Path) -> [(&'static str, String); 4] {
    let (home, repo) = (home.display().to_string(), repo().display().to_string());
    let path = format!("{home}/tools:/usr/bin:/bin");
    [
        ("PATH", path),
        ("HOME", home),
        ("REPO", repo),
        ("GIT_CONFIG_NOSYSTEM", "1".into()),
    ]
}

fn shell(case: &str) -> tempfile::TempDir {
    fixture(case, false)
}

fn fixture(case: &str, compile_selector: bool) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    if compile_selector {
        let built = Command::new("bash")
            .current_dir(repo())
            .args(["scripts/build-native.sh", "--scan-selector"])
            .env("XDG_CACHE_HOME", temp.path())
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        fs::copy(
            String::from_utf8(built.stdout).unwrap().trim(),
            temp.path().join("selector"),
        )
        .unwrap();
    }
    let mut command = Command::new("bash");
    command
        .args(["-c", &format!("{SETUP}{case}")])
        .current_dir(temp.path());
    let out = command.env_clear().envs(env(temp.path())).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    temp
}

#[test]
fn a_whole_program_is_put_in_place_and_a_current_one_is_left_alone() {
    shell(
        r#"
        old; build  # no program yet, then one
        [ ! $P -ef target/native-build/fixture-host/release/careerbrew-native ]  # a copy, never cargo's file
        no_partial_file; build --check
        touch -t 210001010000 Cargo.lock  # a new time, the same content
        ln $P "$HOME/first"; old_rust  # a machine with no usable cargo keeps a current program
        build; builds 1; [ $P -ef "$HOME/first" ]"#,
    );
}

#[test]
fn the_libraries_of_the_doctor_checks_are_downloaded_and_tried_again() {
    shell(
        r#"
        touch "$HOME/no-network"; says 0 'run: cargo fetch --locked'
        build --check  # a failed download never costs the program
        rm "$HOME/no-network"
        for run in repairs nothing; do out="$(build)"; [ -z "$(grep 'cargo fetch' <<<"$out")" ]; done
        [ "$(cat "$HOME/fetches")" = "$(printf 'fetch --locked\n%.0s' 1 2)" ]; builds 1
        pull; build  # a new Cargo.lock is downloaded again
        [ "$(cat "$HOME/fetches")" = "$(printf 'fetch --locked\n%.0s' 1 2 3)" ]"#,
    );
}

#[test]
fn work_stays_native_during_a_failed_rebuild_and_retry() {
    shell(
        r#"
        build
        printf '#!/bin/sh\necho "prior $*"\n' >"$P"
        bash "$REPO/scripts/install-launcher.sh" --native "$PWD"
        cli="$HOME/.local/bin/careerbrew"
        [ "$("$cli" work brief)" = 'prior work brief' ]
        # Observe the launcher inside compilation, with no timing assumptions.
        mv "$HOME/tools/cargo" "$HOME/tools/compiler"
        tool cargo 'if [ "$1" = build ]; then
          "$HOME/.local/bin/careerbrew" day start --update-only --json >"$HOME/start"
          "$HOME/.local/bin/careerbrew" work brief >"$HOME/brief"
        fi
        exec "$HOME/tools/compiler" "$@"'
        during() {
          [ "$(cat "$HOME/start")" = 'prior day start --update-only --json' ]
          [ "$(cat "$HOME/brief")" = 'prior work brief' ]
          rm "$HOME/start" "$HOME/brief"
        }
        pull; touch "$HOME/break-build"
        says 1 'native program build failed'
        during; old
        [ "$("$cli" work brief)" = 'prior work brief' ]
        rm "$HOME/break-build"
        build; during; build --check
        [ "$("$cli" work brief)" = built ]"#,
    );
}

#[test]
fn a_changed_file_with_an_old_time_is_old_and_compiled_again() {
    shell(
        r#"
        build; pull
        touch -t 200001010000 crates/cbcli/src/lib.rs Cargo.lock; touch -t 200101010000 "$HOME/later"
        old; build
        [ crates/cbcli/src/lib.rs -nt "$HOME/later" ]  # a new time, so cargo compiles the crate
        build --check; builds 2"#,
    );
}

#[test]
fn a_missing_input_or_key_means_old() {
    shell(
        r#"
        build; mv $P.key "$HOME/key"; old; mv "$HOME/key" $P.key; build --check
        rm Cargo.lock; old"#,
    );
}

#[test]
fn a_stopped_build_leaves_the_installed_program_and_key() {
    shell(
        r#"
        build; pull; ln "$P" "$HOME/previous"; key=$(cat "$P.key")
        mv "$HOME/tools/cargo" "$HOME/tools/compiler"
        tool cargo 'if [ "$1" = build ]; then
          owner=$(readlink target/native-build.lock)
          [ "$PPID" = "${owner%%:*}" ] && kill -TERM "$PPID"
          exit 1
        fi
        exec "$HOME/tools/compiler" "$@"'
        rc=0; build || rc=$?
        [ "$rc" = 143 ]; [ ! -L target/native-build.lock ]
        [ "$P" -ef "$HOME/previous" ]; [ "$(cat "$P.key")" = "$key" ]; old
        [ "$("$P" work brief)" = built ]"#,
    );
}

#[test]
fn a_source_change_keeps_the_program_and_reports_it() {
    shell(
        r#"
        build; pull; ln "$P" "$HOME/previous"; key=$(cat "$P.key")
        touch "$HOME/pull-during-build"; says 1 'changed during the build'
        [ "$P" -ef "$HOME/previous" ]; [ "$(cat "$P.key")" = "$key" ]; old
        [ "$("$P" work brief)" = built ]
        grep -qF 'the program you have stays' <<<"$out""#,
    );
}

#[test]
fn a_failed_rebuild_warns_if_the_installed_program_cannot_start() {
    shell(
        r#"
        build; pull; printf '#!/bin/sh\nexit 1\n' >"$P"
        cp "$P" "$HOME/broken"; touch "$HOME/break-build"
        says 1 'installed program cannot start'
        cmp "$P" "$HOME/broken"; old"#,
    );
}

#[test]
fn a_source_that_changes_during_the_build_is_not_published() {
    shell(
        r#"
        touch "$HOME/pull-during-build"; says 1 'changed during the build'; [ ! -e $P ]"#,
    );
}

#[test]
fn a_build_target_setting_cannot_move_the_program() {
    shell(
        r#"
        export CARGO_BUILD_TARGET=some-other-target; build; [ -x $P ]; build --check"#,
    );
}

#[test]
fn a_build_that_leaves_no_program_is_not_a_success() {
    shell(
        r#"
        touch "$HOME/no-output"; says 1 'no program that runs'; [ ! -e $P.key ]"#,
    );
}

#[test]
fn a_failed_final_start_restores_the_previous_program() {
    shell(
        r##"
        build
        pull
        tool cp 'case "$2" in */.careerbrew-native.*) printf "#!/bin/sh\nexit 1\n" >"$2"; chmod +x "$2"; exit 0 ;; esac
exec /bin/cp "$@"'
        says 1 'no program that runs'
        [ "$($P --version)" = built ]
        old"##,
    );
}

#[test]
fn a_failed_copy_leaves_no_partial_file() {
    shell(
        r#"
        tool cp 'case "$2" in */.careerbrew-native.*) printf half >"$2"; exit 1 ;; esac
exec /bin/cp "$@"'
        says 1 ''; no_partial_file; [ ! -e $P ]"#,
    );
}

#[test]
fn a_late_helper_failure_preserves_the_previous_program_set() {
    shell(
        r#"
        export LC_ALL=C
        rm "$HOME/tools/uv"
        build; pull
        helper=careerbrew-sponsors-count
        tool "$helper" 'echo new'
        cp "$HOME/tools/$helper" target/native-build/fixture-host/release/
        echo old >"target/release/$helper"
        ln "$P" "$HOME/previous"
        key=$(cat "$P.key")
        tool cp 'case "$1" in */careerbrew-sponsors-count) echo partial >"$2"; exit 1 ;; esac
exec /bin/cp "$@"'
        says 1 'cannot write'
        [ "$P" -ef "$HOME/previous" ]
        [ "$(cat "$P.key")" = "$key" ]
        [ "$(cat "target/release/$helper")" = old ]
        [ -z "$(find target/release -name '.*' -o -name '*.previous.*')" ]"#,
    );
}

#[test]
fn a_failed_lock_creation_stops_with_disk_space_advice() {
    use wait_timeout::ChildExt;
    let temp = tempfile::tempdir().unwrap();
    let mut child = Command::new("bash")
        .args([
            "-c",
            &format!("{SETUP}set +x\ntool ln 'echo \"ln: No space left on device\" >&2; exit 1'\nexec bash scripts/build-native.sh"),
        ])
        .current_dir(temp.path())
        .env_clear()
        .envs(env(temp.path()))
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    if child
        .wait_timeout(std::time::Duration::from_secs(5))
        .unwrap()
        .is_none()
    {
        let _ = child.kill();
        let _ = child.wait();
        panic!("lock creation did not stop within five seconds");
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout)
        .contains("ln: No space left on device\nFree disk space"));
}

#[test]
fn a_live_lock_is_reported_once_and_never_stolen() {
    shell(
        r#"
        mkdir target
        ln -s "$PPID" target/native-build.lock
        # Advance the build shell's clock instead of waiting half an hour.
        sleep() { SECONDS=$((SECONDS + 600)); [ "$SECONDS" -lt 2400 ] || exit 91; }
        export -f sleep
        rc=0; build >wait.log 2>&1 || rc=$?
        [ "$rc" = 1 ]
        [ "$(grep -c "PID $PPID.*target/native-build.lock" wait.log)" = 1 ]
        grep -q '30 minutes' wait.log
        grep -q 'If no build is running, remove target/native-build.lock and target/native-build.lock.recover' wait.log
        [ "$(readlink target/native-build.lock)" = "$PPID" ]"#,
    );
}

#[test]
fn cargo_run_reuses_the_target_directory_unless_cross_compiling() {
    shell(
        r#"
        cp "$REPO/scripts/native.sh" scripts/
        export CI=true CARGO_TARGET_DIR="$HOME/shared target"
        tool cargo '[ "$1" = run ] && [ "$CARGO_TARGET_DIR" = "$HOME/shared target" ] || exit 90
            case " $* " in
              *" --target-dir "*) exit 91 ;;
              *" --target fixture-host "*) echo host ;;
              *" --target "*) exit 92 ;;
              *) echo default ;;
            esac'
        run() { bash scripts/native.sh privacy scan --staged; }
        [ "$(run)" = default ]
        [ "$(CARGO_BUILD_TARGET=another-target run)" = host ]
        [ "$(CARGO_BUILD_TARGET=fixture-host run)" = default ]
        mkdir -p .cargo
        printf '[build]\ntarget-dir = "other"\n' >.cargo/config.toml
        [ "$(run)" = default ]
        echo 'target = "another-target"' >>.cargo/config.toml
        [ "$(run)" = host ]
        rm .cargo/config.toml
        mkdir -p "$HOME/.cargo"
        echo 'build.target = "another-target"' >"$HOME/.cargo/config"
        [ "$(run)" = host ]"#,
    );
}

#[test]
fn selector_never_caches_an_old_debug_program_for_a_cross_target() {
    shell(
        r#"
        mkdir -p crates/setup/src/bin target/debug
        touch crates/setup/Cargo.toml crates/setup/src/bin/scan_cache.rs
        echo old >target/debug/scan_cache
        tool cargo 'case " $* " in
          *" --target fixture-host "*) dir=target/fixture-host/debug ;;
          *) dir=target/$CARGO_BUILD_TARGET/debug ;;
        esac
        mkdir -p "$dir"; echo fresh >"$dir/scan_cache"'
        selected=$(CARGO_BUILD_TARGET=another-target build --scan-selector)
        [ "$(cat "$selected")" = fresh ]"#,
    );
}

#[test]
fn two_publishers_build_once_and_clear_stale_state() {
    shell(
        r#"
        mkdir -p target/release/.publish.99999999
        ln -s 99999999 target/native-build.lock
        tool ps 'exit 1'
        tool sleep 'touch "$HOME/waiting"; exec /bin/sleep "$@"'
        touch "$HOME/pause"
        build & first=$!
        for i in $(seq 100); do [ ! -e "$HOME/building" ] || break; /bin/sleep 0.05; done
        [ -e "$HOME/building" ]
        rm -f "$HOME/waiting"
        build & second=$!
        for i in $(seq 100); do [ ! -e "$HOME/waiting" ] || break; /bin/sleep 0.02; done
        rm "$HOME/pause"
        wait "$first"; wait "$second"
        builds 1; build --check
        [ -e "$HOME/waiting" ]
        [ ! -L target/native-build.lock ]
        [ ! -e target/release/.publish.99999999 ]
        [ "$(cat target/libraries.key)" = "$(shasum <Cargo.lock)" ]"#,
    );
}

#[test]
fn a_failed_rename_rolls_back_the_cli_and_key() {
    shell(
        r#"
        build; pull; ln "$P" "$HOME/previous"; key=$(cat "$P.key")
        tool mv 'case "$3" in */careerbrew-native.key) exit 1 ;; esac
exec /bin/mv "$@"'
        says 1 'cannot write'
        [ "$P" -ef "$HOME/previous" ]
        [ "$(cat "$P.key")" = "$key" ]
        no_partial_file"#,
    );
}

#[test]
fn a_program_that_fails_only_after_rename_restores_the_previous_set() {
    shell(
        r##"
        build; pull; ln "$P" "$HOME/previous"; key=$(cat "$P.key")
        tool mv 'if [ "$3" = target/release/careerbrew-native ] && [ "${2##*/}" != careerbrew-native ]; then
            printf "#!/bin/sh\nexit 1\n" >"$2"
        fi
        exec /bin/mv "$@"'
        says 1 'no program that runs'
        [ "$P" -ef "$HOME/previous" ]
        [ "$(cat "$P.key")" = "$key" ]
        no_partial_file"##,
    );
}

// Root can write a read-only folder, so there is nothing to see then.
#[test]
fn a_read_only_folder_is_reported_with_its_fix() {
    shell(
        r#"
        build; pull; chmod 500 target/release
        if ! touch target/release/probe; then
            says 1 'chmod u+w target/release' 2>"$HOME/err"
            grep -qi 'denied' "$HOME/err"  # the real error is printed too
        fi
        chmod 755 target/release"#,
    );
}

#[test]
fn a_failed_build_keeps_the_program_even_with_uv() {
    shell(
        r#"
        build; touch "$HOME/break-build"; pull; says 1 'the program you have stays'; [ -x $P ]
        rm "$HOME/break-build"; build; [ ! -e $P.old ]"#,
    );
}

#[test]
fn the_wrong_rust_is_one_line_with_both_versions_and_its_own_exit() {
    shell(
        r#"
        build; cp "$P" "$HOME/installed"; old_rust; pull; says 3 "pins Rust $pin, found 1.0.0"
        [ "$(grep -c . <<<"$out")" = 1 ]; grep -qF 'run scripts/build-native.sh from the checkout' <<<"$out"; cmp "$P" "$HOME/installed""#,
    );
}

/// Without uv no Python answers, so a failed build keeps the program (#2251).
#[test]
fn without_uv_a_failed_build_keeps_the_program() {
    shell(
        r#"
        [ -z "$(command -v uv)" ] || rm "$HOME/tools/uv"
        build; : >"$HOME/break-build"; pull; says 1 "the program you have stays"; [ -x $P ]; [ ! -e $P.old ]"#,
    );
}

#[test]
fn install_builds_the_program_with_the_pinned_rust() {
    shell(
        r#"
        install; [ -x $P ]; [ -z "$(grep 'run scripts/build-native.sh' <<<"$last")" ]"#,
    );
}

#[test]
fn install_says_what_is_missing_with_an_old_rust() {
    shell(
        r#"
        old_rust; install; [ ! -e $P ]; grep -q 'run scripts/build-native.sh' <<<"$last""#,
    );
}

#[test]
fn documented_commands_reach_the_expected_tools() {
    shell(
        r#"
        # Pass the example as words to a stub. Never evaluate Markdown as shell code.
        tool careerbrew 'case " $* " in
          *" --github-api https://github.example.com/api/v3 "*) exit 0 ;;
          *) exit 1 ;;
        esac'
        read -ra args < <(grep '^careerbrew plugin new ' "$REPO/docs/corporate-machine.md")
        [ "${args[0]}" = careerbrew ]
        "$HOME/tools/careerbrew" "${args[@]:1}"
        tool gh '[ "$*" = "workflow run ci.yml --ref <branch> -f part=native-cli -f suites=all" ]'
        read -ra args < <(sed -n '/^### Run the whole part/,/^### Quick runs/p' "$REPO/docs/ci.md" | grep '^gh .* part=native-cli ')
        [ "${args[0]}" = gh ]
        "$HOME/tools/gh" "${args[@]:1}"
        cd "$REPO"
        tool cargo 'echo "$*" >> "$HOME/tests"; echo "test result: ok. 1 passed"'
        read -ra args < <(grep '^| Several related test files' docs/agent-commands.md | cut -d'`' -f2)
        [ "${args[0]}" = scripts/native-suites.sh ]
        scripts/native-suites.sh "${args[@]:1}"
        grep -q -- '--test step_registry ' "$HOME/tests"
        grep -q -- ' -- step_report_html::' "$HOME/tests"
        grep '^| Run only some gate steps' docs/agent-commands.md |
            grep -Fq '`CHECK_STEPS="web-unit exercises" scripts/check.sh`'
        "#,
    );
}

#[test]
fn the_guides_give_the_same_time_limit() {
    shell(
        r#"
        cd "$REPO"
        for path in skills/careerbrew-work-day/tracks.md skills/careerbrew-work-day/SKILL.md docs/corporate-machine.md; do
            grep -q 'up to 30 minutes' "$path"; [ -z "$(grep '10 minutes' "$path")" ]
        done"#,
    );
}

/// A new person has no SSH key and no pinned Rust (#3188): the Quickstart is the install line that
/// the top of the README gives.
#[test]
fn the_quickstart_needs_no_ssh_key_and_no_pinned_rust() {
    let readme = std::fs::read_to_string(repo().join("README.md")).unwrap();
    let quickstart = readme.split("## Quickstart").nth(1).unwrap();
    let block = quickstart.split("```").nth(1).unwrap();
    let line = block.strip_prefix("bash\n").unwrap().trim();
    assert!(
        line.contains("git clone https://github.com/")
            && line.contains("/careerbrew.git")
            && line.contains("scripts/install.sh")
            && !line.contains("git@")
            && !line.contains("scripts/setup.sh"),
        "{line}"
    );
    assert_eq!(
        readme.matches(line).count(),
        2,
        "one install line, shown twice"
    );
}

/// The launcher holds the checkout path as shell text (#3188): a quote in the path must not end it.
#[test]
fn a_checkout_path_with_an_apostrophe_gives_a_working_launcher() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let checkout = home.join("it's a $HOME checkout");
    std::fs::create_dir(&checkout).unwrap();
    std::fs::create_dir_all(checkout.join("target/release")).unwrap();
    std::os::unix::fs::symlink(
        "/bin/echo",
        checkout.join("target/release/careerbrew-native"),
    )
    .unwrap();
    let run = |program: &Path, args: &[&std::ffi::OsStr]| {
        let out = Command::new(program)
            .args(args)
            .env_clear()
            .envs(env(&home))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let script = repo().join("scripts/install-launcher.sh");
    run(
        Path::new("/bin/bash"),
        &[script.as_os_str(), checkout.as_os_str()],
    );
    let out = run(&home.join(".local/bin/careerbrew"), &["where".as_ref()]);
    assert_eq!(out, format!("{}\n", checkout.display()));
}

/// The daily refresh after a pull runs the script through `preflight::repair_detail`. That the later
/// repairs still run, and that a failure is retried, is proven in step_rust28b.rs.
#[test]
fn the_daily_refresh_rebuilds_or_says_which_rust_it_found() {
    for (old, pulled) in [(false, "build; pull"), (true, "build; pull; old_rust")] {
        let temp = shell(pulled);
        let mut argv = vec!["/usr/bin/env".to_owned(), "-i".to_owned()];
        argv.extend(env(temp.path()).map(|(name, value)| format!("{name}={value}")));
        argv.extend(["bash".to_owned(), "scripts/build-native.sh".to_owned()]);
        let root = temp.path().join("checkout");
        let program = root.join("target/release/careerbrew-native");
        let previous = fs::read(&program).unwrap();
        let (ok, detail) = careerbrew_setup::preflight::repair_detail(&argv, &root, &[]);
        let current = fs::read(&program).unwrap();
        if old {
            assert_eq!(current, previous, "{detail}");
            assert!(detail.contains("run scripts/build-native.sh"), "{detail}");
            assert!(detail.contains("bin directory on PATH"), "{detail}");
        }
        assert_eq!(
            (ok, detail.contains("found 1.0.0")),
            (!old, old),
            "{detail}"
        );
    }
}

fn entries(folder: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .map(|entry| entry.unwrap().path())
}

#[test]
fn local_scans_still_work_without_rust_or_a_writable_cache() {
    shell(
        r#"
        mkdir -p crates/{setup,vault,policy,purevec,sources}/src crates/cbcli/registry
        touch crates/cbcli/build.rs crates/{setup,vault,policy,purevec,sources}/Cargo.toml
        mkdir -p crates/setup/src/bin
        cp "$REPO/crates/setup/src/bin/scan_cache.rs" crates/setup/src/bin/
        cp "$REPO/scripts/native.sh" scripts/
        scan() { bash scripts/native.sh privacy scan --staged; }
        # A regular file blocks cache creation even as root.
        touch "$HOME/blocked"
        mkdir -p target/release
        touch "$P.release"
        git add scripts crates
        git -c user.name=fixture -c user.email=test@example.com commit -qm initial
        XDG_CACHE_HOME="$HOME/blocked" build
        [ ! -e "$P.release" ] && [ -s "$P.commit" ] || exit 1
        [ -s target/libraries.key ]
        [ "$(XDG_CACHE_HOME="$HOME/blocked" scan)" = built ]
        [ "$(scan)" = built ]
        builds 1
        # A matching source key alone cannot bless a replacement program.
        cp "$P" "$HOME/download"
        echo 'exit 0' >>"$P"
        tool cargo 'exit 94'
        if XDG_CACHE_HOME="$HOME/blocked" scan; then exit 1; fi
        mv "$HOME/download" "$P"
        rm "$P.key" "$P.scan"
        touch "$P.release"
        tool rustc 'exit 93'
        [ "$(scan)" = built ]
    "#,
    );
}

#[test]
fn a_linked_checkout_runs_only_its_own_verified_scanner() {
    fixture(
        r#"
        mkdir -p crates/{setup,vault,policy,purevec,sources,teacher}/src crates/cbcli/registry
        touch crates/{setup,vault,policy,purevec,sources,teacher}/{Cargo.toml,src/lib.rs}
        touch crates/setup/src/leak_check.rs crates/cbcli/{build.rs,registry/registry.json}
        mkdir -p crates/setup/src/bin
        cp "$REPO/crates/setup/src/bin/scan_cache.rs" crates/setup/src/bin/
        cp "$REPO/scripts/native.sh" scripts/
        git add .
        git -c user.name=fixture -c user.email=test@example.com commit -qm initial
        git worktree add --detach "$HOME/linked"
        build
        builds 1
        # Git omits empty directories. Restore the fixture-only release inputs.
        cd "$HOME/linked"
        for name in ${listed%%)*}; do
            if [ -d "$REPO/$name" ]; then mkdir -p "$name"; fi
        done
        tool rustc '[ "$1" = -vV ] || exit 93; echo "host: fixture-host"'
        tool cargo 'case "$*" in *" --bin scan_cache") mkdir -p target/fixture-host/debug; cp "$HOME/selector" target/fixture-host/debug/scan_cache; exit ;; esac
            echo build >>"$HOME/builds"
            case "$*" in *" --target fixture-host "*) ;; *) exit 92 ;; esac
            if [ "$1" = run ]; then echo hosted; exit 0; fi
            [ ! -f "$HOME/break-build" ] || exit 101
            mkdir -p target/fixture-host/debug
            cp "$HOME/tools/scanner" target/fixture-host/debug/careerbrew-scan'
        tool scanner 'if [ "$1" = --version ]; then [ ! -f "$HOME/bad-version" ]; exit; fi
            [ "$CAREERBREW_NATIVE_REPO" = "$PWD" ] || exit 9
            echo "$*"
            if [ -f "$HOME/slow" ]; then
                touch "$HOME/started-$$"
                while [ ! -f "$HOME/go" ]; do sleep 0.1; done
            fi
            exit "${SCAN_STATUS:-0}"'
        scan() { CARGO_BUILD_TARGET=another-target bash scripts/native.sh privacy scan --staged; }
        cache="$HOME/.cache/careerbrew/leak-check"
        mkdir -p "$cache"
        touch "$cache/.run-99999999" "$cache/.build-99999999" "$cache/.run-$$"
        # The full program of the main checkout never scans for this one (#3179).
        [ "$(scan)" = "privacy scan --staged" ]
        builds 2
        [ ! -e "$cache/.run-99999999" ]
        [ ! -e "$cache/.build-99999999" ]
        [ -e "$cache/.run-$$" ]
        if [ "$(uname -s)" = Linux ]; then
            mkdir "$HOME/gnu"
            ln -s /bin/kill "$HOME/gnu/kill"
            for tool in bash dirname uname find xargs sort cut sha256sum; do
                ln -s "$(command -v "$tool")" "$HOME/gnu/$tool"
            done
            CAREERBREW_NATIVE_REPO="$PWD" PATH="$HOME/gnu" "$HOME/selector" "$cache" privacy scan --staged
        fi
        echo edit >>crates/teacher/src/lib.rs
        echo edit >>crates/cbcli/src/lib.rs  # a command change builds nothing (#3179)
        start=$SECONDS
        [ "$(scan)" = "privacy scan --staged" ]
        [ "$((SECONDS-start))" -lt 5 ]
        builds 2
        echo edit >>crates/setup/src/leak_check.rs
        [ "$(scan)" = "privacy scan --staged" ]
        builds 3
        rc=0; SCAN_STATUS=64 scan || rc=$?
        [ "$rc" = 64 ]
        builds 3
        cp "$HOME/checkout/$P" "$cache/$(build --scan-key).bin"
        [ "$(scan)" = "privacy scan --staged" ]
        builds 4
        for i in 1 2 3; do echo "$i" >>Cargo.lock; scan; done
        builds 7
        set -- "$cache"/*.bin
        [ "$#" = 3 ]
        git restore Cargo.lock crates/setup/src/leak_check.rs
        [ "$(scan)" = "privacy scan --staged" ]
        builds 8  # the first saved program was one of the oldest
        echo damaged >>"$cache/$(build --scan-key).bin"
        [ "$(scan)" = "privacy scan --staged" ]
        builds 9
        build_marker="$(scan)"
        [ "$build_marker" = "privacy scan --staged" ]
        builds 9
        touch "$HOME/bad-version" "$HOME/break-build"
        if scan; then exit 1; fi
        builds 10
        rm "$HOME/bad-version" "$HOME/break-build"
        [ "$(CI=true scan)" = hosted ]
        builds 11
        # The same host check covers the full program after an unfinished scan.
        [ "$(SCAN_STATUS=75 scan)" = "$(printf 'privacy scan --staged\nhosted')" ]
        builds 12
        # A scan that waits builds nothing again, and does not wait for a scan.
        echo edit >>crates/setup/src/leak_check.rs
        touch "$HOME/slow"
        scan & one=$!
        scan & two=$!
        for i in $(seq 100); do
            set -- "$HOME"/started-*
            [ "$#" = 2 ] && break
            sleep 0.1
        done
        touch "$HOME/go"
        [ "$#" = 2 ]
        wait "$one"
        wait "$two"
        builds 13
    "#,
        true,
    );
}

#[test]
fn scanner_key_covers_terms_plugins_storage_and_settings_but_no_command() {
    let inputs = [
        "Cargo.lock",
        "Cargo.toml",
        "rust-toolchain.toml",
        "crates/setup/src/bin/careerbrew-scan.rs",
        "crates/setup/src/scan.rs",
        "crates/setup/src/entry.rs",
        "crates/setup/src/leak_check.rs",
        "crates/setup/src/redaction.rs",
        "crates/setup/src/plugins.rs",
        "crates/setup/src/team_settings.rs",
        "crates/vault/src/checkout.rs",
        "knowledge/curricula/ai-engineering/areas.yaml",
        "crates/vault/src/store.rs",
        "crates/vault/src/settings.rs",
        "crates/policy/src/canary.rs",
        "crates/policy/src/outputs.rs",
        "crates/purevec/src/settings.rs",
    ];
    // A new local dependency of the step or its libraries must also affect
    // the real key, even if the named regression cases above stay unchanged.
    let root = repo();
    let step = ["scan.rs", "bin/careerbrew-scan.rs"]
        .map(|file| fs::read_to_string(root.join("crates/setup/src").join(file)).unwrap())
        .concat();
    let mut pending: Vec<String> = regex::Regex::new(r"careerbrew_(\w+)::")
        .unwrap()
        .captures_iter(&step)
        .map(|m| m[1].to_owned())
        .collect();
    let mut libraries = std::collections::BTreeSet::new();
    while let Some(name) = pending.pop() {
        if !libraries.insert(format!("crates/{name}/src/lib.rs")) {
            continue;
        }
        let manifest = fs::read_to_string(root.join(format!("crates/{name}/Cargo.toml"))).unwrap();
        let manifest: toml::Table = toml::from_str(&manifest).unwrap();
        if let Some(deps) = manifest.get("dependencies").and_then(toml::Value::as_table) {
            pending.extend(deps.values().filter_map(|dep| {
                Some(dep.get("path")?.as_str()?.strip_prefix("../")?.to_owned())
            }));
        }
    }
    assert!(libraries.contains("crates/vault/src/lib.rs"));
    let files = inputs
        .into_iter()
        .chain(libraries.iter().map(String::as_str))
        .collect::<Vec<_>>();
    for input in &files {
        assert!(root.join(input).is_file(), "{input}");
    }
    shell(&format!(
        r#"
        mkdir -p crates/{{setup,vault,policy,purevec,sources,teacher}}/src crates/cbcli/registry
        touch crates/{{setup,vault,policy,purevec,sources,teacher}}/Cargo.toml
        for file in {files}; do mkdir -p "$(dirname "$file")"; touch "$file"; done
        key=$(build --scan-key)
        [ -n "$key" ]
        for file in {files} crates/setup/Cargo.toml crates/setup/src/new.rs; do
            echo change >>"$file"
            next=$(build --scan-key)
            [ "$key" != "$next" ]
            key=$next
        done
        for file in crates/teacher/src/lib.rs crates/sources/src/lib.rs \
            crates/cbcli/src/lib.rs crates/cbcli/src/steps/rust04.rs config/native-routes.txt; do
            mkdir -p "$(dirname "$file")"
            echo unrelated >>"$file"
            [ "$key" = "$(build --scan-key)" ]
        done
        rm crates/vault/Cargo.toml  # a missing input is named
        rc=0; out="$(build --scan-key 2>&1)" || rc=$?
        [ "$rc" != 0 ]
        grep -qF "scan key: crates/vault/Cargo.toml is missing" <<<"$out"
    "#,
        files = files.join(" ")
    ));
}

#[test]
fn check_looks_at_every_file_a_crate_embeds() {
    let root = repo();
    let script = fs::read_to_string(root.join("scripts/build-native.sh")).unwrap();
    let after = script.split_once("sources=(").unwrap().1;
    let listed: Vec<&str> = after[..after.find(')').unwrap()]
        .split_whitespace()
        .collect();
    assert!(
        listed.iter().all(|entry| root.join(entry).exists()),
        "a missing input makes it old"
    );
    let pattern = regex::Regex::new(r#"include_(?:str|bytes)!\(\s*"([^"]+)""#).unwrap();
    let mut files: Vec<PathBuf> = entries(&root.join("crates"))
        .map(|m| m.join("src"))
        .collect();
    let mut embedded = Vec::new();
    while let Some(source) = files.pop() {
        if source.extension().is_none_or(|ext| ext != "rs") {
            files.extend(entries(&source));
            continue;
        }
        for found in pattern.captures_iter(&fs::read_to_string(&source).unwrap()) {
            let target = source
                .parent()
                .unwrap()
                .join(&found[1])
                .canonicalize()
                .unwrap();
            embedded.push(target.strip_prefix(&root).unwrap().to_owned());
        }
    }
    embedded.retain(|path| !path.starts_with("crates"));
    assert!(!embedded.is_empty(), "the scan finds the embedded files");
    embedded.retain(|path| !listed.iter().any(|entry| path.starts_with(entry)));
    assert!(
        embedded.is_empty(),
        "add to sources= in scripts/build-native.sh: {embedded:?}"
    );
}

/// The daily refresh (`day start --update-only`) after a pull: the build runs,
/// a failed one does not stop the later repairs, and only a good one is recent.
#[test]
fn the_daily_refresh_builds_again_and_the_later_repairs_still_run() {
    strict("2026-11-20T09:00:00");
    for (id, old) in [("map-refresh-pinned", false), ("map-refresh-old", true)] {
        let mut h = common::prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[("settings.yaml", "timezone: Etc/UTC\n"), (".plaintext", "")],
        });
        // git: a current checkout on main with nothing to merge.
        let git = r#"while [ "$1" = -C ]; do shift 2; done
case "$*" in
"rev-parse --show-toplevel") echo "$FAKE_TOP" ;;
"rev-parse --short=12 HEAD") echo 111111111111 ;;
"symbolic-ref --quiet --short HEAD") echo main ;;
"rev-parse --abbrev-ref --symbolic-full-name @{u}") echo origin/main ;;
"status --porcelain --untracked-files=no") ;;
"status --porcelain=v2 --branch --untracked-files=no") printf '# branch.oid 1111111111111111111111111111111111111111\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +0 -0\n' ;;
"fetch --quiet --no-tags") ;;
"rev-list --left-right --count HEAD...@{u}") printf '0\t0\n' ;;
*) exit 1 ;;
esac"#;
        // `--check` says the program is old; the build fails only with an old Rust.
        let outcome = if old {
            "echo 'this checkout pins Rust 9.9.9, found 1.0.0'; exit 3"
        } else {
            "exit 0"
        };
        let build = format!(
            "[ \"$1\" = scripts/native-program.sh ] || exit 0\n[ \"$2\" != --check ] || exit 1\n{outcome}"
        );
        fake_tools(&mut h, &[("git", git), ("uv", "exit 0"), ("bash", &build)]);
        let bin = h._dir.path().join("launcher-bin");
        fs::create_dir_all(&bin).unwrap();
        let launcher = bin.join("careerbrew");
        let text = "#!/bin/sh\n# careerbrew launcher, written by scripts/install-launcher.sh\n";
        fs::write(&launcher, text).unwrap();
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
        update_checkout::linked_checkout(&mut h, &repo(), true);
        with_env(&mut h, "CAREERBREW_BIN_DIR", &bin.display().to_string());
        restore(&h);
        let mut command = Command::new(BIN);
        base(&mut command, &h);
        command.args(["day", "start", "--update-only", "--json"]);
        let done = command.output().unwrap();
        assert!(done.status.success(), "{id}: {done:?}");
        let report: serde_json::Value = serde_json::from_slice(&done.stdout).unwrap();
        assert_eq!(report["ok"], true, "{id}: {report}");
        let repairs = report["repairs"].as_array().unwrap();
        let checks: Vec<&str> = repairs
            .iter()
            .map(|row| row["check"].as_str().unwrap())
            .collect();
        let want = ["native program", "web pages", "launcher", "plugins"];
        assert_eq!(checks[..4], want, "{id}");
        assert_eq!(repairs[0]["ok"], !old, "{id}: {report}");
        let detail = repairs[0]["detail"].as_str().unwrap_or_default();
        assert_eq!(detail.contains("found 1.0.0"), old, "{id}: {detail}");
        let recent = h.data.join("work/update-success.json").exists();
        assert_eq!(recent, !old, "{id}");
        if old {
            // Intentional difference from Python. A failed rebuild leaves only the native executable.
            let previous = h
                ._dir
                .path()
                .join("checkout/target/release/careerbrew-native");
            fs::create_dir_all(previous.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink("/bin/true", &previous).unwrap();
            let mut cmd = Command::new(BIN);
            base(&mut cmd, &h);
            let result = cmd.args(["update", "--force"]).output().unwrap();
            let shown = String::from_utf8(result.stdout).unwrap();
            assert!(result.status.success(), "{shown}");
            assert!(shown.contains("previous native executable"), "{shown}");
            assert!(shown.contains("scripts/native-program.sh"), "{shown}");
            assert!(!shown.contains("on Python"), "{shown}");
            assert!(previous.is_file());
        }
    }
}

#[test]
fn a_reused_pid_does_not_hold_the_build_lock() {
    shell(
        r#"
        mkdir target
        ln -s "$PPID:ThuJan100:00:001970" target/native-build.lock
        tool ps 'echo "Tue Dec 29 12:00:00 2026"'
        sleep() { exit 91; }
        export -f sleep
        build
        builds 1
        [ ! -L target/native-build.lock ]
        # Legacy PID-only lock predates the live process.
        ln -s "$PPID" target/native-build.lock
        touch -h -t 200001010000 target/native-build.lock
        pull
        build
        builds 2
        [ ! -L target/native-build.lock ]"#,
    );
}
