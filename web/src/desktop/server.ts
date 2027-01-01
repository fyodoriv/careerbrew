// The shared desktop daemon. It listens only on a Unix socket inside an
// owner-only folder: there is no network port here. The web server relays a
// fixed set of operations to it. One JSON line in, one JSON line out.
// Each data root has its own daemon, and each request must name that root.
import { createHash, randomBytes } from "node:crypto";
import { readFileSync } from "node:fs";
import { createServer, type Socket } from "node:net";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { command, locations, navigate } from "./host.ts";
import { exercise, validExercise, type Window } from "./interview.ts";
import { rows, track, type Link, type Row } from "./sessions.ts";

const random = () => randomBytes(16).toString("hex");
const key32 = /^[a-f0-9]{32}$/;

// The Node code this process loaded. A start replaces a daemon with another one.
export const BUILD = createHash("sha256").update(
  ["host.ts", "interview.ts", "server.ts", "sessions.ts", "work.ts"]
    .map(name => readFileSync(join(dirname(fileURLToPath(import.meta.url)), name), "utf8")).join("\0"),
).digest("hex");

// First sign-in of a desktop tab. The tab holds a long secret and shows a
// short code. Only a person typing that code in a terminal approves it, and
// one approval signs in one tab once, through the server that asked.
export function pairing(now: () => number = Date.now) {
  const tabs = new Map<string, { code: string; approved: boolean; at: number; port: number }>();
  function expire() {
    for (const [k, t] of tabs) if (now() - t.at > 120000) tabs.delete(k);
  }
  function redeem(tab: string, port = 0): { code: string } | { approved: true } {
    if (!/^[a-f0-9]{64}$/.test(tab)) throw new Error("Invalid tab.");
    expire();
    let t = tabs.get(tab);
    if (t && t.port !== port) throw new Error("Another server.");
    if (t?.approved) {
      tabs.delete(tab);
      return { approved: true };
    }
    if (!t) {
      if (tabs.size >= 16) throw new Error("Too many tabs.");
      t = { code: random().slice(0, 10), approved: false, at: now(), port };
      tabs.set(tab, t);
    }
    return { code: t.code };
  }
  function approve(code: string) {
    expire();
    const match = [...tabs.values()].filter(t => !t.approved && t.code === code);
    if (match.length !== 1) throw new Error("Pairing expired.");
    match[0].approved = true;
    match[0].at = now();
    return match[0].port;
  }
  return { redeem, approve };
}

const source = {
  projects: async () =>
    (await command("careerbrew", ["work", "session", "list", "--json", "--all"])).sessions,
  places: locations,
};

// `identity` names the data root this daemon serves.
export function panel(open: typeof exercise = exercise, identity = "", reads = source, build = "") {
  const access = pairing();
  const links = new Map<string, Link>();
  const handles = new Map<string, string>();
  const windows = new Map<string, Window>();
  const binding = (r: Row) => [r.id, r.host, r.target].join("/");
  let cache: Promise<Row[]> | undefined;
  let readAt = 0;
  let opening: Promise<unknown> = Promise.resolve();
  let retired = false;
  function snapshot(fresh = false) {
    if (!cache || fresh || Date.now() - readAt > 4500) {
      readAt = Date.now();
      // Ask Orca only when an Orca window or worker registered. A panel for
      // another desktop must not poll it, or wake it.
      const orca = [...links.values(), ...windows.values()].some(item => item.host === "orca");
      cache = Promise.all([
        reads.projects(),
        orca ? reads.places().catch(() => []) : [],
      ]).then(([projects, places]) => rows(projects, links, places));
    }
    return cache;
  }
  // A caller can ask to focus a visible row. It can never supply a command,
  // destination, project name or session id.
  return async function handle(input: Record<string, unknown>): Promise<object> {
    if ((input.root ?? "") !== identity) throw new Error("Another data root.");
    // After a handover, accept nothing: a change here would be lost.
    if (retired) throw new Error("Replaced.");
    if (input.op === "ping") return build ? { build } : {};
    // Links and windows move to the next daemon. Sign-in codes and row keys never do.
    if (input.op === "retire") {
      retired = true;
      return { retired, links: [...links.values()], windows: [...windows] };
    }
    if (input.op === "pair") {
      const port = Number(input.port ?? 0);
      if (!Number.isInteger(port) || port < (identity ? 1 : 0) || port > 65535) throw new Error("Invalid server.");
      return access.redeem(String(input.tab), port);
    }
    if (input.op === "approve") return { port: access.approve(String(input.code)) };
    if (input.op === "window") {
      const { key, host, tree } = input;
      if (!key32.test(String(key)) || !["claude", "codex", "orca"].includes(String(host))
          || (tree !== undefined && !/^id:[^\n]{1,512}$/.test(String(tree)))) throw new Error("Invalid window.");
      windows.set(String(key), { host, tree } as Window);
      cache = undefined;
    } else if (input.op === "track") {
      track(links, input.link as Link);
      cache = undefined;
    } else if (input.op === "end") {
      links.delete(String(input.id));
      cache = undefined;
    } else if (input.op === "list") {
      const current = await snapshot();
      const key = (id: string) => {
        if (!handles.has(id)) handles.set(id, random());
        return handles.get(id)!;
      };
      for (const id of handles.keys()) if (!current.some(r => binding(r) === id)) handles.delete(id);
      const keys = new Map(current.map(r => [r.id, key(binding(r))]));
      return { rows: current.map(r => ({
        key: keys.get(r.id), parent: r.parent && keys.get(r.parent), label: r.label,
        host: r.host, attention: r.attention,
      })) };
    } else if (input.op === "focus") {
      const row = (await snapshot(true)).find(r => handles.has(binding(r)) && handles.get(binding(r)) === input.key);
      if (!row) throw new Error("Unknown row.");
      return { message: await navigate(row) };
    } else if (input.op === "vim") {
      const expected = input.expected;
      if (expected !== undefined && !validExercise(expected)) throw new Error("Invalid exercise.");
      // Two clicks must not both see no practice terminal.
      const next = opening.catch(() => undefined)
        .then(() => open(input.general ? "practice" : undefined, windows.get(String(input.window)) ?? {}, expected, true));
      opening = next;
      return await next;
    } else throw new Error("Unknown operation.");
    return {};
  };
}

export function listen(path: string, handle: ReturnType<typeof panel>) {
  let lastUse = Date.now();
  const server = createServer((socket: Socket) => {
    let body = "";
    socket.setTimeout(30000, () => socket.destroy());
    socket.on("error", () => socket.destroy());
    socket.setEncoding("utf8");
    socket.on("data", async chunk => {
      body += chunk;
      if (body.length > 4096) return socket.destroy();
      const end = body.indexOf("\n");
      if (end < 0) return;
      socket.removeAllListeners("data");
      try {
        const reply = await handle(JSON.parse(body.slice(0, end)));
        lastUse = Date.now();
        // close() removes this daemon's socket now, before the reply frees the
        // caller to start the next one.
        if ("retired" in reply) server.close();
        socket.end(JSON.stringify({ ...reply, ok: true }) + "\n");
      } catch { socket.end('{"ok":false}\n'); }
    });
  });
  server.listen(path);
  const idle = setInterval(() => {
    if (Date.now() - lastUse > 12 * 3600000) server.close();
  }, 60000);
  idle.unref();
  server.on("close", () => clearInterval(idle));
  return server;
}

export function serve(path: string, identity: string, open: typeof exercise) {
  // Concurrent starts race only to bind the socket. The loser exits.
  listen(path, panel(open, identity, source, BUILD)).on("error", () => process.exit(1));
}
