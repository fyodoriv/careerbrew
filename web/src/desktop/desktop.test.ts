import { describe, expect, it } from "vitest";
import { createHash } from "node:crypto";
import { execFile, execFileSync, spawn, type ChildProcess } from "node:child_process";
import { chmodSync, existsSync, lstatSync, mkdtempSync, mkdirSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, relative } from "node:path";
import { promisify } from "node:util";
import { draftScope, exerciseFile, interviewProfile } from "./interview.ts";
import { createServer } from "node:http";
import { connect } from "node:net";
import { claudeTarget, navigate } from "./host.ts";
import { BUILD, listen, panel, pairing } from "./server.ts";
import { control, daemon, daemonEnv, dataRoot, plainOrigin, privateDir, reusable, target } from "./work.ts";
import { captureToken } from "../api";
import { capturePanel } from "./panel.ts";
import { destination, rows, track, type Link, type Place, type Project } from "./sessions.ts";

const a = "11111111-1111-1111-1111-111111111111";
const b = "22222222-2222-2222-2222-222222222222";
const c = "33333333-3333-3333-3333-333333333333";
const project: Project = { id: a, state: "live", project: "Review", attention: "now" };
const link: Link = { id: a, target: a, host: "codex", label: "Review", attention: "working" };
const chat = { orcaSessionId: c, state: "working", title: "Other", workspace: "Other" } as Place;

describe("one panel for the three desktops", () => {
  it("offers the native list when a desktop accepts a link without selecting the chat", async () => {
    for (const host of ["claude", "codex"] as const) {
      const target = host === "claude" ? "local_" + b : b;
      const opened: string[] = [];
      const note = await navigate({ ...link, host, target }, async uri => { opened.push(uri); });
      expect(opened).toEqual([destination(host, target)]);
      expect(note).toContain(host === "claude" ? "Claude" : "Codex");
      expect(note).toContain("session list");
      expect(note).not.toContain(target);
    }
  });

  it("keeps a project and its workers once, and skips unrelated chats", () => {
    const links = new Map<string, Link>();
    track(links, link);
    track(links, link);
    track(links, { ...link, id:"other", label:"Second view" });
    track(links, { ...link, id:b, target:"local_" + b, host:"claude", parent:"other", label:"Read" });
    track(links, { ...link, id:c, target:c, host:"orca", label:"Write", parent:a });
    const all = rows([project], links, [chat, { ...chat, orcaSessionId:b }]);
    expect(all.map(r => [r.label, r.parent, r.host])).toEqual([
      ["Review", undefined, "codex"], ["Read", a, "claude"], ["Write", a, "orca"],
    ]);
    expect(all[0].attention).toBe("now");
    expect(rows([], new Map(), [chat])).toEqual([]);
    expect(() => track(links, { ...link, parent:c })).toThrow();
  });
  it("keeps a worker question visible over a working project", () => {
    const links = new Map([[a, { ...link, attention:"now" as const }]]);
    expect(rows([{ ...project, attention:"working" }], links, [])[0].attention).toBe("now");
  });
  it("keeps idle Orca tabs and merges a worker registration into its project", () => {
    const links = new Map<string, Link>([[a, link]]);
    track(links, { ...link, id:"child", host:"orca", target:c, label:"Subtask", parent:a });
    const idle = { ...chat, state:"done" };
    const child = rows([], links, [idle]).find(r => r.id === "child");
    expect(child?.attention).toBe("done");
    const both = rows([{ ...project, id:c, attention:"working" }], links, [chat]);
    expect(both.map(r => [r.id, r.parent])).toEqual([[a, undefined], [c, a]]);
  });
  it("drops closed and stale sessions but keeps an overnight run", () => {
    const links = new Map([[a, link]]);
    expect(rows([{ ...project, state:"ended" }], links, [])).toEqual([]);
    const stale = { ...project, state:"stale" };
    expect(rows([stale], links, [])).toEqual([]);
    expect(rows([{ ...stale, activity:{ status:"running" } }], links, [])).toHaveLength(1);
    expect(rows([project, stale], links, [])).toHaveLength(1);
  });
  it("does not expose a restricted project digest or guess a UUID's app", () => {
    const [item] = rows([{ ...project, project:"1234abcd" }], new Map(), []);
    expect(item.host).toBeUndefined();
    expect(item.label).toBe("Project session");
    expect(rows([{ ...project, id:"orca_session_id:" + c }], new Map(), [chat])[0].host).toBe("orca");
  });
  it("only accepts the original app's id, never an arbitrary link or command", () => {
    expect(destination("codex", a)).toBe("codex://threads/" + a);
    expect(destination("claude", "local_" + b)).toBe("claude://claude.ai/epitaxy/local_" + b);
    expect(destination("orca", c)).toBeNull();
    expect(() => destination("claude", b)).toThrow();
    for (const id of ["new", "https://example.com", "a; exit", b + "/a"]) {
      expect(() => destination("codex", id)).toThrow();
    }
  });
  it("signs in one approved tab once and lets a code expire", () => {
    let now = 0;
    const clients = pairing(() => now);
    const first = "a".repeat(64);
    const second = "b".repeat(64);
    const { code } = clients.redeem(first) as { code: string };
    expect(() => clients.approve("wrong")).toThrow();
    expect(clients.redeem(first)).toEqual({ code });
    clients.approve(code);
    expect(() => clients.approve(code)).toThrow();
    expect(clients.redeem(second)).not.toEqual({ approved: true });
    expect(clients.redeem(first)).toEqual({ approved: true });
    expect(clients.redeem(first)).not.toEqual({ approved: true });
    const late = clients.redeem(second) as { code: string };
    now = 120001;
    expect(() => clients.approve(late.code)).toThrow();
    expect(() => clients.redeem("short")).toThrow();
  });
});

it("uses the Interview Vim profile, keeps edits and refuses paths outside practice", () => {
  const home = mkdtempSync(join(tmpdir(), "interview-"));
  try {
    expect(interviewProfile(home)).toBeUndefined();
    const profile = join(home, "profile");
    const installed = join(home, ".vimrc-interview");
    writeFileSync(profile, "set number");
    symlinkSync(profile, installed);
    expect(interviewProfile(home)).toBe(installed);
    rmSync(installed);
    const dir = join(home, "apps/tooling/dotfiles/home");
    mkdirSync(dir, { recursive:true });
    const rc = join(dir, "vimrc-interview");
    writeFileSync(rc, "set number");
    expect(interviewProfile(home)).toBe(rc);
    const alt = join(home, "custom");
    mkdirSync(alt);
    writeFileSync(join(alt, "vimrc"), "");
    writeFileSync(join(alt, "vimrc-interview"), "set number");
    symlinkSync(join(alt, "vimrc"), join(home, ".vimrc"));
    expect(interviewProfile(home)).toBe(realpathSync(join(alt, "vimrc-interview")));
    const file = exerciseFile(home, "parse-log", "pass");
    expect(readFileSync(file, "utf8")).toBe("pass");
    writeFileSync(file, "my answer");
    expect(exerciseFile(home, "parse-log", "pass")).toBe(file);
    expect(readFileSync(file, "utf8")).toBe("my answer");
    expect(() => exerciseFile(home, "../private", "")).toThrow();
    symlinkSync(file, join(home, "interview-practice/link.py"));
    expect(() => exerciseFile(home, "link", "")).toThrow();
  } finally { rmSync(home, { recursive:true, force:true }); }
});


it("resolves only one unarchived Claude desktop window for a CLI id", () => {
  const home = mkdtempSync(join(tmpdir(), "window-"));
  try {
    const dir = join(home, "Library/Application Support/Claude/claude-code-sessions/account/group");
    mkdirSync(dir, { recursive:true });
    const save = (id: string, isArchived: boolean) =>
      writeFileSync(join(dir, id + ".json"), JSON.stringify({ cliSessionId:a, sessionId:id, isArchived }));
    save("local_" + b, false);
    expect(claudeTarget(home, a)).toBe("local_" + b);
    save("local_" + c, false);
    expect(claudeTarget(home, a)).toBeUndefined();
    save("local_" + c, true);
    expect(claudeTarget(home, a)).toBe("local_" + b);
  } finally { rmSync(home, { recursive:true, force:true }); }
});

