import { describe, expect, it } from "vitest";
import { mkdtempSync, mkdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { exerciseFile, interviewProfile } from "./interview.ts";
import { connect } from "node:net";
import { claudeTarget } from "./host.ts";
import { listen, panel, pairing } from "./server.ts";
import { plainOrigin, reusable } from "./work.ts";
import { destination, rows, track, type Link, type Place, type Project } from "./sessions.ts";

const a = "11111111-1111-1111-1111-111111111111";
const b = "22222222-2222-2222-2222-222222222222";
const c = "33333333-3333-3333-3333-333333333333";
const project: Project = { id: a, state: "live", project: "Review", attention: "now" };
const link: Link = { id: a, target: a, host: "codex", label: "Review", attention: "working" };
const chat = { orcaSessionId: c, state: "working", title: "Other", workspace: "Other" } as Place;

describe("one panel for the three desktops", () => {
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
  expect(reusable([other, view, own], origin)).toBe(own);
  expect(reusable([other, view], origin)).toBe(view);
  expect(reusable([other], origin)).toBeUndefined();
});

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
