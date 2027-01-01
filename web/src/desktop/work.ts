// This desktop adapter runs in Node. It calls the installed CLI for all
// career data. Host-specific commands stay outside the browser.
import { execFile, spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, realpathSync, rmdirSync, unlinkSync, writeFileSync } from "node:fs";
import { request } from "node:http";
import { connect } from "node:net";
import { homedir } from "node:os";
import { basename, join, resolve as absolute } from "node:path";
import { createInterface } from "node:readline/promises";
import { fileURLToPath } from "node:url";
import { setTimeout as sleep } from "node:timers/promises";
import { promisify } from "node:util";
import { alive, checkout, claudeTarget, dataRoot, desktopDir, launch, orca, privateDir, workspace } from "./host.ts";
import { draftFile, draftScope, edit, exercise } from "./interview.ts";
import { BUILD, serve } from "./server.ts";

export { dataRoot, privateDir };

// One socket per data root. `location` in crates/web/src/desktop.rs agrees.
export function target(root: string, home = homedir()) {
  const id = createHash("sha256").update(root).digest("hex").slice(0, 32);
  const name = "p4-" + id.slice(0, 16) + ".sock";
  let dir = join(home, ".local/state/careerbrew/desktop");
  // macOS holds 103 bytes of a socket path.
  if (Buffer.byteLength(join(dir, name)) > 103) dir = "/tmp/careerbrew-desktop-" + process.getuid!();
  return { root, id, dir, path: join(dir, name) };
}
type Target = ReturnType<typeof target>;

function current() {
  const found = target(dataRoot(process.env, checkout));
  privateDir(found.dir);
  return found;
}

// What a daemon hands to the next one: daemon-process state, held here in memory.
type Handover = { links?: unknown; windows?: unknown };
type Reply = Handover & { port?: number; build?: string; vimLock?: boolean };
type Host = "claude" | "codex" | "orca";

class ControlTimeout extends Error {}

export function control(to: Target, input: object): Promise<Reply> {
  return new Promise((resolve, reject) => {
    const socket = connect(to.path);
    let data = "";
    socket.setTimeout(2000, () => socket.destroy(new ControlTimeout("Timeout.")));
    socket.setEncoding("utf8");
    socket.on("connect", () => socket.write(JSON.stringify({ ...input, root: to.id }) + "\n"));
    socket.on("data", chunk => { data += chunk; });
    socket.on("error", reject);
    socket.on("end", () => {
      try {
        const reply = JSON.parse(data);
        if (!reply.ok) throw new Error("Request refused.");
        resolve(reply);
      } catch (error) { reject(error); }
    });
  });
}

// The daemon serves every window of one data root, so it keeps that root and
// not this caller's identity. It runs elsewhere: paths must be absolute.
export function daemonEnv(root: string, from: NodeJS.ProcessEnv) {
  const env: NodeJS.ProcessEnv = { ...from, CAREERBREW_HOME: root };
  for (const name of ["CAREERBREW_KEY_FILE", "CAREERBREW_PAIR_KEY_FILE"]) {
    const file = env[name];
    if (file && !file.startsWith("~")) env[name] = absolute(file);
  }
  for (const name of ["ORCA_AGENT_SESSION_ID", "ORCA_TERMINAL_HANDLE", "CODEX_THREAD_ID", "CLAUDE_CODE_SESSION_ID"]) {
    delete env[name];
  }
  return env;
}

function spawnDaemon(to: Target) {
  spawn(process.execPath, [fileURLToPath(import.meta.url), "serve"], {
    detached: true, stdio: "ignore", cwd: homedir(), env: daemonEnv(to.root, process.env),
  }).unref();
}

// Replay through the normal operations, so the new code checks every entry.
async function restore(to: Target, { links, windows }: Handover) {
  let lost = 0;
  const send = async (input: () => object) => {
    try { await control(to, input()); } catch { lost++; }
  };
  for (const entry of Array.isArray(windows) ? windows : []) {
    await send(() => {
      const [key, { host, tree }] = entry;
      return { op: "window", key, host, tree };
    });
  }
  for (const link of Array.isArray(links) ? links : []) await send(() => ({ op: "track", link }));
  if (lost || !Array.isArray(links) || !Array.isArray(windows)) {
    console.error("Some panel links were not restored. Register those workers again.");
  }
}

