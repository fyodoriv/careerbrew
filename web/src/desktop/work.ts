// This desktop adapter runs in Node. It calls the installed CLI for all
// career data. Host-specific commands stay outside the browser.
import { spawn } from "node:child_process";
import { lstatSync, mkdirSync, rmdirSync, unlinkSync } from "node:fs";
import { request } from "node:http";
import { homedir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as sleep } from "node:timers/promises";
import { claudeTarget, orca, workspace } from "./host.ts";
import { edit, exercise } from "./interview.ts";
import { serve } from "./server.ts";

const dir = join(homedir(), ".local/state/careerbrew/desktop");
const socketPath = join(dir, "panel.sock");

function control(input: object): Promise<string> {
  return new Promise((resolve, reject) => {
    const req = request({ socketPath, method: "POST", agent: false }, res => {
      let data = "";
      res.on("data", chunk => { data += chunk; });
      res.on("end", () => {
        try {
          if (res.statusCode !== 200) throw new Error("Request refused.");
          resolve(JSON.parse(data).url);
        } catch (error) { reject(error); }
      });
    });
    req.setTimeout(2000, () => req.destroy(new Error("Timeout.")));
    req.on("error", reject);
    req.end(JSON.stringify(input));
  });
}

async function start() {
  try { return await control({ op: "start" }); }
  catch (error) {
    const code = (error as NodeJS.ErrnoException).code;
    if (code === "ECONNREFUSED" && lstatSync(socketPath).isSocket()) unlinkSync(socketPath);
    else if (code !== "ENOENT") throw error;
  }
  const child = spawn(process.execPath, [fileURLToPath(import.meta.url), "serve"], {
    detached: true, stdio: "ignore", cwd: homedir(),
  });
  child.unref();
  for (let n = 0; n < 25; n++) {
    await sleep(100);
    try { return await control({ op: "start" }); } catch { /* Wait for the socket. */ }
  }
  throw new Error("No panel listener.");
}

async function show(url: string) {
  if (process.env.ORCA_AGENT_SESSION_ID || process.env.ORCA_TERMINAL_HANDLE) {
    try {
      const tree = await workspace();
      const tabs = async () => (await orca("browser", "tab", "list", "--worktree", tree)).tabs as
        {url:string; title:string; browserPageId:string}[];
      let tab = (await tabs()).find(t => t.url === url);
      if (!tab) {
        await orca("browser", "tab", "create", "--worktree", tree, "--url", url, "--split", "right", "--focus");
      } else {
        await orca("browser", "tab", "switch", "--worktree", tree, "--page", tab.browserPageId, "--focus");
      }
      for (let n = 0; n < 8; n++) {
        await sleep(250);
        tab = (await tabs()).find(t => t.url === url);
        if (tab?.title === "Work sessions") return "Work panel is open.";
        const code = tab?.title.match(/^Connect work · ([a-f0-9]{10})$/)?.[1];
        if (code) {
          await control({ op: "pair", code });
          return "Connected the work panel.";
        }
      }
    } catch { /* Use the same local URL in the built-in browser. */ }
  }
  return "Open in this app’s browser pane: " + url;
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

async function main([op, ...args]: string[]) {
  if (op === "edit") return edit(args[0]);
  process.umask(0o077);
  mkdirSync(dir, { mode: 0o700, recursive: true });
  const stat = lstatSync(dir);
  if (!stat.isDirectory() || stat.uid !== process.getuid?.() || (stat.mode & 0o077)) throw new Error();
  if (op === "serve") return serve(socketPath);
  if (op === "exercise" || (op === "practice" && args.length === 1)) {
    return launch("practice", async () => console.log(await exercise(op === "practice" ? args[0] : undefined)));
  }
  if (op === "start") return launch("panel", async () => {
    const url = await start();
    // An agent running inside Orca can also have a Codex or Claude id.
    // Its actual window is in Orca. Never route it to a second desktop.
    const env = process.env;
    const host = env.ORCA_AGENT_SESSION_ID ? "orca" : env.CODEX_THREAD_ID ? "codex" : "claude";
    const id = env.ORCA_AGENT_SESSION_ID || env.CODEX_THREAD_ID || env.CLAUDE_CODE_SESSION_ID;
    if (id && (host === "orca" || !env.CODEX_THREAD_ID || !env.CLAUDE_CODE_SESSION_ID)) {
      const target = host === "claude" ? claudeTarget(homedir(), id) : id;
      const link = { host, id, target, label: "Work coordinator", attention: "working" };
      await control({ op: "track", link }).catch(() => {
        console.error("Add the coordinator with its desktop session id.");
      });
    }
    console.log(await show(url));
  });
  if (op === "pair") await control({ op, code: args[0] });
  else if (op === "end") await control({ op, id: args[0] });
  else if (op === "track") {
    const [id, host, target, label, attention = "working", parent] = args;
    await control({ op, link: { id, host, target, label, attention, parent } });
  } else throw new Error();
}

main(process.argv.slice(2)).catch(() => {
  console.error("Desktop step unavailable. Keep /work running. Check the app, current exercise and Interview Vim setup.");
  process.exitCode = 1;
});