it("accepts only a bare local origin and reuses this server's panel tab", () => {
  const origin = "http://127.0.0.1:8737/";
  expect(plainOrigin(origin + "\n")).toBe(origin);
  for (const output of ["", origin + "#/today&token=x", "https://example.com/", "opened " + origin]) {
    expect(() => plainOrigin(output)).toThrow();
  }
  const other = { url:"http://127.0.0.1:9999/#/today?panel=x", browserPageId:"1" };
  const view = { url:origin + "#/jobs", browserPageId:"2" };
  const own = { url:origin + "#/today?panel=x", browserPageId:"3" };
  const exercises = { url:origin + "exercises?number=16", browserPageId:"4" };
  const report = { url:origin + "#/reports/latest", browserPageId:"5" };
  const window = { url:origin + "?panel=y#/today", browserPageId:"6" };
  const panelTab = { url:origin + "?panel=x#/jobs", browserPageId:"7" };
  expect(reusable([other, view, exercises, report, window, own, panelTab], origin, "x")).toBe(panelTab);
  expect(reusable([other, view, exercises, report, window, own], origin, "x")).toBeUndefined();
});

it("keeps the panel key in the query through sign-in and routes", () => {
  const key = "a".repeat(32);
  try {
    window.history.replaceState(null, "", "/#/today?panel=" + key);
    expect(capturePanel()).toBe(key);
    expect(window.location.search).toBe("?panel=" + key);
    window.history.replaceState(null, "", "/?panel=" + key + "#token=synthetic");
    captureToken();
    window.location.hash = "#/jobs";
    expect(window.location.search).toBe("?panel=" + key);
    window.history.replaceState(null, "", "/#/teach");
    expect(capturePanel()).toBe(key);
    expect(window.location.search + window.location.hash).toBe("?panel=" + key + "#/teach");
  } finally {
    sessionStorage.clear();
    window.history.replaceState(null, "", "/");
  }
});

it("names one socket per real data root, within the macOS limit", () => {
  const base = realpathSync(mkdtempSync("/tmp/roots-"));
  try {
    const a = join(base, "a"), b = join(base, "b"), link = join(base, "link");
    mkdirSync(a);
    mkdirSync(b);
    symlinkSync(a, link);
    const root = (set: string) => dataRoot({ HOME:base, CAREERBREW_HOME:set }, () => { throw new Error(); });
    expect([a, link, "~/a", "~/link", relative(process.cwd(), link)].map(root)).toEqual([a, a, a, a, a]);
    expect(dataRoot({}, () => { mkdirSync(join(base, "private")); return base; })).toBe(join(base, "private"));
    for (const bad of ["", " ", "~other/a", join(base, "missing")]) expect(() => root(bad)).toThrow();
    expect(target(a, base).path).not.toBe(target(b, base).path);
    expect(target(a, base).path.startsWith(base + "/.local/state/careerbrew/desktop/p4-")).toBe(true);
    // The Rust server computes this same digest (crates/web/src/desktop.rs).
    expect(target("/data/a").id).toBe("46d2cd93b6563c6305b5e8c071660b73");
    const long = target(a, "/h/" + "a".repeat(100));
    expect(long.dir).toBe("/tmp/careerbrew-desktop-" + process.getuid!());
    expect(Buffer.byteLength(long.path)).toBeLessThanOrEqual(103);
    mkdirSync(join(base, "open"), { mode:0o755 });
    chmodSync(join(base, "open"), 0o755);
    expect(() => privateDir(join(base, "open"))).toThrow();
  } finally { rmSync(base, { recursive:true, force:true }); }
});

it("refuses another root, and a code from another server", async () => {
  const handle = panel(async () => ({ message:"opened" }), "one");
  const tab = "a".repeat(64);
  for (const input of [{ op:"ping" }, { op:"ping", root:"two" }, { op:"pair", tab, port:8737 },
    { op:"pair", tab, root:"one" }]) {
    await expect(handle(input)).rejects.toThrow();
  }
  const { code } = await handle({ op:"pair", tab, port:8737, root:"one" }) as { code:string };
  expect(await handle({ op:"approve", code, root:"one" })).toEqual({ port:8737 });
  await expect(handle({ op:"pair", tab, port:9999, root:"one" })).rejects.toThrow();
  expect(await handle({ op:"pair", tab, port:8737, root:"one" })).toEqual({ approved:true });
});