// Only the initial read is safe to repeat. A late reply to a write may mean it already ran.
async function startupPing(to: Target) {
  try { return await control(to, { op: "ping" }); }
  catch (error) {
    if (!(error instanceof ControlTimeout)) throw error;
    return control(to, { op: "ping" });
  }
}

// The previous panel can still finish accepted work after closing its socket.
// Remember its process before retirement, including across a failed restart.
async function markPrevious(to: Target) {
  const { stdout } = await promisify(execFile)("lsof", ["-nP", "-t", to.path], { timeout: 2000 });
  const pid = stdout.trim();
  if (!/^[1-9]\d{0,9}$/.test(pid)) throw new Error("Cannot identify one panel process.");
  mkdirSync(to.path + ".retiring-" + pid, { mode: 0o700, recursive: true });
}

// Only automatic terminal creation waits. Other panel actions can proceed.
async function drained(to: Target) {
  // A command that started before the update still owns its original lock.
  // It did not record the target. Leave that lock to the old command.
  const previous = lstatSync(join(desktopDir, "practice.opening"), { throwIfNoEntry: false });
  if (previous && Date.now() - previous.mtimeMs < 90000) return false;
  const prefix = basename(to.path) + ".retiring-";
  for (const name of readdirSync(to.dir)) {
    if (!name.startsWith(prefix)) continue;
    const pid = name.slice(prefix.length);
    if (!/^[1-9]\d{0,9}$/.test(pid)) return false;
    const deadline = Date.now() + 2000;
    for (;;) {
      if (!alive(Number(pid))) break;
      if (Date.now() >= deadline) return false;
      await sleep(50);
    }
    try { rmdirSync(join(to.dir, name)); }
    catch (error) { if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error; }
  }
  return true;
}

// During an update a chat can run new code before the next /work start.
// Upgrade a pre-lock daemon once. Do not start a service for a standalone drill.
async function practiceTree() {
  try {
    const tree = await workspace();
    const to = current();
    if (existsSync(to.path) && !(await startupPing(to)).vimLock) {
      const ready = await launch("roster-" + to.id, async () => daemon(to));
      if (ready === false) return undefined;
    }
    if (await drained(to)) return tree;
  } catch { /* Keep the same-app manual command if the panel cannot be verified. */ }
  return undefined;
}

// Connect to this root's daemon, or start one. Replace a daemon that runs other
// code. The caller holds the launch lock, so only one start does this at a time.
export async function daemon(to: Target, launchDaemon: (to: Target) => void = spawnDaemon) {
  let running: Reply | undefined;
  try { running = await startupPing(to); }
  catch (error) {
    const code = (error as NodeJS.ErrnoException).code;
    if (code === "ECONNREFUSED" && lstatSync(to.path).isSocket()) unlinkSync(to.path);
    else if (code !== "ENOENT") throw error;
  }
  if (running?.build === BUILD) return;
  let handover: Reply | undefined;
  if (running) {
    // The old daemon exits by itself. No signal, and only it removes its socket.
    try {
      if (!running.vimLock) await markPrevious(to);
      handover = await control(to, { op: "retire" });
    } catch {
      console.error("The existing panel is still available. Close its tab and run /work again after the 12-hour idle timeout to update the bridge.");
      return false;
    }
  }
  launchDaemon(to);
  // Allow a slow replacement to start while worker updates wait for the lock.
  const deadline = Date.now() + (handover ? 8000 : 2500);
  while (Date.now() < deadline) {
    await sleep(100);
    try { await control(to, { op: "ping" }); } catch { continue; }
    if (handover) await restore(to, handover);
    return;
  }
  if (handover) console.error("Panel restart timed out. Run /work again and register the active workers.");
  throw new Error("No panel listener.");
}

// Start or reuse the signed web server without opening any browser. The answer
// must be a bare local origin: anything else is an older CLI, so stop.
export function plainOrigin(output: string) {
  const origin = output.trim();
  if (!/^http:\/\/127\.0\.0\.1:\d{1,5}\/$/.test(origin)) throw new Error("Update careerbrew first.");
  return origin;
}

