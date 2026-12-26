//! Check cleanup of real children started by the browser repair fixture.
//! Node provides the process-local fault injection and identity observations.
#[path = "support/browser.rs"]
mod browser;
use browser::{command, root, run};
use serde_json::{json, Value};
use std::{fs, os::unix::fs::PermissionsExt};

const LAUNCHER: &str = r##"#!/bin/bash
printf '%s\n' "$$" > launcher.pid
# The synthetic child can outlive its launcher during the early-exit
# control. Stop only when the owning Node test worker itself is gone.
# Node passes its PID before spawn. PPID can already be the reaper if
# the worker crashed before this detached shell started.
: "${FIXTURE_WORKER:?}"
for server_port do :; done
export FIXTURE_PORT="$server_port"
if [ "$FIXTURE_START_MODE" = resist ]; then trap '' TERM; fi
node -e '
  if (process.env.FIXTURE_START_MODE === "resist") process.on("SIGTERM", () => {});
  const owner = Number(process.env.FIXTURE_WORKER);
  const fs = require("node:fs");
  let announced = false;
  setInterval(() => {
    try { process.kill(owner, 0); }
    catch (error) { if (error.code === "ESRCH") process.exit(0); else throw error; }
    // The worker can exit as soon as this line is received. Check its
    // lifetime at least once before signalling readiness.
    if (!announced && process.env.FIXTURE_START_MODE !== "exit" &&
        fs.existsSync("fixture-home") && fs.existsSync("child.pid")) {
      announced = true;
      console.log("careerbrew web app: http://127.0.0.1:" + process.env.FIXTURE_PORT + "/");
    }
  }, 100);
' &
printf '%s\n' "$!" > child.pid
printf '%s\n' "$HOME" > fixture-home
if [ "$FIXTURE_START_MODE" = exit ]; then exit 1; fi
wait
"##;
const LOAD: &str = r##"

