// This desktop adapter runs in Node. It calls the installed CLI for all
// career data. Host-specific commands stay outside the browser.
import { execFile, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { lstatSync, mkdirSync, realpathSync, rmdirSync, unlinkSync } from "node:fs";
import { connect } from "node:net";
import { homedir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline/promises";
import { fileURLToPath } from "node:url";
import { setTimeout as sleep } from "node:timers/promises";
import { promisify } from "node:util";
import { claudeTarget, orca, workspace } from "./host.ts";
import { edit, exercise } from "./interview.ts";
import { serve } from "./server.ts";

const dir = join(homedir(), ".local/state/careerbrew/desktop");
// A new name, so a panel from an older release cannot answer here.
const socketPath = join(dir, "panel-v2.sock");

function control(input: object): Promise<void> {
  return new Promise((resolve, reject) => {
    const socket = connect(socketPath);
    let data = "";
    socket.setTimeout(2000, () => socket.destroy(new Error("Timeout.")));
    socket.setEncoding("utf8");
    socket.on("connect", () => socket.write(JSON.stringify(input) + "\n"));
    socket.on("data", chunk => { data += chunk; });
    socket.on("error", reject);
    socket.on("end", () => {
      try {
        if (!JSON.parse(data).ok) throw new Error("Request refused.");
        resolve();
      } catch (error) { reject(error); }
    });
  });
}

async function daemon() {
  try { return await control({ op: "ping" }); }
  catch (error) {
    const code = (error as NodeJS.ErrnoException).code;
    if (code === "ECONNREFUSED" && lstatSync(socketPath).isSocket()) unlinkSync(socketPath);
    else if (code !== "ENOENT") throw error;
  }
  // The daemon serves every window, so it must not keep this caller's identity.
  const env = { ...process.env };
  delete env.ORCA_AGENT_SESSION_ID;
  delete env.ORCA_TERMINAL_HANDLE;
  const child = spawn(process.execPath, [fileURLToPath(import.meta.url), "serve"], {
    detached: true, stdio: "ignore", cwd: homedir(), env,
  });
  child.unref();
  for (let n = 0; n < 25; n++) {
    await sleep(100);
    try { return await control({ op: "ping" }); } catch { /* Wait for the socket. */ }
  }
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

type Tab = { url: string; browserPageId: string };

// One tab of this server per workspace, whichever view it now shows.
export function reusable(tabs: Tab[], origin: string) {
  const own = tabs.filter(t => t.url.startsWith(origin));
  return own.find(t => /[?&]panel=/.test(t.url)) ?? own[0];
}

async function show(origin: string, url: string, tree?: string) {
  if (tree) {
    try {
      const { tabs } = await orca("browser", "tab", "list", "--worktree", tree) as { tabs: Tab[] };
      const tab = reusable(tabs, origin);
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

// Serialise only window creation. Two simultaneous /work starts must not
// both observe an empty tab list. Drop an interrupted launch lock after 90 s.
async function launch(name: string, run: () => Promise<void>) {
  const lock = join(dir, name + ".opening");
  for (let n = 0; n < 60; n++) {
    try {
      mkdirSync(lock);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error;
      const file = lstatSync(lock, { throwIfNoEntry: false });
      if (file && Date.now() - file.mtimeMs > 90000) rmdirSync(lock);
      await sleep(150);
      continue;
    }
    try { return await run(); } finally { rmdirSync(lock); }
  }
  throw new Error("Another launch is still in progress.");
}

// An agent running inside Orca can also have a Codex or Claude id.
// Its actual window is in Orca. Never route it to a second desktop.
function caller() {
  const env = process.env;
  const inOrca = !!(env.ORCA_AGENT_SESSION_ID || env.ORCA_TERMINAL_HANDLE);
  const host = inOrca ? "orca" : env.CODEX_THREAD_ID ? "codex" : "claude";
  const id = env.ORCA_AGENT_SESSION_ID || (inOrca ? undefined : env.CODEX_THREAD_ID || env.CLAUDE_CODE_SESSION_ID);
  const ambiguous = !inOrca && !!env.CODEX_THREAD_ID && !!env.CLAUDE_CODE_SESSION_ID;
  return { host: host as "orca" | "codex" | "claude", id: ambiguous ? undefined : id };
}

async function start() {
  await daemon();
  const origin = await webOrigin();
  const { host, id } = caller();
  const tree = host === "orca" ? await workspace().catch(() => undefined) : undefined;
  // Names a window. It grants nothing: every request still needs sign-in.
  const key = createHash("sha256").update([host, tree ?? id ?? ""].join("\n")).digest("hex").slice(0, 32);
  await control({ op: "window", key, host, tree: tree?.startsWith("id:") ? tree : undefined });
  if (id) {
    const target = host === "claude" ? claudeTarget(homedir(), id) : id;
    const link = { host, id, target, label: "Work coordinator", attention: "working" };
    await control({ op: "track", link }).catch(() => {
      console.error("Add the coordinator with its desktop session id.");
    });
  }
  console.log(await show(origin, origin + "#/today?panel=" + key, tree));
  console.log("If the panel shows a sign-in code, the owner runs this in this app’s terminal and types the code: "
    + 'node "$(careerbrew where)/web/src/desktop/work.ts" approve');
}

async function approve() {
  if (!process.stdin.isTTY || !process.stdout.isTTY) {
    throw new Error("Only the owner approves, in an interactive terminal.");
  }
  const ask = createInterface({ input: process.stdin, output: process.stdout });
  const code = await ask.question("Code shown in your own work panel (Enter to cancel): ");
  ask.close();
  if (!code.trim()) return;
  await control({ op: "approve", code: code.trim() });
  console.log("Approved. That panel signs in now.");
}

async function main([op, ...args]: string[]) {
  if (op === "edit") return edit(args[0]);
  process.umask(0o077);
  mkdirSync(dir, { mode: 0o700, recursive: true });
  const stat = lstatSync(dir);
  if (!stat.isDirectory() || stat.uid !== process.getuid?.() || (stat.mode & 0o077)) throw new Error();
  if (op === "serve") return serve(socketPath);
  if (op === "exercise" || (op === "practice" && args.length === 1)) {
    return launch("practice", async () => {
      const window = caller().host === "orca"
        ? { host: "orca" as const, tree: await workspace().catch(() => undefined) } : {};
      console.log((await exercise(op === "practice" ? args[0] : undefined, window)).message);
    });
  }
  if (op === "start") return launch("panel", start);
  if (op === "approve" && !args.length) return approve();
  if (op === "end") await control({ op, id: args[0] });
  else if (op === "track") {
    const [id, host, target, label, attention = "working", parent] = args;
    await control({ op, link: { id, host, target, label, attention, parent } });
  } else throw new Error();
}

// Tests import the helpers above without running a command. The checkout path
// can hold a link, and Node resolves it for the module but not for argv.
if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2)).catch(() => {
    console.error("Desktop step unavailable. Keep /work running. Check the app, current exercise and Interview Vim setup.");
    process.exitCode = 1;
  });
}