async function webOrigin() {
  const reply = await promisify(execFile)("careerbrew", ["open"], {
    // BROWSER stops an older CLI from opening a browser outside this app.
    env: { ...process.env, CAREERBREW_DESKTOP_OPEN: "1", BROWSER: "/usr/bin/true" },
    timeout: 60000,
  });
  return plainOrigin(reply.stdout);
}

type Tab = { url: string; browserPageId: string; title?: string };

// The released socket belongs to the home directory, with no data-root id.
// It returns the panel address and takes changes, but cannot export worker links.
const releasedSocket = join(desktopDir, "panel.sock");

// One socket file is one released bridge process.
function bridge() {
  const socket = lstatSync(releasedSocket, { throwIfNoEntry: false });
  return socket && socket.ino + ":" + socket.birthtimeMs;
}

// Undefined when no released bridge listens. With `only`, nothing is sent unless that bridge is reached.
async function released(input: object = { op: "start" }, only?: string) {
  const stat = lstatSync(releasedSocket, { throwIfNoEntry: false });
  if (!stat) return;
  if (!stat.isSocket() || stat.uid !== process.getuid?.()) throw new Error("Invalid released panel socket.");
  try {
    return await new Promise<string>((resolve, reject) => {
      const req = request({ socketPath: releasedSocket, method: "POST", agent: false, signal: AbortSignal.timeout(2000) }, res => {
        let body = "";
        res.setEncoding("utf8");
        res.on("data", chunk => {
          body += chunk;
          if (body.length > 2048) req.destroy(new Error("Invalid released panel reply."));
        });
        res.on("error", reject);
        res.on("end", () => {
          try {
            if (res.statusCode !== 200) throw new Error("Released panel refused the request.");
            resolve(plainOrigin(JSON.parse(body).url));
          } catch (error) { reject(error); }
        });
      });
      req.on("error", reject);
      req.on("socket", socket => socket.once("connect", () => {
        // The path still names that bridge after the connection, so the connection reached it.
        if (only && bridge() !== only) req.destroy(new Error("The released panel changed."));
        else req.end(JSON.stringify(input));
      }));
    });
  } catch (error) {
    const code = (error as NodeJS.ErrnoException).code;
    if (code !== "ENOENT" && code !== "ECONNREFUSED") throw error;
  }
}

// The owner's answer that one released bridge belongs to one data folder.
const answerFile = join(desktopDir, "released-root.json");
const answerFor = (to: Target, seen: string) => to.id + " " + seen;

// The bridge the owner confirmed for this data folder, while it still listens.
function confirmed(to: Target) {
  const now = bridge();
  return now && existsSync(answerFile) && readFileSync(answerFile, "utf8") === answerFor(to, now) ? now : undefined;
}

// An Orca chat can be listed with or without its prefix. Its end clears both forms.
function chatIds(id: string) {
  const chat = /^(?:orca_session_id:)?([a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12})$/i.exec(id)?.[1];
  return chat ? [chat, "orca_session_id:" + chat] : [id];
}

async function keepReleasedPanel(origin: string, host: Host, id?: string, tree?: string) {
  if (tree) {
    try {
      const { tabs } = await orca("browser", "tab", "list", "--worktree", tree) as { tabs: Tab[] };
      const tab = tabs.find(tab => tab.url === origin &&
        /^(?:Work sessions|Connecting to work|Connect work · [a-f0-9]{10})$/.test(tab.title ?? ""));
      if (tab) await orca("browser", "tab", "switch", "--worktree", tree, "--page", tab.browserPageId, "--focus");
    } catch { /* Leave the existing panel available in its host. */ }
  }
  const only = id && existsSync(answerFile) ? confirmed(current()) : undefined;
  // The old list may hold an Orca chat under either id form and cannot be read here.
  // Adding it could store a second key for one chat, so keep the entry that the old panel has.
  if (id && only && host !== "orca") {
    await released({ op: "track", link: coordinator(host, id) }, only)
      .catch(() => console.error("Add the coordinator with its desktop session id."));
  }
  console.log("The released work panel is still running at " + origin + ". Keep using its tab. "
    + "If no tab shows it, open that address once in this app’s browser pane. If it shows a sign-in code, the owner runs "
    + 'node "$(careerbrew where)/web/src/desktop/work.ts" approve in this app’s terminal. '
    + "When finished, close that tab and let the bridge idle for 12 hours before running /work again to update it.");
}