describe("Orca worker identities in the current panel", () => {
  const full = "orca_session_id:" + c;
  const parent: Link = { ...link, host:"orca", id:c, target:c, label:"Coordinator" };
  const reads = { projects:async () => [], places:async () => [chat] };
  const list = async (handle: ReturnType<typeof panel>) =>
    (await handle({ op:"list" }) as { rows:{ key:string; parent?:string; label:string; attention:string }[] }).rows;

  it("keeps the parent when the worker names its Orca chat the other way", async () => {
    for (const [stored, other] of [[full, c], [c, full]]) {
      const handle = panel(undefined, "", reads);
      await handle({ op:"track", link:{ ...link, parent:other } });
      await handle({ op:"track", link:{ ...parent, id:stored } });
      const shown = await list(handle);
      expect(shown.map(r => r.label)).toEqual(["Coordinator", "Review"]);
      expect(shown[1].parent).toBe(shown[0].key);
    }
  });

  it("updates one Orca registration through a handover without keeping an old question", async () => {
    const handle = panel(undefined, "", reads);
    await handle({ op:"track", link:{ ...parent, attention:"now" } });
    await handle({ op:"track", link:{ ...link, parent:c } });
    const before = await list(handle);
    await handle({ op:"track", link:{ ...parent, id:full, label:"Updated" } });
    const current = await list(handle);
    expect(current).toEqual([{ ...before[0], label:"Updated", attention:"working" }, before[1]]);
    const { links } = await handle({ op:"retire" }) as { links:Link[] };
    expect(links).toHaveLength(2);
    const next = panel(undefined, "", reads);
    for (const item of links) await next({ op:"track", link:item });
    const restored = await list(next);
    expect(restored.map(r => r.label)).toEqual(["Updated", "Review"]);
    expect(restored[1].parent).toBe(restored[0].key);
    await next({ op:"end", id:full });
    expect(await list(next)).toEqual([{ ...restored[1], parent:undefined }]);
  });

  it("ends an Orca chat with either spelling and keeps unrelated workers", async () => {
    for (const [stored, other] of [[full, c], [c, full]]) {
      const handle = panel(undefined, "", reads);
      await handle({ op:"track", link:{ ...parent, id:stored } });
      await handle({ op:"track", link });
      const before = await list(handle);
      await handle({ op:"end", id:other });
      expect(await list(handle)).toEqual([before[1]]);
      await expect(handle({ op:"focus", key:before[0].key })).rejects.toThrow("Unknown row.");
    }
  });

  it("recognizes the same project without a live Orca list and respects its end", () => {
    for (const [stored, other] of [[full, c], [c, full]]) {
      const links = new Map<string, Link>();
      track(links, { ...parent, id:stored });
      const same = { ...project, id:other };
      expect(rows([same], links, []).map(r => r.label)).toEqual(["Coordinator"]);
      expect(rows([{ ...same, state:"ended" }], links, [])).toEqual([]);
    }
  });

  it("leaves an exact Codex registration intact when its Orca neighbour returns", async () => {
    const handle = panel(undefined, "", reads);
    await handle({ op:"track", link:{ ...link, id:c, target:c } });
    await handle({ op:"track", link:{ ...parent, id:full } });
    const before = await list(handle);
    await handle({ op:"track", link:{ ...parent, label:"Updated" } });
    expect(await list(handle)).toEqual([before[0], { ...before[1], label:"Updated" }]);
    await handle({ op:"end", id:full });
    expect(await list(handle)).toEqual([before[0]]);
  });

  it("rejects cycles through either spelling before storing a link", () => {
    const links = new Map<string, Link>();
    expect(() => track(links, { ...parent, parent:full })).toThrow("Circular");
    track(links, { ...link, parent:full });
    expect(() => track(links, { ...parent, parent:a })).toThrow("Circular");
    expect([...links.keys()]).toEqual([a]);
    track(links, parent);
    expect(() => track(links, { ...parent, id:full, parent:a })).toThrow("Circular");
    expect(links.get(c)?.parent).toBeUndefined();
  });

  const codex = { ...link, id:c, target:c, label:"Codex parent" };
  const orca = { ...parent, id:full };

  it("keeps both registrations whichever app first claims the same key", async () => {
    for (const [first, second] of [[c, full], [full, c]]) {
      for (const otherFirst of [false, true]) {
        const handle = panel(undefined, "", reads);
        const other = { ...codex, id:first };
        const original = { ...parent, id:first, parent:a };
        const updated = { ...original, id:second, label:"Updated", attention:"now" };
        await handle({ op:"track", link });
        const sequence = otherFirst ? [other, original, updated] : [original, updated, other];
        for (const worker of sequence) await handle({ op:"track", link:worker });
        const check = async (service: ReturnType<typeof panel>) => {
          const current = await list(service);
          expect(current.map(r => r.label).sort()).toEqual(["Codex parent", "Review", "Updated"]);
          expect(current.find(r => r.label === "Updated")).toMatchObject({
            parent:current.find(r => r.label === "Review")!.key, attention:"now",
          });
        };
        await check(handle);
        const { links } = await handle({ op:"retire" }) as { links:Link[] };
        const replacement = panel(undefined, "", reads);
        for (const worker of links) await replacement({ op:"track", link:worker });
        await check(replacement);
        await replacement({ op:"end", id:first });
        await replacement({ op:"end", id:first });
        expect((await list(replacement)).map(r => r.label)).toEqual(["Review", "Updated"]);
        await replacement({ op:"end", id:second });
        expect((await list(replacement)).map(r => r.label)).toEqual(["Review"]);
      }
    }
  });

  it.each([true, false])("keeps the original parent through a collision (child arrives first %s)", async childFirst => {
    for (const [first, second, taken, kept] of [[c, full, c, full], [full, c, full, c], [c, full, full, c], [full, c, c, full]]) {
      for (const named of [first, second]) {
        const handle = panel(undefined, "", reads);
        const other = { ...codex, id:taken };
        const pair = [{ ...parent, id:first }, { ...link, parent:named }];
        for (const worker of childFirst ? pair.reverse() : pair) await handle({ op:"track", link:worker });
        await handle({ op:"track", link:{ ...parent, id:second, label:"Updated" } });
        const check = async (service: ReturnType<typeof panel>) => {
          const current = await list(service);
          const owner = current.find(r => r.label === "Updated");
          expect(owner).toBeDefined();
          expect(current.find(r => r.label === "Review")?.parent).toBe(owner!.key);
        };
        await check(handle);
        await handle({ op:"track", link:other });
        await check(handle);
        const update = { ...link, parent:named, attention:"now" };
        await handle({ op:"track", link:update });
        await check(handle);
        expect((await list(handle)).find(r => r.label === "Review")?.attention).toBe("now");
        const { links } = await handle({ op:"retire" }) as { links:Link[] };
        const replacement = panel(undefined, "", reads);
        for (const worker of links) await replacement({ op:"track", link:worker });
        await check(replacement);
        await replacement({ op:"track", link:{ ...update, attention:"working" } });
        await check(replacement);
        await replacement({ op:"end", id:taken });
        await check(replacement);
        await replacement({ op:"end", id:kept });
        expect((await list(replacement)).map(r => [r.label, r.parent])).toEqual([["Review", undefined]]);
      }
    }
  });

  it("restores a valid parent chain even when the exact parent arrives last", async () => {
    const handle = panel(undefined, "", reads);
    const child = { ...link, parent:c };
    for (const worker of [child, orca, codex]) await handle({ op:"track", link:worker });
    // The child found Orca before Codex arrived. A silent move would allow this cycle.
    await expect(handle({ op:"track", link:{ ...orca, parent:a } })).rejects.toThrow("Circular");
    // Resending the original status must not silently reparent the child.
    await handle({ op:"track", link:child });
    await expect(handle({ op:"track", link:{ ...orca, parent:a } })).rejects.toThrow("Circular");
    // Detach first, then name Codex. The saved order stays child, Orca, Codex.
    await handle({ op:"track", link });
    expect((await list(handle)).find(r => r.label === "Review")?.parent).toBeUndefined();
    await handle({ op:"track", link:child });
    await handle({ op:"track", link:{ ...orca, parent:a } });
    const before = await list(handle);
    expect(before.map(r => r.label)).toEqual(["Codex parent", "Review", "Coordinator"]);
    const { links } = await handle({ op:"retire" }) as { links:Link[] };
    const replacement = panel(undefined, "", reads);
    for (const worker of links) await replacement({ op:"track", link:worker });
    const after = await list(replacement);
    expect(after.map(r => r.label)).toEqual(before.map(r => r.label));
    expect(after[1].parent).toBe(after[0].key);
    expect(after[2].parent).toBe(after[1].key);
  });

  it("does not move the child of an ended project to a different app", () => {
    const links = new Map<string, Link>();
    for (const worker of [codex, orca, { ...link, parent:c }]) track(links, worker);
    const ended = { ...project, id:c, state:"ended" };
    for (const places of [[], [chat]]) {
      const current = rows([ended], links, places);
      expect(current.map(r => r.label)).toEqual(["Coordinator", "Review"]);
      expect(current[1].parent).toBeUndefined();
    }
  });

  it("keeps a closed parent separate after retries, updates and handover", async () => {
    const handle = panel(undefined, "", reads);
    for (const worker of [codex, orca, { ...link, parent:c }]) await handle({ op:"track", link:worker });
    await handle({ op:"end", id:c });
    const current = await list(handle);
    await handle({ op:"end", id:c });
    expect(await list(handle)).toEqual(current);
    expect(current[1].parent).toBeUndefined();
    await handle({ op:"track", link:{ ...orca, label:"Updated" } });
    const { links } = await handle({ op:"retire" }) as { links:Link[] };
    const replacement = panel(undefined, "", reads);
    for (const worker of links) await replacement({ op:"track", link:worker });
    await replacement({ op:"end", id:c });
    const restored = await list(replacement);
    expect(restored.map(r => r.label)).toEqual(["Updated", "Review"]);
    expect(restored[1].parent).toBeUndefined();
    await replacement({ op:"end", id:full });
    expect(await list(replacement)).toEqual([restored[1]]);
  });

  it("rejects a new exact self-parent even if the other spelling exists", () => {
    const links = new Map<string, Link>();
    track(links, orca);
    expect(() => track(links, { ...codex, parent:c })).toThrow("Circular");
    expect([...links.keys()]).toEqual([full]);
  });

  it("does not alias a Codex UUID or an independent project ID to an Orca target", async () => {
    for (const separate of [{ ...link, id:c, target:c }, { ...parent, target:b }]) {
      const handle = panel(undefined, "", reads);
      await handle({ op:"track", link:separate });
      await handle({ op:"track", link:{ ...link, parent:full } });
      const before = await list(handle);
      expect(before).toHaveLength(2);
      expect(before[1].parent).toBeUndefined();
      await handle({ op:"track", link:{ ...parent, id:full } });
      const current = await list(handle);
      expect(current).toHaveLength(3);
      expect(current[0]).toEqual(before[0]);
      expect(current[2].parent).toBe(current[1].key);
      await handle({ op:"end", id:full });
      expect(await list(handle)).toEqual(before);
    }
  });
});

it("asks Orca only after an Orca window or worker registered", async () => {
  let asked = 0;
  const handle = panel(undefined, "", { projects: async () => [project], places: async () => { asked++; return []; } });
  await handle({ op:"track", link });
  await handle({ op:"window", key:"a".repeat(32), host:"claude" });
  await handle({ op:"list" });
  expect(asked).toBe(0);
  await handle({ op:"window", key:"b".repeat(32), host:"orca" });
  await handle({ op:"list" });
  expect(asked).toBe(1);
});