import { existsSync, readFileSync, rmSync, writeFileSync, writeSync } from 'node:fs';
import { createRequire, syncBuiltinESMExports } from 'node:module';
import { dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';
const [source, repo, mode, variant] = process.argv.slice(1);
process.env.FIXTURE_WORKER = String(process.pid);

const ts = createRequire(source)('typescript');
const file = join(repo, 'diagnostic-fixture.mjs');
writeFileSync(file, ts.transpileModule(readFileSync(source, 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 },
}).outputText);
"##;
const STOP: &str = r##"
const { repairServer } = await import(pathToFileURL(file));
const alive = (pid) => {
  try { process.kill(pid, 0); return true; }
  catch (error) { if (error.code === 'ESRCH') return false; throw error; }
};
const gone = async (pid) => {
  const until = Date.now() + 2000;
  while (alive(pid) && Date.now() < until) await new Promise((resolve) => setTimeout(resolve, 20));
  return !alive(pid);
};
let fixture, child;
try {
  try { fixture = await repairServer(repo); }
  catch (error) { if (mode !== 'exit' || !error.message.startsWith('synthetic repair server exited 1:')) throw error; }

  child = Number(readFileSync(join(repo, 'child.pid'), 'utf8'));
  if (fixture) await fixture.stop();
  const absent = await gone(child);
  const home = readFileSync(join(repo, 'fixture-home'), 'utf8').trim();
  console.log(JSON.stringify({ started: Boolean(fixture), absent, scratch: existsSync(dirname(home)) }));
} finally {
  if (!child && existsSync(join(repo, 'child.pid'))) child = Number(readFileSync(join(repo, 'child.pid'), 'utf8'));
  if (child && alive(child)) { process.kill(child, 'SIGKILL'); await gone(child); }
  await fixture?.stop();
}
"##;
const DIAGNOSE: &str = r##"
const primary = Object.assign(new Error('synthetic cleanup error'), { code: variant === 'other-error' ? 'EACCES' : variant === 'absent' ? 'ESRCH' : 'EPERM' });
const realKill = process.kill.bind(process);
const childProcess = createRequire(import.meta.url)('node:child_process');
const realSnapshot = childProcess.spawnSync;
const realSpawn = childProcess.spawn;
const filesystem = createRequire(import.meta.url)('node:fs');
const realWrite = filesystem.writeSync;
const realStat = filesystem.statSync;
const executableStat = realStat(process.execPath);
const expectedWorker = { node: process.versions.node, executable: { device: executableStat.dev, inode: executableStat.ino } };
filesystem.statSync = (...args) => {
  if (armed && variant === 'identity-error' && args[0] === process.execPath) throw new Error('synthetic-identity-canary-4827');
  if (armed && variant === 'identity-malformed' && args[0] === process.execPath) return { ...realStat(...args), ino: NaN };
  return realStat(...args);
};
const sinkError = Object.assign(new Error('synthetic diagnostic sink failure'), { code: 'EIO' });
let snapshotArgs, armed = false, group, snapshots = 0, refusals = 0, sinkAttempts = 0, attemptedDiagnostic, launcherExit, termSent = false;
process.kill = (pid, signal) => {
  if (armed && pid < 0 && signal === 0 && (variant !== 'transient' || refusals++ < 3)) throw primary;
  if (armed && pid < 0 && signal === 'SIGTERM') group = -pid;
  const result = realKill(pid, signal);
  if (armed && pid < 0 && signal === 'SIGTERM') termSent = true;
  return result;
};
filesystem.writeSync = (fd, ...args) => {
  if (armed && variant === 'sink-error' && fd === 2 && typeof args[0] === 'string' && args[0].startsWith('repair-fixture-cleanup: ')) {
    sinkAttempts++;
    attemptedDiagnostic = JSON.parse(args[0].slice('repair-fixture-cleanup: '.length));
    throw sinkError;
  }
  return realWrite(fd, ...args);
};
childProcess.spawn = (...args) => {
  const child = realSpawn(...args);
  if (variant === 'sink-error' && args[0] === join(repo, 'tests/e2e/repair-server.sh')) {
    child.once('exit', (code, signal) => { launcherExit = { pid: child.pid, code, signal }; });
  }
  return child;
};
childProcess.spawnSync = (...args) => {
  if (!armed || args[0] !== 'ps') return realSnapshot(...args);
  snapshotArgs = args[1];
  snapshots++;
  const uid = process.getuid();
  const foreign = `${group} ${group} ${uid + 1} Z\n`;
  let stdout = foreign;
  if (variant === 'malformed' || variant === 'canary') stdout = 'synthetic-rejection-canary-4827\n' + foreign;
  if (variant === 'canary') stdout += `${group} ${group} ${uid} synthetic-rejection-canary-4827\n`;
  if (variant === 'live') stdout = `${group} ${group} ${uid} S\n`;
  if (variant.startsWith('codec:')) stdout = `${group} ${group} ${uid + 1} ${variant.slice('codec:'.length)}\n`;
  if (variant === 'oversize') stdout = Array.from({ length: 2000 }, (_, i) => `${900000 + i} ${900000 + i} ${uid} S\n`).join('') + foreign;
  return { status: variant === 'ps-error' ? null : variant === 'ps-status' ? 3 : 0,
    error: variant === 'ps-error' ? Object.assign(new Error('synthetic-rejection-canary-4827'), { code: 'ETIMEDOUT' }) : undefined,
    signal: null, stdout, stderr: 'synthetic-rejection-canary-4827' };
};
syncBuiltinESMExports();
const { repairServer } = await import(pathToFileURL(file));
const fixture = await repairServer(repo, undefined, variant === 'transient' ? 3000 : 100);
const child = Number(readFileSync(join(repo, 'child.pid'), 'utf8'));
const home = readFileSync(join(repo, 'fixture-home'), 'utf8').trim();
let caught;
try {
  armed = true;
  try { await fixture.stop(); } catch (error) { caught = error; }
} finally {
  armed = false;
  process.kill = realKill;
  childProcess.spawnSync = realSnapshot;
  childProcess.spawn = realSpawn;
  filesystem.writeSync = realWrite;
  filesystem.statSync = realStat;
  syncBuiltinESMExports();
}
const absenceChecks = [];
for (const pid of [child, group]) {
  const until = Date.now() + 2000;
  let alive, lastErrno;
  do {
    try { realKill(pid, 0); alive = true; }
    catch (error) { if (error.code !== 'ESRCH') throw error; alive = false; lastErrno = error.code; }
    if (alive) await new Promise((resolve) => setTimeout(resolve, 20));
  } while (alive && Date.now() < until);
  if (alive) lastErrno = 'alive';
  absenceChecks.push({ pid, errno: lastErrno });
}
if (existsSync(dirname(home))) rmSync(dirname(home), { recursive: true });
console.log(JSON.stringify({ group, snapshotArgs, reason: attemptedDiagnostic?.reason, expected_worker: expectedWorker, same_primary: ['absent', 'transient'].includes(variant) ? caught === undefined : caught === primary, primary_code: caught?.code, sink_error_escaped: caught === sinkError, snapshots, sink_attempts: sinkAttempts, term_sent: termSent, launcher_exit: launcherExit, absence_checks: absenceChecks, owned_child_absent: absenceChecks[0].errno === 'ESRCH', launcher_absent: absenceChecks[1].errno === 'ESRCH' }));
"##;