// The panel tab of this window, whichever view it now shows. Its key is in the
// query, which routes keep. Any other tab of this server is left alone.
export function reusable(tabs: Tab[], origin: string, key: string) {
  return tabs.find(tab => {
    if (!tab.url.startsWith(origin)) return false;
    const url = new URL(tab.url);
    return url.pathname === "/" && url.searchParams.get("panel") === key;
  });
}

async function show(origin: string, key: string, tree?: string) {
  const url = origin + "?panel=" + key + "#/today";
  if (tree) {
    try {
      const { tabs } = await orca("browser", "tab", "list", "--worktree", tree) as { tabs: Tab[] };
      const tab = reusable(tabs, origin, key);
      if (tab) {
        await orca("browser", "tab", "switch", "--worktree", tree, "--page", tab.browserPageId, "--focus");
      } else {
        await orca("browser", "tab", "create", "--worktree", tree, "--url", url, "--split", "right", "--focus");
      }
      return "Work panel is open.";
    } catch { /* Use the same local URL in the built-in browser. */ }
  }
  // A second link sent as a prompt can open a second pane, so say when not to.
  return "If the panel is already open in this app’s browser pane, reuse it and do not repeat the link. "
    + "Otherwise open it there once: " + url;
}

// An agent running inside Orca can also have a Codex or Claude id.
// Its actual window is in Orca. Never route it to a second desktop.
function caller() {
  const env = process.env;
  const inOrca = !!(env.ORCA_AGENT_SESSION_ID || env.ORCA_TERMINAL_HANDLE);
  const host = inOrca ? "orca" : env.CODEX_THREAD_ID ? "codex" : "claude";
  const id = env.ORCA_AGENT_SESSION_ID || (inOrca ? undefined : env.CODEX_THREAD_ID || env.CLAUDE_CODE_SESSION_ID);
  const ambiguous = !inOrca && !!env.CODEX_THREAD_ID && !!env.CLAUDE_CODE_SESSION_ID;
  return { host: host as Host, id: ambiguous ? undefined : id };
}

function coordinator(host: Host, id: string) {
  const target = host === "claude" ? claudeTarget(homedir(), id) : id;
  return { host, id, target, label: "Work coordinator", attention: "working" };
}

async function start() {
  const { host, id } = caller();
  const tree = host === "orca" ? await workspace().catch(() => undefined) : undefined;
  const old = await released();
  if (old) return keepReleasedPanel(old, host, id, tree);
  // Opening the web app first also creates a new data root.
  const origin = await webOrigin();
  const to = current();
  // Names a window. It grants nothing: every request still needs sign-in.
  const key = createHash("sha256").update([host, tree ?? id ?? ""].join("\n")).digest("hex").slice(0, 32);
  await launch("roster-" + to.id, async () => {
    await daemon(to);
    await control(to, { op: "window", key, host, tree: tree?.startsWith("id:") ? tree : undefined });
    if (id) {
      await control(to, { op: "track", link: coordinator(host, id) }).catch(() => {
        console.error("Add the coordinator with its desktop session id.");
      });
    }
  });
  console.log(await show(origin, key, tree));
  console.log("If the panel shows a sign-in code, the owner runs this in this app’s terminal and types the code: "
    + 'node "$(careerbrew where)/web/src/desktop/work.ts" approve');
}

async function ownerAnswer(question: string) {
  if (!process.stdin.isTTY || !process.stdout.isTTY) {
    throw new Error("Only the owner approves, in an interactive terminal.");
  }
  const ask = createInterface({ input: process.stdin, output: process.stdout });
  const answer = await ask.question(question);
  ask.close();
  return answer.trim();
}