// Runs the real daemon processes, with a stand-in CLI that names its data root.
it("keeps two data roots apart under one home, also after a restart", async () => {
  const home = realpathSync(mkdtempSync("/tmp/homes-"));
  const children: ChildProcess[] = [];
  try {
    const bin = join(home, "bin");
    mkdirSync(bin);
    writeFileSync(join(bin, "careerbrew"), '#!/bin/sh\n'
      + 'printf \'{"sessions":[{"id":"one","state":"live","project":"%s","attention":"working"}]}\' '
      + '"$(basename "$CAREERBREW_HOME")"\n', { mode:0o755 });
    const roots = ["personal", "corporate"].map(name => {
      mkdirSync(join(home, name));
      return target(join(home, name), home);
    });
    const start = (to: (typeof roots)[number]) => {
      children.push(spawn(process.execPath, [join(__dirname, "work.ts"), "serve"], {
        stdio:"ignore", env:{ HOME:home, CAREERBREW_HOME:to.root, PATH:bin + ":/usr/bin:/bin" },
      }));
    };
    const labels = async (to: (typeof roots)[number]) =>
      (await control(to, { op:"list" }) as unknown as { rows: { label:string }[] }).rows.map(row => row.label);
    for (const to of roots) {
      privateDir(to.dir);
      await daemon(to, start);
    }
    expect(await labels(roots[0])).toEqual(["personal"]);
    expect(await labels(roots[1])).toEqual(["corporate"]);
    await expect(control({ ...roots[1], path:roots[0].path }, { op:"list" })).rejects.toThrow("refused");
    // A killed daemon leaves its socket behind. The next start replaces it.
    const gone = new Promise(done => children[0].on("exit", done));
    children[0].kill("SIGKILL");
    await gone;
    await daemon(roots[0], start);
    expect(await labels(roots[0])).toEqual(["personal"]);
    expect(children).toHaveLength(3);
  } finally {
    for (const child of children) child.kill("SIGKILL");
    rmSync(home, { recursive:true, force:true });
  }
}, 30000);

it("answers one fixed request per connection and refuses the rest", async () => {
  const dir = mkdtempSync(join(tmpdir(), "panel-"));
  const path = join(dir, "s");
  const server = listen(path, panel(async () => ({ message:"opened" })));
  const ask = (line: string) => new Promise<string>((resolve, reject) => {
    const socket = connect(path);
    let data = "";
    socket.setEncoding("utf8");
    socket.on("connect", () => socket.write(line + "\n"));
    socket.on("data", chunk => { data += chunk; });
    socket.on("error", reject);
    socket.on("close", () => resolve(data));
  });
  try {
    await new Promise(done => server.on("listening", done));
    expect(JSON.parse(await ask('{"op":"ping"}'))).toEqual({ ok:true });
    expect(JSON.parse(await ask('{"op":"vim","window":""}'))).toEqual({ message:"opened", ok:true });
    for (const bad of ["not json", '{"op":"run"}', '{"op":"window","key":"x","host":"codex"}']) {
      expect(JSON.parse(await ask(bad))).toEqual({ ok:false });
    }
    // The daemon drops an oversized line: the caller sees a close or a reset.
    expect(await ask("x".repeat(5000)).catch(() => "")).toBe("");
  } finally {
    server.close();
    rmSync(dir, { recursive:true, force:true });
  }
});

// Run the last adapter without the shared terminal lock, including its
// original command, queue and retirement code.
function previousAdapter(home: string) {
  const source = join(home, "old");
  const revision = "627a4e3aa1e70113db4fd2c0a0c65b62a3020bc8";
  mkdirSync(source);
  writeFileSync(join(source, "package.json"), '{"type":"module"}');
  for (const name of ["host.ts", "interview.ts", "server.ts", "sessions.ts", "work.ts"]) {
    writeFileSync(join(source, name), execFileSync("git", ["show", revision + ":web/src/desktop/" + name]));
  }
  return source;
}

// A real daemon with a stand-in CLI whose current lesson is exercise "bee".
// Each data root gets its own daemon under one home, and an Orca stand-in
// records every terminal request.
async function lessons(names: string[], run: (at: {
  home: string; log: () => string;
  open: (name: string, extra: object) => Promise<{ message: string; command?: string }>;
}) => Promise<void>, previous = false) {
  const home = realpathSync(mkdtempSync("/tmp/drafts-"));
  const daemons = new Map<string, ReturnType<typeof target>>();
  const children: ChildProcess[] = [];
  try {
    const bin = join(home, "bin"), checkout = join(home, "checkout");
    mkdirSync(bin);
    mkdirSync(join(checkout, "private"), { recursive:true });
    // The CLI can name its checkout through a link.
    symlinkSync(checkout, join(home, "current"));
    writeFileSync(join(home, ".vimrc-interview"), "set number");
    writeFileSync(join(bin, "careerbrew"), '#!/bin/sh\nif [ "$1" = where ]; then echo "$HOME/current"; exit; fi\n'
      + 'if [ "$(basename "$CAREERBREW_HOME")" = fresh ]; then echo \'{"kind":"goal"}\'; exit; fi\n'
      + 'printf \'{"kind":"exercise","id":"exercise:bee","exercise":{"id":"bee","starter":"%s"}}\' '
      + '"$(basename "$CAREERBREW_HOME")"\n', { mode:0o755 });
    writeFileSync(join(bin, "orca"), '#!/bin/sh\necho "$*" >>"$HOME/orca.log"\n'
      + 'echo \'{"ok":true,"result":{"terminals":[],"terminal":{"handle":"t"}}}\'\n', { mode:0o755 });
    const source = previous ? previousAdapter(home) : __dirname;
    for (const name of names) {
      const root = name === "private" ? join(checkout, "private") : join(home, name);
      mkdirSync(root, { recursive:true });
      const to = target(root, home);
      privateDir(to.dir);
      await daemon(to, at => {
        children.push(spawn(process.execPath, [join(source, "work.ts"), "serve"], {
          stdio:"ignore", env:{ HOME:home, CAREERBREW_HOME:at.root, PATH:bin + ":/usr/bin:/bin" },
        }));
      });
      if (previous) {
        writeFileSync(join(bin, "lsof"), '#!/bin/sh\n[ "$3" = "' + to.path + '" ] || exit 1\necho '
          + children[0].pid + "\n", { mode:0o755 });
      }
      await control(to, { op:"window", key:"a".repeat(32), host:"orca", tree:"id:tree" });
      daemons.set(name, to);
    }
    await run({
      home,
      log: () => existsSync(join(home, "orca.log")) ? readFileSync(join(home, "orca.log"), "utf8") : "",
      open: async (name, extra) => await control(daemons.get(name)!, { op:"vim", window:"a".repeat(32), ...extra }) as
        unknown as { message:string; command?:string },
    });
  } finally {
    if (previous) for (const to of daemons.values()) await control(to, { op:"retire" }).catch(() => undefined);
    for (const child of children) child.kill("SIGKILL");
    rmSync(home, { recursive:true, force:true });
  }
}

it("opens no editor when the displayed exercise is no longer current", async () => {
  await lessons(["private"], async ({ home, log, open }) => {
    expect((await open("private", { expected:"ay" })).message).toContain("Load the current step");
    expect(existsSync(join(home, "interview-practice"))).toBe(false);
    expect(log()).toBe("");
    for (const expected of ["../bee", "", 1]) await expect(open("private", { expected })).rejects.toThrow();
    expect((await open("private", { expected:"bee" })).message).toBe("Requested Interview Vim in Orca.");
    expect(readFileSync(join(home, "interview-practice/bee.py"), "utf8")).toBe("private");
  });
}, 30000);

