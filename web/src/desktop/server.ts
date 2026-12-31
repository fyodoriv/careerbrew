import { createHash, randomBytes } from "node:crypto";
import { createServer, type ServerResponse } from "node:http";
import { readFileSync } from "node:fs";
import { command, locations, navigate } from "./host.ts";
import { rows, track, type Link, type Row } from "./sessions.ts";

const random = () => randomBytes(16).toString("hex");
const send = (res: ServerResponse, code: number, data: object) => {
  res.writeHead(code, { "Content-Type": "application/json" });
  res.end(JSON.stringify(data));
};

// A pairing number identifies a pending browser. It grants no access by
// itself. Only the owner's private control socket can approve that browser.
export function pairing() {
  const browsers = new Map<string, { code: string; approved: boolean; at: number }>();
  function check(key: string) {
    if (!/^[a-f0-9]{32}$/.test(key)) throw new Error("Invalid browser.");
    const now = Date.now();
    for (const [k, b] of browsers) {
      if (now - b.at > (b.approved ? 12 * 3600000 : 120000)) browsers.delete(k);
    }
    let b = browsers.get(key);
    if (!b) {
      if (browsers.size >= 64) throw new Error("Too many browsers.");
      b = { code: random().slice(0, 10), approved: false, at: now };
      browsers.set(key, b);
    }
    if (b.approved) b.at = now;
    return b.approved ? null : b.code;
  }
  function approve(code: string) {
    const match = [...browsers.values()].filter(b => !b.approved && b.code === code && Date.now() - b.at <= 120000);
    if (match.length !== 1) throw new Error("Pairing expired.");
    match[0].approved = true;
  }
  return { check, approve };
}

export async function serve(socket: string) {
  const page = readFileSync(new URL("./panel.html", import.meta.url));
  const body = page.toString().split("<script>")[1].split("</script>")[0];
  const hash = createHash("sha256").update(body).digest("base64");
  const access = pairing();
  const links = new Map<string, Link>();
  const handles = new Map<string, string>();
  const binding = (r: Row) => [r.id, r.host, r.target].join("/");
  let lastUse = Date.now();
  let cache: Promise<Row[]> | undefined;
  let readAt = 0;
  let origin = "";
  function snapshot(fresh = false) {
    if (!cache || fresh || Date.now() - readAt > 4500) {
      readAt = Date.now();
      cache = Promise.all([
        command("careerbrew", ["work", "session", "list", "--json", "--all"]),
        locations().catch(() => []),
      ]).then(([data, places]) => rows(data.sessions, links, places));
    }
    return cache;
  }
  // The browser can request focus, never supply a command, destination,
  // project name or session id. Only expose opaque keys for visible rows.
  const browser = createServer(async (req, res) => {
    res.setHeader("Cache-Control", "no-store");
    res.setHeader("Content-Security-Policy", "default-src 'none'; script-src 'sha256-" + hash + "'; style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'");
    res.setHeader("Referrer-Policy", "no-referrer");
    res.setHeader("X-Content-Type-Options", "nosniff");
    if ("http://" + req.headers.host !== origin) return send(res, 403, {});
    if (req.method === "GET" && req.url === "/") {
      res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
      res.end(page);
      return;
    }
    if (req.method !== "POST" || req.headers.origin !== origin) return send(res, 403, {});
    try {
      const code = access.check(String(req.headers["x-work-browser"] ?? ""));
      if (code) return send(res, 401, { code });
      lastUse = Date.now();
      if (req.url === "/list") {
        const current = await snapshot();
        const key = (id: string) => {
          if (!handles.has(id)) handles.set(id, random());
          return handles.get(id);
        };
        for (const id of handles.keys()) if (!current.some(r => binding(r) === id)) handles.delete(id);
        const keys = new Map(current.map(r => [r.id, key(binding(r))]));
        return send(res, 200, { rows: current.map(r => ({
          key: keys.get(r.id), parent: r.parent && keys.get(r.parent), label: r.label,
          host: r.host, attention: r.attention,
        })) });
      }
      if (req.url === "/focus") {
        const token = req.headers["x-work-row"];
        const row = (await snapshot(true)).find(r => handles.has(binding(r)) && handles.get(binding(r)) === token);
        if (row) return send(res, 200, { message: await navigate(row) });
      }
      send(res, 404, {});
    } catch { send(res, 503, {}); }
  });
  const control = createServer(async (req, res) => {
    try {
      let body = "";
      for await (const chunk of req) {
        body += chunk;
        if (body.length > 2048) throw new Error();
      }
      const input = JSON.parse(body);
      if (input.op === "pair") access.approve(input.code);
      else if (input.op === "track") track(links, input.link);
      else if (input.op === "end") links.delete(input.id);
      else if (input.op !== "start") throw new Error();
      if (input.op === "track" || input.op === "end") cache = undefined;
      lastUse = Date.now();
      send(res, 200, { url: origin + "/" });
    } catch { send(res, 400, {}); }
  });
  // Socket access is restricted by its owner-only parent folder. Concurrent
  // starts race only to bind this socket. Only its owner opens a web port.
  control.on("error", () => process.exit(1));
  browser.listen(0, "127.0.0.1", () => {
    const addr = browser.address();
    if (!addr || typeof addr === "string") throw new Error();
    origin = "http://127.0.0.1:" + addr.port;
    control.listen(socket);
  });
  setInterval(() => {
    if (Date.now() - lastUse > 12 * 3600000) {
      browser.close();
      control.close();
    }
  }, 60000).unref();
}