const PREFIX: &str = "repair-fixture-cleanup: ";

fn probe(mode: &str, variant: &str) -> (Value, String) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for path in [
        "tests/e2e/web-seed-and-serve.sh",
        "tests/e2e/repair-server.sh",
    ] {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, LAUNCHER).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let script = match variant {
        "interrupt" => INTERRUPT,
        "" => STOP,
        _ => DIAGNOSE,
    };
    let (out, err) = run(
        command(dir, "node")
            .args(["--input-type=module", "-e", &format!("{LOAD}{script}")])
            .arg(root().join("web/e2e/mcp-repair-fixture.ts"))
            .arg(dir)
            .args([mode, variant])
            .env("FIXTURE_START_MODE", mode),
        25,
        0,
    );
    assert!(!err.contains(dir.to_str().unwrap()));
    let evidence: Value = serde_json::from_str(out.trim()).unwrap();
    (evidence, err)
}

#[test]
fn stop_removes_owned_children_and_scratch_even_after_exit_or_ignored_term() {
    for mode in ["ready", "exit", "resist"] {
        let (result, _) = probe(mode, "");
        assert_eq!(
            result,
            json!({"started":mode!="exit","absent":true,"scratch":false}),
            "{mode}"
        );
    }
}

fn observe(variant: &str, reason: Option<&str>) -> (Value, Value) {
    let (result, err) = probe("ready", variant);
    assert_eq!(result["same_primary"], true, "{variant}");
    assert_eq!(
        result["snapshots"],
        u8::from(!matches!(variant, "absent" | "other-error" | "transient"))
    );
    if result["snapshots"] == 1 {
        assert_eq!(
            result["snapshotArgs"],
            json!(["-axo", "pid=,pgid=,uid=,stat="])
        );
    }
    assert_eq!(result["owned_child_absent"], true);
    assert_eq!(result["launcher_absent"], true);
    let Some(reason) = reason else {
        assert!(!err.contains(PREFIX));
        return (result, Value::Null);
    };
    let lines: Vec<_> = err.lines().filter(|s| s.starts_with(PREFIX)).collect();
    assert_eq!(lines.len(), 1, "{variant}");
    assert!(lines[0].len() <= 32768);
    let node = std::process::Command::new("/bin/sh")
        .args(["-c", "command -v node"])
        .output()
        .unwrap();
    assert!(node.status.success());
    for forbidden in [
        "synthetic-rejection-canary-4827",
        "synthetic-identity-canary-4827",
        "synthetic-codec-canary-4827",
        std::str::from_utf8(&node.stdout).unwrap().trim(),
    ] {
        assert!(!err.contains(forbidden), "{variant}");
    }
    let record: Value = serde_json::from_str(lines[0].strip_prefix(PREFIX).unwrap()).unwrap();
    assert_eq!(record["reason"], reason, "{variant}");
    assert_eq!(record["scope"], "repair-fixture-invocation");
    if variant.starts_with("identity-") {
        assert_eq!(record.get("worker"), Some(&Value::Null));
    } else {
        assert_eq!(record["worker"], result["expected_worker"]);
    }
    assert!(record["group"].as_u64().unwrap() > 0);
    assert_eq!(record["group"], result["group"]);
    // SAFETY: getuid takes no arguments and has no failure case.
    assert_eq!(record["expected_uid"], unsafe { libc::getuid() });
    for key in ["rows", "group_members"] {
        assert!(record["ps"][key].as_array().unwrap().len() <= 128);
    }
    assert_eq!(record["ps"]["truncated"], variant == "oversize");
    (result, record)
}

fn check_member(record: &Value, state: &str) {
    let group = &record["group"];
    let uid = record["expected_uid"].as_u64().unwrap() + 1;
    assert_eq!(
        record["ps"]["group_members"],
        json!([[group, group, uid, state]])
    );
}

#[test]
fn permission_diagnostics_are_bounded_and_exclude_untrusted_output() {
    for (variant, reason) in [
        ("identity-malformed", "foreign-member"),
        ("identity-error", "foreign-member"),
        ("ps-error", "ps-error"),
        ("ps-status", "ps-nonzero"),
        ("malformed", "malformed-row"),
        ("foreign", "foreign-member"),
        ("live", "live-member"),
        ("oversize", "foreign-member"),
        ("canary", "malformed-row"),
    ] {
        let (_, record) = observe(variant, Some(reason));
        let ps = &record["ps"];
        match variant {
            "ps-error" => assert_eq!(ps["error_code"], "ETIMEDOUT"),
            "ps-status" => assert_eq!(ps["status"], 3),
            "canary" => assert_eq!(
                ps["group_members"]
                    .as_array()
                    .unwrap()
                    .last()
                    .unwrap()
                    .as_array()
                    .unwrap()
                    .last()
                    .unwrap(),
                "unknown"
            ),
            "oversize" => {
                assert_eq!(ps["total_rows"], 2001);
                check_member(&record, "Z");
            }
            _ => {}
        }
    }
}