it.each(["workspace", "draft", "data folder"])("lets a different %s open during an Orca lookup", async difference => {
  await lessons(["private", "other"], async ({ home, open }) => {
    const bin = join(home, "bin");
    // The first list call records whether the other lookup can proceed
    // before the first one returns. Both calls stay below the socket timeout.
    writeFileSync(join(bin, "orca"), `#!/bin/sh
case "$1 $2" in
  "agent show") result='{"places":[{"worktreeId":"${difference === "workspace" ? "elsewhere" : "tree"}"}]}' ;;
  "terminal list")
    if mkdir "$HOME/first" 2>/dev/null; then
      for i in $(seq 30); do [ ! -e "$HOME/second" ] || break; sleep 0.02; done
      if [ -e "$HOME/second" ]; then touch "$HOME/overlap"; fi
    else
      touch "$HOME/second"
    fi
    result='{"terminals":[]}' ;;
  "terminal create") result='{"terminal":{"handle":"one"}}' ;;
  *) exit 1 ;;
esac
echo "{\\"ok\\":true,\\"result\\":$result}"
`);
    const env = { HOME:home, CAREERBREW_HOME:join(home, "checkout/private"),
      PATH:bin + ":/usr/bin:/bin", ORCA_AGENT_SESSION_ID:a };
    await Promise.all([
      promisify(execFile)(process.execPath, [join(__dirname, "work.ts"), "practice", difference === "draft" ? "ant" : "bee"], { env }),
      open(difference === "data folder" ? "other" : "private", {}),
    ]);
    expect(existsSync(join(home, "overlap"))).toBe(true);
  });
}, 15000);

it.each(["normal", "terminal", "interrupted", "update", "queued", "claim", "release", "old removal"])("shares one Orca terminal for the same draft (%s)", async state => {
  await lessons(["private"], async ({ home, log, open }) => {
    const file = exerciseFile(home, "bee", "saved draft\n");
    const bin = join(home, "bin");
    // Pause the first empty snapshot until the other caller sees it, or until
    // the first caller must finish by itself because the launches are serialized.
    writeFileSync(join(bin, "orca"), `#!/bin/sh
echo "$*" >>"$HOME/orca.log"
case "$1 $2" in
  "agent show") result='{"places":[{"worktreeId":"tree"}]}' ;;
  "worktree show") result='{"worktree":{"id":"tree"}}' ;;
  "terminal list")
    if [ -e "$HOME/created" ]; then
      result='{"terminals":[{"handle":"one","title":"Interview Vim · bee"}]}'
    else
      if mkdir "$HOME/first" 2>/dev/null; then
        for i in $(seq 25); do [ ! -e "$HOME/second" ] || break; sleep 0.02; done
      else
        touch "$HOME/second"
      fi
      result='{"terminals":[]}'
    fi ;;
  "terminal create") touch "$HOME/created"; result='{"terminal":{"handle":"one"}}' ;;
  "terminal switch") result='{"focus":{"navigated":true}}' ;;
  *) exit 1 ;;
esac
echo "{\\"ok\\":true,\\"result\\":$result}"
`);
    const env = { HOME:home, CAREERBREW_HOME:join(home, "checkout/private"),
      PATH:bin + ":/usr/bin:/bin", ORCA_AGENT_SESSION_ID:a };
    const work = join(__dirname, "work.ts");
    if (state === "claim" || state === "release" || state === "old removal") {
      // Interrupt the actual publication or final member removal. The old
      // command uses rmdir on the path after reading an obsolete timestamp.
      const hook = join(home, "interrupt.mjs");
      writeFileSync(hook, `import fs from "node:fs";
import { syncBuiltinESMExports } from "node:module";
const dir = process.env.HOME + "/.local/state/careerbrew/desktop/";
const lock = dir + "practice.opening";
function published(path) {
  if (path !== lock) return;
  if (process.env.STOP === "claim") process.exit(77);
  if (process.env.STOP === "old removal") {
    try { fs.rmdirSync(lock); } catch { return; }
    fs.writeFileSync(process.env.HOME + "/removed", "");
    process.exit(78);
  }
}
const mkdir = fs.mkdirSync, link = fs.symlinkSync, remove = fs.rmdirSync;
fs.mkdirSync = (path, ...args) => {
  const result = mkdir(path, ...args);
  published(path);
  return result;
};
fs.symlinkSync = (source, path, ...args) => {
  const result = link(source, path, ...args);
  published(path);
  return result;
};
fs.rmdirSync = (path, ...args) => {
  const result = remove(path, ...args);
  if (process.env.STOP === "release" && (path.startsWith(lock + "/") ||
      path.startsWith(dir + "practice.members/"))) process.exit(77);
  return result;
};
syncBuiltinESMExports();
`);
      const cmd = promisify(execFile)(process.execPath, ["--import", hook, work, "exercise"], { env:{ ...env, STOP:state } });
      if (state === "old removal") {
        await cmd.catch(() => undefined);
        expect(existsSync(join(home, "removed"))).toBe(false);
      } else {
        await expect(cmd).rejects.toMatchObject({ code:77 });
        const dir = join(home, ".local/state/careerbrew/desktop");
        for (const name of readdirSync(dir)) {
          const path = join(dir, name);
          if (!lstatSync(path).isDirectory()) continue;
          for (const entry of readdirSync(path)) utimesSync(join(path, entry), 1, 1);
          utimesSync(path, 1, 1);
        }
      }
      await open("private", {});
    } else if (state === "queued") {
      // Release the old command at its first mkdir only when the panel
      // has already read an empty terminal list.
      const barrier = join(home, "queued.mjs");
      writeFileSync(barrier, `import fs from "node:fs";
import { syncBuiltinESMExports } from "node:module";
const mkdir = fs.mkdirSync;
fs.mkdirSync = (path, ...args) => {
  if (String(path).endsWith("/practice.opening")) {
    fs.writeFileSync(process.env.HOME + "/waiting", "");
    for (let n = 0; n < 200 && !fs.existsSync(process.env.HOME + "/first"); n++)
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 10);
  }
  return mkdir(path, ...args);
};
syncBuiltinESMExports();
`);
      const queued = promisify(execFile)(process.execPath,
        ["--import", barrier, join(previousAdapter(home), "work.ts"), "exercise"], { env });
      await expect.poll(() => existsSync(join(home, "waiting")), { interval:10 }).toBe(true);
      await Promise.all([queued, open("private", {})]);
    } else if (state !== "interrupted") {
      const caller = state === "terminal" ? { ...env, ORCA_AGENT_SESSION_ID:undefined, ORCA_TERMINAL_HANDLE:"t" } : env;
      const button = open("private", {});
      if (state === "update") await expect.poll(() => existsSync(join(home, "first")), { interval:10 }).toBe(true);
      await Promise.all([promisify(execFile)(process.execPath, [work, "exercise"], { env:caller }), button]);
    } else {
      // Both processes can see the abandoned lock before either removes it.
      // Synchronize their reads of the old timestamp without delaying cleanup.
      const dir = join(home, ".local/state/careerbrew/desktop");
      const key = createHash("sha256").update(JSON.stringify(["id:tree", "Interview Vim · bee"])).digest("hex");
      const lock = join(dir, "practice-" + key + ".opening");
      mkdirSync(lock, { recursive:true });
      const marker = join(lock, "2147483647-" + "a".repeat(32));
      mkdirSync(marker);
      utimesSync(marker, 1, 1);
      utimesSync(lock, 1, 1);
      const barrier = join(home, "barrier.mjs");
      writeFileSync(barrier, `import fs from "node:fs";
import { syncBuiltinESMExports } from "node:module";
const read = fs.lstatSync;
fs.lstatSync = (path, ...args) => {
  const file = read(path, ...args);
  if (file?.mtimeMs === 1000 && String(path).includes(".opening")) {
    const base = process.env.HOME + "/reader-";
    fs.writeFileSync(base + process.env.SIDE, "");
    for (let n = 0; n < 100 && !fs.existsSync(base + (1 - process.env.SIDE)); n++)
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 10);
  }
  return file;
};
syncBuiltinESMExports();
`);
      const both = await Promise.allSettled(["0", "1"].map(SIDE => promisify(execFile)(process.execPath,
        ["--import", barrier, work, "exercise"], { env:{ ...env, SIDE } })));
      expect(["reader-0", "reader-1"].every(name => existsSync(join(home, name)))).toBe(true);
      expect(both.map(result => result.status)).toEqual(["fulfilled", "fulfilled"]);
      expect(existsSync(join(dir, "practice-" + key + ".opening"))).toBe(false);
    }
    expect(lstatSync(join(home, ".local/state/careerbrew/desktop/practice.opening"), { throwIfNoEntry:false })).toBeUndefined();
    const requests = log().split("\n");
    expect(requests.filter(line => line.startsWith("terminal create "))).toHaveLength(1);
    expect(requests.filter(line => line.startsWith("terminal switch --terminal one "))).toHaveLength(state === "claim" ? 0 : 1);
    expect(readFileSync(file, "utf8")).toBe("saved draft\n");
  }, state === "update");
}, 15000);