async function approve() {
  const code = await ownerAnswer("Code shown in your own work panel (Enter to cancel): ");
  if (!code) return;
  // The owner read this code on a panel. It carries no data-folder detail.
  if (await released()) {
    try {
      await released({ op: "pair", code });
      console.log("Approved. Return to the released panel.");
      return;
    } catch { /* Not a code of the released panel. */ }
  }
  const { port } = await control(current(), { op: "approve", code });
  console.log("Approved for port " + port + ". Return to this panel within two minutes to finish signing in.");
}

// The released bridge cannot prove its data folder, so only the owner can say it.
async function claimReleased() {
  const seen = bridge();
  if (!seen || !await released()) return console.log("No released panel is running.");
  const to = current();
  const answer = await ownerAnswer("The released panel does not name its data folder.\n"
    + "Did you open it for " + to.root + "? Type yes: ");
  if (answer !== "yes") return console.log("Nothing changed.");
  if (bridge() !== seen) {
    console.error("The released panel changed while you answered. Nothing changed. Run this again.");
    process.exitCode = 1;
    return;
  }
  privateDir(desktopDir);
  writeFileSync(answerFile, answerFor(to, seen), { mode: 0o600 });
  console.log("Worker changes from this data folder now go to the released panel.");
}

// Grades the saved draft of this data root, so the chat never builds its path.
// Run it only when the owner asks.
function grade(id: string, seconds: string) {
  if (!/^\d{1,6}$/.test(seconds)) throw new Error("Give the seconds spent.");
  const file = draftFile(homedir(), id, draftScope(process.env, checkout));
  if (!lstatSync(file).isFile()) throw new Error("Unknown exercise.");
  const result = spawnSync("careerbrew",
    ["teach", "complete", "exercise:" + id, "--code-file", file, "--seconds", seconds], { stdio: "inherit" });
  process.exitCode = result.status ?? 1;
}

async function main([op, ...args]: string[]) {
  if (op === "edit" && args.length === 1) return edit(args[0]);
  // A separate name: an older copy of this file refuses it instead of
  // opening the default folder's draft.
  if (op === "edit-in" && args.length === 2) return edit(args[1], args[0]);
  if (op === "grade" && args.length === 2) return grade(args[0], args[1]);
  process.umask(0o077);
  if (op === "serve") {
    const to = current();
    return serve(to.path, to.id, async (practice, window, expected, scratch) => {
      const canOpen = window.host !== "orca" || !window.tree || await drained(to);
      return exercise(practice, canOpen ? window : {}, expected, scratch);
    });
  }
  if (op === "exercise" || (op === "practice" && args.length === 1)) {
    const window = caller().host === "orca"
      ? { host: "orca" as const, tree: await practiceTree() } : {};
    console.log((await exercise(op === "practice" ? args[0] : undefined, window)).message);
    return;
  }
  if (op === "start") return launch("panel", start);
  if (op === "approve" && !args.length) return approve();
  if (op === "released" && !args.length) return claimReleased();
  if (op !== "end" && op !== "track") throw new Error();
  const to = current();
  return launch("roster-" + to.id, async () => {
    const [id, host, target, label, attention = "working", parent] = args;
    const input = op === "end" ? { op, id } : { op, link: { id, host, target, label, attention, parent } };
    try { await control(to, input); }
    catch (error) {
      const code = (error as NodeJS.ErrnoException).code;
      if ((code !== "ENOENT" && code !== "ECONNREFUSED") || !await released()) throw error;
      const only = confirmed(to);
      if (!only) {
        console.error("Not sent. The released panel does not name its data folder, so its list stays frozen. "
          + "If you opened it for this folder, run node \"$(careerbrew where)/web/src/desktop/work.ts\" released once in a terminal, then retry.");
        process.exitCode = 1;
        return;
      }
      const inputs = op === "end" ? chatIds(id).map(alias => ({ op, id: alias })) : [input];
      for (const each of inputs) await released(each, only);
    }
  });
}

// Tests import the helpers above without running a command. The checkout path
// can hold a link, and Node resolves it for the module but not for argv.
if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2)).catch(() => {
    console.error("Desktop step unavailable. Keep /work running. Check the app, current exercise and Interview Vim setup.");
    process.exitCode = 1;
  });
}
