import { execFile, execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { globSync, lstatSync, mkdirSync, readdirSync, readFileSync, readlinkSync, realpathSync, renameSync, rmdirSync, rmSync, symlinkSync, unlinkSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { promisify } from "node:util";
import { destination, type Place, type Row } from "./sessions.ts";

export const desktopDir = join(homedir(), ".local/state/careerbrew/desktop");

export function privateDir(dir: string) {
  mkdirSync(dir, { mode: 0o700, recursive: true });
  const stat = lstatSync(dir);
  if (!stat.isDirectory() || stat.uid !== process.getuid?.() || (stat.mode & 0o077)) {
    throw new Error("The desktop folder is not private.");
  }
}

export function alive(pid: number) {
  try {
    process.kill(pid, 0); // Check existence without sending a signal.
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code !== "ESRCH";
  }
}

const ownerPattern = /^([1-9]\d{0,9})-[a-f0-9]{32}$/;
const launchOwner = () => process.pid + "-" + randomBytes(16).toString("hex");

// A stale observer may remove only the marker it inspected. Even if two
// observers race, neither can remove a new owner's nonempty directory.
function available(lock: string) {
  const dir = lstatSync(lock, { throwIfNoEntry: false });
  if (!dir) return true;
  if (!dir.isDirectory() || Date.now() - dir.mtimeMs < 90000) return false;
  try {
    const entries = readdirSync(lock);
    if (!entries.length) return true; // Interrupted release or an older empty lock.
    const match = ownerPattern.exec(entries[0]);
    if (entries.length !== 1 || !match) return false;
    const marker = join(lock, entries[0]);
    if (Date.now() - lstatSync(marker).mtimeMs < 90000) return false;
    if (alive(Number(match[1]))) return false;
    rmdirSync(marker);
    return true;
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return false;
    throw error;
  }
}

// Publish the marker and lock together. On macOS and Linux a directory
// rename cannot replace a nonempty directory. Each launch owns one marker.
function claim(lock: string, owner: string) {
  if (!available(lock)) return false;
  const pending = lock + "." + owner;
  mkdirSync(pending, { mode: 0o700 });
  try {
    mkdirSync(join(pending, owner));
    renameSync(pending, lock);
    return true;
  } catch (error) {
    rmSync(pending, { recursive: true, force: true });
    if (["EEXIST", "ENOTEMPTY"].includes((error as NodeJS.ErrnoException).code ?? "")) return false;
    throw error;
  }
}

export async function launch<T>(name: string, run: () => Promise<T>) {
  privateDir(desktopDir);
  const lock = join(desktopDir, name + ".opening");
  const owner = launchOwner();
  for (let n = 0; n < 60; n++) {
    if (claim(lock, owner)) {
      try {
        return await run();
      } finally {
        try {
          rmdirSync(join(lock, owner));
          // A new owner can replace the empty directory before this call.
          rmdirSync(lock);
        } catch (error) {
          // Preserve the result. Repeating a successful launch can open a second terminal.
          if (!["ENOENT", "ENOTEMPTY", "EEXIST"].includes((error as NodeJS.ErrnoException).code ?? "")) {
            console.error("Could not release the desktop launch lock.");
          }
        }
      }
    }
    await sleep(150);
  }
  throw new Error("Another launch is still in progress.");
}

// The older command creates and removes a directory. A link published
// with symlinkSync excludes its mkdir and cannot be removed by its rmdir.
// Current callers serialize only membership changes. Never follow the link.
export async function withPreviousLock<T>(run: () => Promise<T>) {
  const lock = join(desktopDir, "practice.opening");
  const target = "practice.members";
  const dir = join(desktopDir, target);
  const member = join(dir, launchOwner());
  const ours = () => lstatSync(lock, { throwIfNoEntry: false })?.isSymbolicLink() && readlinkSync(lock) === target;
  const joined = await launch("vim-members", async () => {
    privateDir(dir);
    try {
      symlinkSync(target, lock);
    } catch (error) {
      // An empty directory can still belong to an older command at any age.
      if ((error as NodeJS.ErrnoException).code !== "EEXIST" || !ours()) return false;
    }
    // The link identifies our protocol even if a crash left zero markers.
    for (const name of readdirSync(dir)) {
      const match = ownerPattern.exec(name);
      if (!match) return false;
      if (!alive(Number(match[1]))) rmdirSync(join(dir, name));
    }
    mkdirSync(member);
    return true;
  });
  if (!joined) return;
  try {
    return await run();
  } finally {
    await launch("vim-members", async () => {
      rmdirSync(member);
      if (!readdirSync(dir).length && ours()) {
        unlinkSync(lock);
        rmdirSync(dir);
      }
    }).catch(() => console.error("Could not release the previous practice lock."));
  }
}

const run = promisify(execFile);
export async function command(name: string, args: string[]) {
  // Panel refreshes are background reads, never owner actions or telemetry.
  const env = name === "careerbrew" && args[0] === "work"
    ? { ...process.env, CAREERBREW_EVENTS: "off", DO_NOT_TRACK: "1" } : process.env;
  const reply = await run(name, args, { env, timeout: 5000, maxBuffer: 8 * 1024 * 1024 });
  return JSON.parse(reply.stdout);
}

export function checkout() {
  const path = execFileSync("careerbrew", ["where"], { encoding: "utf8", timeout: 30000 }).trim();
  if (!path.startsWith("/")) throw new Error("Update careerbrew first.");
  return path;
}

// The data root the careerbrew CLI and its web server use here, as a real path.
export function dataRoot(env: NodeJS.ProcessEnv, checkout: () => string) {
  const set = env.CAREERBREW_HOME;
  if (set !== undefined && (!set.trim() || /^~[^/]/.test(set))) throw new Error("Check CAREERBREW_HOME.");
  const root = set === undefined ? join(checkout(), "private")
    : set === "~" || set.startsWith("~/") ? join(env.HOME ?? homedir(), set.slice(1)) : set;
  return realpathSync.native(root);
}

export async function orca(...args: string[]) {
  const result = await command("orca", [...args, "--environment", "local", "--json"]);
  if (!result.ok) throw new Error("Orca is unavailable.");
  return result.result;
}

// Match the two identifiers in the desktop records as sessions::app::calling
// does. Read only at startup. Ambiguous matches require explicit registration.
export function claudeTarget(home: string, id: string) {
  if (id.startsWith("local_")) return id;
  const cwd = join(home, "Library/Application Support/Claude/claude-code-sessions");
  const matches = new Set<string>();
  for (const file of globSync("*/*/local_*.json", { cwd })) {
    try {
      const path = join(cwd, file);
      const stat = lstatSync(path);
      if (!stat.isFile() || stat.size > 4 * 1024 * 1024) continue;
      const record = JSON.parse(readFileSync(path, "utf8"));
      if (!record.isArchived && record.cliSessionId === id && typeof record.sessionId === "string"
          && file.endsWith("/" + record.sessionId + ".json")) matches.add(record.sessionId);
    } catch { /* A partial record cannot prove ownership. */ }
  }
  return matches.size === 1 ? [...matches][0] : undefined;
}

export async function workspace() {
  const session = process.env.ORCA_AGENT_SESSION_ID;
  if (!session) {
    // A terminal and an agent in the same workspace must use the same key.
    const { worktree } = await orca("worktree", "show", "--worktree", "current");
    if (!worktree?.id) throw new Error("No current workspace.");
    return "id:" + worktree.id;
  }
  const { places } = await orca("agent", "show", session);
  if (places.length !== 1) throw new Error("No unique workspace.");
  return "id:" + places[0].worktreeId;
}

// Only return location and state. Never cache transcripts or terminal output.
export async function locations(): Promise<Pick<Place, "orcaSessionId" | "state">[]> {
  const { agents } = await orca("agent", "list");
  return agents.map(({ orcaSessionId, state }: Place) => ({ orcaSessionId, state }));
}

// The browser supplies only a row key. Recheck the current destination on click.
export async function navigate(row: Row, openLink: (uri: string) => Promise<unknown> =
  uri => run("/usr/bin/open", [uri], { timeout: 4000 })) {
  if (!row.host || !row.target) return "This session has no verified desktop link.";
  const uri = destination(row.host, row.target);
  if (uri) {
    await openLink(uri);
    // macOS acknowledges delivery, but the app can stay on its start screen.
    const app = row.host === "claude" ? "Claude" : "Codex";
    return `Sent to ${app}. If the chat did not open, select it in the ${app} session list.`;
  }
  const id = "orca_session_id:" + row.target;
  const { places } = await orca("agent", "show", id) as { places: Place[] };
  if (places.length !== 1) return "No unique open tab. Check the session in Orca.";
  const place = places[0];
  if (place.terminalHandle) {
    const reply = await orca("terminal", "switch", "--terminal", place.terminalHandle);
    if (reply.focus?.navigated) return "Switched to the existing terminal.";
  } else {
    // Older Orca releases expose only workspace activation for structured chats.
    try {
      const reply = await orca("agent", "focus", id);
      if (reply.focus?.navigated) return "Switched to the existing chat.";
    } catch { /* Use its workspace below. */ }
    await orca("worktree", "activate", "--worktree", "id:" + place.worktreeId).catch(() => null);
  }
  return "In Orca, select “" + place.title + "” in " + place.workspace + ".";
}