it.each(["fresh", "aged"])("respects the %s lock from a pre-update chat command", async age => {
  await lessons(["private"], async ({ home, log, open }) => {
    const lock = join(home, ".local/state/careerbrew/desktop/practice.opening");
    mkdirSync(lock, { recursive:true });
    if (age === "aged") utimesSync(lock, 1, 1);
    expect((await open("private", {})).message).toContain("In this app’s terminal");
    expect(existsSync(lock)).toBe(true);
    expect(log()).not.toContain("terminal create");
    rmSync(lock, { recursive:true });
    expect((await open("private", {})).message).toBe("Requested Interview Vim in Orca.");
  });
}, 15000);

it("leaves an unrelated link at the previous lock path untouched", async () => {
  await lessons(["private"], async ({ home, log, open }) => {
    const dir = join(home, ".local/state/careerbrew/desktop");
    const lock = join(dir, "practice.opening");
    const other = join(home, "unrelated");
    mkdirSync(other);
    mkdirSync(dir, { recursive:true });
    symlinkSync(other, lock);
    expect((await open("private", {})).message).toContain("In this app’s terminal");
    expect(realpathSync(lock)).toBe(other);
    expect(readdirSync(other)).toEqual([]);
    expect(log()).not.toContain("terminal create");
  });
}, 15000);

it("keeps the old panel and returns an in-app command when the listener is ambiguous", async () => {
  await lessons(["private"], async ({ home, log, open }) => {
    const bin = join(home, "bin");
    writeFileSync(join(bin, "lsof"), "#!/bin/sh\necho 101\necho 102\n");
    writeFileSync(join(bin, "orca"), `#!/bin/sh
echo "$*" >>"$HOME/orca.log"
echo '{"ok":true,"result":{"places":[{"worktreeId":"tree"}],"terminals":[],"terminal":{"handle":"t"}}}'
`);
    const env = { HOME:home, CAREERBREW_HOME:join(home, "checkout/private"),
      PATH:bin + ":/usr/bin:/bin", ORCA_AGENT_SESSION_ID:a };
    const { stdout } = await promisify(execFile)(process.execPath, [join(__dirname, "work.ts"), "exercise"], { env });
    expect(stdout).toContain("In this app’s terminal");
    expect(log()).not.toContain("terminal create");
    expect((await open("private", {})).message).toBe("Requested Interview Vim in Orca.");
    expect(log().split("terminal create")).toHaveLength(2);
  }, true);
}, 15000);