#[test]
fn a_short_permission_refusal_settles_without_a_snapshot() {
    let (evidence, _) = observe("transient", None);
    assert_eq!(evidence["term_sent"], true);
}

#[test]
fn preserve_decisions_and_original_error_if_the_diagnostic_sink_fails() {
    for variant in ["other-error", "absent"] {
        observe(variant, None);
    }
    let (evidence, _) = observe("sink-error", None);
    assert_eq!(evidence["primary_code"], "EPERM");
    assert_eq!(evidence["sink_error_escaped"], false);
    assert_eq!(evidence["sink_attempts"], 1);
    assert_eq!(evidence["reason"], "foreign-member");
    assert_eq!(evidence["term_sent"], true);
    let exit = &evidence["launcher_exit"];
    assert!(exit["pid"].as_u64().unwrap() > 0);
    assert_eq!(exit["pid"], evidence["group"]);
    assert_eq!(exit.get("code"), Some(&Value::Null));
    assert_eq!(exit["signal"], "SIGTERM");
}

#[test]
fn state_codec_preserves_known_flags_and_bounds_unknown_values() {
    let known = [
        "RWNA",
        "R+<>AELNSsVWX",
        "D",
        "Dl",
        "Xl",
        "E-",
        "Z+",
        "SNNNNNNN",
        "HNE",
        "?NE",
    ];
    for state in "+<>AELNSsVWX"
        .chars()
        .map(|flag| format!("S{flag}"))
        .chain(known.map(String::from))
    {
        let (_, record) = observe(&format!("codec:{state}"), Some("foreign-member"));
        check_member(&record, &state);
    }
    for state in [
        format!("S{}", "X".repeat(13)),
        "Ssynthetic-codec-canary-4827".into(),
    ] {
        let (_, record) = observe(&format!("codec:{state}"), Some("foreign-member"));
        check_member(&record, "unknown");
    }
}

const INTERRUPT: &str = r##"
const { repairServer } = await import(pathToFileURL(file));
await repairServer(repo);
writeSync(1, JSON.stringify({
  launcher: Number(readFileSync(join(repo, 'launcher.pid'), 'utf8')),
  child: Number(readFileSync(join(repo, 'child.pid'), 'utf8'))
}));
process.exit(0);
"##;

#[test]
fn interrupted_worker_leaves_no_owned_processes() {
    use std::time::{Duration, Instant};
    let (ids, _) = probe("resist", "interrupt");
    let pid = |name: &str| {
        let n = i32::try_from(ids[name].as_u64().unwrap()).unwrap();
        assert!(n > 1);
        n
    };
    let launcher = pid("launcher");
    let child = pid("child");
    let owned = |id| {
        // SAFETY: query only the IDs recorded by the disposable launcher.
        unsafe { libc::getpgid(id) == launcher }
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && (owned(child) || owned(launcher)) {
        std::thread::sleep(Duration::from_millis(25));
    }
    let survivors = [child, launcher]
        .into_iter()
        .filter(|id| owned(*id))
        .count();
    if survivors != 0 {
        // SAFETY: the test's detached launcher owns this group. Stop its
        // remaining members on failure before reporting the regression.
        unsafe {
            libc::kill(-launcher, libc::SIGKILL);
        }
    }
    assert_eq!(
        survivors, 0,
        "fixture processes survived the interrupted worker"
    );
}

#[test]
fn timeout_removes_the_entire_resistant_process_group() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let timeout = std::panic::catch_unwind(|| {
        run(
            command(dir.path(), "/bin/sh").args([
                "-c",
                r#"trap '' TERM
sleep 20 &
echo "$$ $!" > "$HOME/ids"
wait"#,
            ]),
            1,
            0,
        );
    })
    .expect_err("expected timeout");
    assert!(timeout
        .downcast_ref::<String>()
        .unwrap()
        .contains("timed out"));
    let ids = fs::read_to_string(dir.path().join("ids")).unwrap();
    let [group, descendant]: [i32; 2] = ids
        .split_whitespace()
        .map(|id| id.parse().unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    assert!(group > 1 && descendant > 1);
    let gone = || {
        // SAFETY: signal zero only probes the recorded process and group.
        (unsafe { libc::getpgid(descendant) == -1 && libc::killpg(group, 0) == -1 })
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while !gone() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(gone(), "a fixture descendant survived the timeout");
}