it("keeps the drafts and terminals of two data roots apart", async () => {
  await lessons(["private", "work", "other"], async ({ home, log, open }) => {
    for (const name of ["private", "work", "other"]) await open(name, {});
    const scopes = ["work", "other"].map(name => target(join(home, name), home).id.slice(0, 16));
    const read = (dir: string) => readFileSync(join(home, "interview-practice", dir, "bee.py"), "utf8");
    expect([read(""), read(scopes[0]), read(scopes[1])]).toEqual(["private", "work", "other"]);
    const created = log().split("\n").filter(line => line.startsWith("terminal create"));
    expect(created[0]).toContain("--title Interview Vim · bee --command");
    expect(created[0]).toMatch(/work\.ts" edit bee /);
    for (const n of [0, 1]) {
      expect(created[n + 1]).toContain("--title Interview Vim · bee · " + scopes[n] + " --command");
      expect(created[n + 1]).toContain('work.ts" edit-in ' + scopes[n] + " bee ");
    }
    expect(log()).not.toContain(home);
  });
}, 30000);

it("treats a link to the checkout's own data folder as the default", () => {
  const base = realpathSync(mkdtempSync("/tmp/scope-"));
  try {
    mkdirSync(join(base, "checkout/private"), { recursive:true });
    mkdirSync(join(base, "other"));
    symlinkSync(join(base, "checkout"), join(base, "current"));
    const scope = (set: string | undefined, checkout = "current") =>
      draftScope({ CAREERBREW_HOME:set }, () => join(base, checkout));
    expect(scope(undefined)).toBe("");
    expect(scope(join(base, "checkout/private"))).toBe("");
    expect(scope(join(base, "current/private"), "checkout")).toBe("");
    expect(scope(join(base, "other"))).toBe(target(join(base, "other")).id.slice(0, 16));
    // A checkout without its own data folder never claims another one.
    expect(scope(join(base, "other"), "missing")).not.toBe("");
    expect(() => exerciseFile(base, "bee", "", "../x")).toThrow();
  } finally { rmSync(base, { recursive:true, force:true }); }
});

it("opens general practice without pulling the current personal lesson", async () => {
  await lessons(["private"], async ({ home, log, open }) => {
    expect((await open("private", { general:true })).message).toBe("Requested Interview Vim in Orca.");
    expect(log()).toContain("Interview Vim · practice");
    expect(readFileSync(join(home, "interview-practice/practice.py"), "utf8")).toBe("");
    expect(existsSync(join(home, "interview-practice/bee.py"))).toBe(false);
  });
}, 30000);

it("offers a scratch file when Practice has no exercise and refuses a stale lesson", async () => {
  await lessons(["fresh"], async ({ home, log, open }) => {
    expect((await open("fresh", { expected:"bee" })).message).toContain("Load the current step");
    expect(log()).toBe("");
    expect((await open("fresh", {})).message).toBe("Requested Interview Vim in Orca.");
    const scope = target(join(home, "fresh"), home).id.slice(0, 16);
    expect(readFileSync(join(home, "interview-practice", scope, "practice.py"), "utf8")).toBe("");
  });
}, 30000);

it("gives the daemon no caller identity", () => {
  const caller = { ORCA_AGENT_SESSION_ID:a, ORCA_TERMINAL_HANDLE:"t", CODEX_THREAD_ID:b, CLAUDE_CODE_SESSION_ID:c };
  expect(daemonEnv("/data", { ...caller, PATH:"/bin" })).toEqual({ CAREERBREW_HOME:"/data", PATH:"/bin" });
});

// Real daemons with stand-in CLIs. `spawnFrom` runs the daemon code in a folder.
async function upgrade(run: (at: {
  home: string; to: ReturnType<typeof target>; children: ChildProcess[];
  spawnFrom: (dir: string) => () => void; labels: () => Promise<string[]>;
}) => Promise<void>) {
  const home = realpathSync(mkdtempSync("/tmp/builds-"));
  const children: ChildProcess[] = [];
  try {
    const bin = join(home, "bin");
    mkdirSync(bin);
    mkdirSync(join(home, "data"));
    writeFileSync(join(bin, "careerbrew"), '#!/bin/sh\necho \'{"sessions":[]}\'\n', { mode:0o755 });
    writeFileSync(join(bin, "orca"), '#!/bin/sh\necho "$*" >>"$HOME/orca.log"\n'
      + 'echo \'{"ok":true,"result":{"agents":[]}}\'\n', { mode:0o755 });
    const to = target(join(home, "data"), home);
    privateDir(to.dir);
    await run({
      home, to, children,
      spawnFrom: dir => () => {
        children.push(spawn(process.execPath, [join(dir, "work.ts"), "serve"], {
          stdio:"ignore", env:{ HOME:home, CAREERBREW_HOME:to.root, PATH:bin + ":/usr/bin:/bin" },
        }));
      },
      labels: async () =>
        (await control(to, { op:"list" }) as unknown as { rows: { label:string }[] }).rows.map(row => row.label),
    });
  } finally {
    for (const child of children) child.kill("SIGKILL");
    rmSync(home, { recursive:true, force:true });
  }
}

// The released bridge, run from its own revision, with stand-in host programs.
async function releasedBridge(home: string, root: string, children: ChildProcess[]) {
  // This revision still serves panel.html on a side origin and uses HTTP on panel.sock.
  const release = "c06f1163c2de81d132a2cbc6f8518c74ce749aef";
  const old = join(home, "old");
  const bin = join(home, "bin");
  mkdirSync(old);
  writeFileSync(join(old, "package.json"), '{"type":"module"}');
  for (const name of ["work.ts", "host.ts", "interview.ts", "server.ts", "sessions.ts", "panel.html"]) {
    writeFileSync(join(old, name), execFileSync("git", ["show", release + ":web/src/desktop/" + name]));
  }
  writeFileSync(join(bin, "careerbrew"), '#!/bin/sh\n'
    + 'if [ "$1" = open ]; then echo http://127.0.0.1:21987/; else echo \'{"sessions":[]}\'; fi\n', { mode:0o755 });
  writeFileSync(join(bin, "orca"), '#!/bin/sh\necho "$*" >>"$HOME/orca.log"\n'
    + 'case "$1 $2 $3" in\n'
    + '  "agent show "*) result=\'{"places":[{"worktreeId":"tree"}]}\';;\n'
    + '  "browser tab list") result=$(cat "$HOME/tabs.json");;\n'
    + '  *) result=\'{"agents":[]}\';;\n'
    + 'esac\nprintf \'{"ok":true,"result":%s}\\n\' "$result"\n', { mode:0o755 });
  const env = { HOME:home, CAREERBREW_HOME:root, PATH:bin + ":/usr/bin:/bin" };
  const node = (dir: string, args: string[], extra = {}) =>
    promisify(execFile)(process.execPath, [join(dir, "work.ts"), ...args], { env:{ ...env, ...extra } });
  // A stand-in for the owner's terminal.
  const owner = (args: string[], answer: string) => new Promise<string>((resolve, reject) => {
    const tty = "data:text/javascript,process.stdin.isTTY=true;process.stdout.isTTY=true";
    execFile(process.execPath, ["--import", tty, join(__dirname, "work.ts"), ...args], { env },
      (error, out) => error ? reject(error) : resolve(out)).stdin!.end(answer);
  });
  children.push(spawn(process.execPath, [join(old, "work.ts"), "serve"], { env, stdio:"ignore" }));
  await expect.poll(() => existsSync(join(home, ".local/state/careerbrew/desktop/panel.sock"))).toBe(true);
  return { old, node, owner };
}

it("reuses and ends the released coordinator under the id its own start stored", async () => {
  await upgrade(async ({ home, to, children }) => {
    const { old, node, owner } = await releasedBridge(home, to.root, children);
    const stored = "orca_session_id:" + a;
    const chat = { ORCA_AGENT_SESSION_ID:stored };
    const url = (await node(old, ["start"], chat)).stdout.trim().split(" ").at(-1)!;
    const browser = { method:"POST", headers:{ Origin:new URL(url).origin, "X-Work-Browser":"a".repeat(32) } };
    const list = () => fetch(url + "list", browser);
    await node(old, ["pair", (await (await list()).json()).code]);
    await node(old, ["track", b, "claude", "local_" + b, "Worker", "working", stored]);
    // Each label with the label of its parent row.
    const tree = async () => {
      const { rows: found } = await (await list()).json() as { rows: { key:string; parent?:string; label:string }[] };
      return found.map(row => [row.label, found.find(other => other.key === row.parent)?.label ?? ""]);
    };
    const both = [["Work coordinator", ""], ["Worker", "Work coordinator"]];
    expect(await tree()).toEqual(both);
    await owner(["released"], "yes\n");
    await node(__dirname, ["start"], chat);
    expect(await tree()).toEqual(both);
    await node(__dirname, ["end", stored]);
    expect(await tree()).toEqual([["Worker", ""]]);
    // A registration under the bare id is the same chat. Either form ends it.
    for (const ended of [stored, a]) {
      await node(__dirname, ["track", stored, "orca", stored, "Work coordinator", "working"]);
      expect(await tree()).toEqual(both);
      await node(__dirname, ["track", a, "orca", a, "Coordinator", "working"]);
      // The old panel shows both forms of one chat as one row.
      expect(await tree()).toEqual(both);
      await node(__dirname, ["end", ended]);
      expect(await tree()).toEqual([["Worker", ""]]);
    }
    // The old list cannot be read, so a start adds no Orca entry that could be a second key.
    await node(__dirname, ["start"], chat);
    expect(await tree()).toEqual([["Worker", ""]]);
  });
}, 30000);

it("keeps one released panel and all its worker links on two upgrade starts", async () => {
  await upgrade(async ({ home, to, children }) => {
    const { old, node, owner } = await releasedBridge(home, to.root, children);
    const { stdout } = await node(old, ["start"]);
    const url = stdout.trim().split(" ").at(-1)!;
    const browser = { method:"POST", headers:{ Origin:new URL(url).origin, "X-Work-Browser":"a".repeat(32) } };
    const list = () => fetch(url + "list", browser);
    const { code } = await (await list()).json();
    await node(old, ["pair", code]);
    await node(old, ["track", a, "orca", a, "Coordinator", "working"]);
    await node(old, ["track", b, "claude", "local_" + b, "Worker", "working", a]);
    await node(old, ["track", c, "codex", c, "Nested worker", "working", b]);
    const roster = (await (await list()).json()).rows;
    expect(roster.map((row: { label:string }) => row.label)).toEqual(["Coordinator", "Worker", "Nested worker"]);
    expect(roster[1].parent).toBe(roster[0].key);
    expect(roster[2].parent).toBe(roster[1].key);
    writeFileSync(join(home, "tabs.json"), JSON.stringify({ tabs:[
      { url, title:"Work sessions", browserPageId:"released" },
      { url:"http://127.0.0.1:21987/#/today", title:"Unrelated", browserPageId:"other" },
    ] }));
    try {
      for (let n = 0; n < 2; n++) {
        await node(__dirname, ["start"], { ORCA_AGENT_SESSION_ID:"orca_session_id:" + a });
      }
      const commands = readFileSync(join(home, "orca.log"), "utf8").split("\n");
      expect(commands.filter(cmd => cmd.startsWith("browser tab create"))).toHaveLength(0);
      expect(commands.filter(cmd => cmd.startsWith("browser tab switch"))).toEqual([
        expect.stringContaining("--page released --focus"),
        expect.stringContaining("--page released --focus"),
      ]);
      expect(existsSync(to.path)).toBe(false);
      expect((await (await list()).json()).rows).toEqual(roster);

      // The old socket names no data folder, so nothing is sent until the owner says it is this one.
      const late = "44444444-4444-4444-4444-444444444444";
      const add = ["track", late, "codex", late, "Late worker", "working", b];
      await expect(node(__dirname, add)).rejects.toMatchObject({ stderr:expect.stringContaining("released panel") });
      expect((await (await list()).json()).rows).toEqual(roster);
      await owner(["released"], "yes\n");
      await node(__dirname, add);
      await node(__dirname, ["end", c]);
      const labels = async () => (await (await list()).json()).rows.map((row: { label:string }) => row.label);
      expect(await labels()).toEqual(["Coordinator", "Worker", "Late worker"]);

      // Another data folder cannot change this list.
      mkdirSync(join(home, "other"));
      const other = { CAREERBREW_HOME:join(home, "other") };
      const intruder = add.map(word => word === "Late worker" ? "Other folder" : word);
      await expect(node(__dirname, intruder, other)).rejects.toThrow();
      await expect(node(__dirname, ["end", late], other)).rejects.toThrow();
      expect(await labels()).toEqual(["Coordinator", "Worker", "Late worker"]);

      // A closed tab leaves the address, and the owner can still approve its code.
      writeFileSync(join(home, "tabs.json"), JSON.stringify({ tabs:[] }));
      const again = await node(__dirname, ["start"], { ORCA_AGENT_SESSION_ID:"orca_session_id:" + a });
      expect(again.stdout).toContain(url);
      expect(await labels()).toEqual(["Coordinator", "Worker", "Late worker"]);
      const fresh = () => fetch(url + "list", { ...browser, headers:{ ...browser.headers, "X-Work-Browser":"b".repeat(32) } });
      const pending = await (await fresh()).json();
      await owner(["approve"], pending.code + "\n");
      expect((await fresh()).status).toBe(200);
      expect(readFileSync(join(home, "orca.log"), "utf8")).not.toContain("browser tab create");
    } finally {
      if (existsSync(to.path)) await control(to, { op:"retire" });
    }
  });
}, 30000);

it("ends the owner’s answer when another released bridge takes the socket", async () => {
  await upgrade(async ({ home, to }) => {
    const socket = join(to.dir, "panel.sock");
    const servers: ReturnType<typeof createServer>[] = [];
    // A synthetic bridge that records what reaches it. A rename puts a later one on the same path.
    const bridge = async () => {
      const seen: string[] = [];
      const server = createServer(async (req, res) => {
        let body = "";
        for await (const chunk of req) body += chunk;
        seen.push(JSON.parse(body).op);
        res.end(JSON.stringify({ url:"http://127.0.0.1:21988/" }));
      });
      servers.push(server);
      const next = socket + "." + servers.length;
      await new Promise<void>(done => server.listen(next, done));
      renameSync(next, socket);
      return seen;
    };
    const env = { HOME:home, CAREERBREW_HOME:to.root, PATH:join(home, "bin") + ":/usr/bin:/bin" };
    const add = ["track", a, "codex", a, "Worker", "working"];
    const run = (args: string[], prompted?: () => Promise<unknown>) => new Promise<void>((resolve, reject) => {
      const tty = "data:text/javascript,process.stdin.isTTY=true;process.stdout.isTTY=true";
      const child = execFile(process.execPath, ["--import", tty, join(__dirname, "work.ts"), ...args], { env },
        error => error ? reject(error) : resolve());
      let out = "";
      let answering = false;
      child.stdout!.on("data", async chunk => {
        out += chunk;
        if (answering || !prompted || !out.includes("Type yes")) return;
        answering = true;
        await prompted();
        child.stdin!.end("yes\n");
      });
    });
    try {
      await bridge();
      let replacement: string[] = [];
      await expect(run(["released"], async () => { replacement = await bridge(); })).rejects.toThrow();
      await expect(run(add)).rejects.toThrow();
      expect(replacement).not.toContain("track");

      await run(["released"], async () => {});
      await run(add);
      expect(replacement).toContain("track");
      const later = await bridge();
      await expect(run(add)).rejects.toThrow();
      expect(later).not.toContain("track");
    } finally {
      for (const server of servers) { server.closeAllConnections(); server.close(); }
    }
  });
}, 30000);

it("replaces a daemon that runs other code and keeps its links and windows, not its codes", async () => {
  await upgrade(async ({ home, to, children, spawnFrom, labels }) => {
    const old = join(home, "old");
    mkdirSync(old);
    writeFileSync(join(old, "package.json"), '{"type":"module"}');
    for (const name of ["host.ts", "interview.ts", "server.ts", "sessions.ts", "work.ts"]) {
      writeFileSync(join(old, name), readFileSync(join(__dirname, name), "utf8") + "\n// An older build.\n");
    }
    await daemon(to, spawnFrom(old));
    await control(to, { op:"window", key:"a".repeat(32), host:"orca", tree:"id:tree" });
    await control(to, { op:"track", link });
    await control(to, { op:"track", link:{ ...link, id:"child", target:b, label:"Read", parent:a } });
    const pair = { op:"pair", tab:"a".repeat(64), port:8737 };
    const { code } = await control(to, pair) as unknown as { code:string };

    // A busy desktop can take several seconds to bring up the replacement.
    let launch: ReturnType<typeof setTimeout> | undefined;
    try {
      await daemon(to, () => { launch = setTimeout(spawnFrom(__dirname), 3000); });
    } finally { clearTimeout(launch); }
    expect(children).toHaveLength(2);
    await expect.poll(() => children[0].exitCode).toBe(0);
    expect(await labels()).toEqual(["Review", "Read"]);
    // Only a restored Orca window makes the new daemon ask Orca.
    expect(readFileSync(join(home, "orca.log"), "utf8")).toContain("agent list");
    await expect(control(to, { op:"approve", code })).rejects.toThrow("refused");
    expect(await control(to, pair)).not.toHaveProperty("approved");
    // The same code on the next start keeps this daemon.
    await daemon(to, spawnFrom(__dirname));
    expect(children).toHaveLength(2);
  });
}, 30000);

it("keeps a chain from an older daemon that did not mark shared IDs", async () => {
  await upgrade(async ({ to, spawnFrom, labels }) => {
    const server = listen(to.path, async input => input.op !== "retire" ? { build:"old", vimLock:true } : {
      retired: true,
      links: [
        { ...link, parent:c },
        { ...link, host:"orca", id:"orca_session_id:" + c, target:c, parent:a, label:"Coordinator" },
        { ...link, id:c, target:c, label:"Codex parent" },
      ],
      windows: [],
    });
    await new Promise(done => server.on("listening", done));
    await daemon(to, spawnFrom(__dirname));
    expect(await labels()).toEqual(["Codex parent", "Review", "Coordinator"]);
  });
}, 30000);

it("restores only valid state, and keeps a daemon that cannot hand over", async () => {
  await upgrade(async ({ to, children, spawnFrom, labels }) => {
    const listening = async (handle: ReturnType<typeof panel>) => {
      const server = listen(to.path, handle);
      await new Promise(done => server.on("listening", done));
      return server;
    };
    const stuck = await listening(async input => {
      if (input.op === "retire") throw new Error("Unknown operation.");
      return {};
    });
    await daemon(to, spawnFrom(__dirname));
    expect(children).toHaveLength(0);
    await new Promise(done => stuck.close(done));

    await listening(async input => input.op !== "retire" ? { build:"old", vimLock:true } : {
      retired: true,
      links: [link, { ...link, id:"bad", target:"https://example.com" }, null],
      windows: [["x", { host:"codex" }], null],
    });
    await daemon(to, spawnFrom(__dirname));
    expect(children).toHaveLength(1);
    expect(await labels()).toEqual(["Review"]);
  });
}, 30000);

it("retries only a timed-out startup ping and keeps the same service", async () => {
  await upgrade(async ({ to, children, spawnFrom }) => {
    const requests: string[] = [];
    let release!: () => void;
    const busy = new Promise<void>(resolve => { release = resolve; });
    const server = listen(to.path, async input => {
      requests.push(String(input.op));
      if (requests.length === 1) await busy;
      return { build: BUILD };
    });
    await new Promise(done => server.on("listening", done));
    try {
      await daemon(to, spawnFrom(__dirname));
      expect(requests).toEqual(["ping", "ping"]);
      await daemon(to, spawnFrom(__dirname));
      expect(requests).toEqual(["ping", "ping", "ping"]);
      expect(children).toHaveLength(0);
    } finally {
      release();
      server.close();
    }
  });
}, 10000);

it("asks the owner to return before a hidden tab loses its approval", () => {
  let now = 0;
  const tabs = pairing(() => now);
  const tab = "a".repeat(64);
  const { code } = tabs.redeem(tab) as { code: string };
  now = 110000;
  tabs.approve(code);
  now += 120001;
  expect(tabs.redeem(tab)).toHaveProperty("code");
  // The interactive command belongs to the owner. Check its copy without running it.
  const command = readFileSync(join(__dirname, "work.ts"), "utf8");
  expect(command).not.toContain("browser is now signed in");
  expect(command).toContain("Return to this panel within two minutes");
});
