import { execFileSync } from "node:child_process";
import { once } from "node:events";
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer as createHttpServer } from "node:http";
import { type AddressInfo, connect, createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import { NOW, OUT } from "../playwright.config";

// Issue #141: this file runs its own synthetic careerbrew home and web app (not the seeded server), started
// the way `careerbrew open` starts it, so the token comes from the encrypted day/web-token.json and outlives
// a restart. A BROWSER script stands in for the default browser: it keeps the one-time link it is handed.
const ROOT = fileURLToPath(new URL("../..", import.meta.url));
const DIR = mkdtempSync(join(tmpdir(), "careerbrew-signin-"));
const OPENED = join(DIR, "opened-url");
writeFileSync(join(DIR, ".data.careerbrew-test-owner"), "");  // #1577: test-only switches need the mark
const ENV: Record<string, string | undefined> = {
  ...process.env,
  CAREERBREW_HOME: join(DIR, "data"), CAREERBREW_KEY_FILE: join(DIR, "key"), CAREERBREW_PAIR_KEY_FILE: join(DIR, "pair"),
  CAREERBREW_BACKUP_DIRS: join(DIR, "backups"), CAREERBREW_COMMANDS_DIR: join(DIR, "commands"),
  CAREERBREW_LLM: "off", CAREERBREW_NOTIFY: "off", CAREERBREW_EVENTS: "on", CAREERBREW_NOW: NOW, CAREERBREW_TEST_OWNER: "1",
  HOME: DIR, CAREERBREW_NATIVE_PYTHON: "off", CAREERBREW_NATIVE_REPO: ROOT,
  BROWSER: join(DIR, "browser.sh"),
};
delete ENV.CAREERBREW_SERVE_TOKEN;  // the real path: no pinned token
let PORT = 0;
let BASE = "";

const cb = (...args: string[]) => execFileSync(join(ROOT, "target/release/careerbrew-native"), args, { cwd: ROOT, env: ENV, encoding: "utf8" });
const tokenOf = (url: string) => url.split("token=")[1];
function serverPid(): number {
  const tool = process.env.CAREERBREW_STORY_DATA_BIN ?? join(ROOT, "target/debug/story-data");
  const state = execFileSync(tool, ["cat", "day/web.json"], { env: ENV, encoding: "utf8" });
  const { pid } = JSON.parse(state);
  if (!Number.isSafeInteger(pid) || pid <= 1) throw new Error("Missing server PID");
  return pid;
}

function freePort(): Promise<number> {
  return new Promise((resolve) => {
    const s = createServer();
    s.listen(0, "127.0.0.1", () => {
      const { port } = s.address() as AddressInfo;
      s.close(() => resolve(port));
    });
  });
}

function portClosed(): Promise<boolean> {
  return new Promise((resolve) => {
    const s = connect(PORT, "127.0.0.1");
    s.once("connect", () => (s.destroy(), resolve(false)));
    s.once("error", () => resolve(true));
  });
}

// The link the default browser got: from `careerbrew open`, or from the sign-in page's button (the server opens it).
async function opened(): Promise<string> {
  await expect.poll(() => existsSync(OPENED), { timeout: 15_000 }).toBe(true);
  const url = readFileSync(OPENED, "utf8").trim();
  rmSync(OPENED);
  return url;
}

async function openLink(): Promise<string> {
  rmSync(OPENED, { force: true });
  expect(cb("open", "--view", "today").includes("token=")).toBe(false);  // the token goes to the browser only
  return opened();
}

test.beforeAll(async () => {
  PORT = await freePort();
  BASE = `http://127.0.0.1:${PORT}`;
  writeFileSync(join(DIR, "browser.sh"), '#!/bin/sh\nd="$(dirname "$0")"\nprintf \'%s\' "$1" > "$d/.opened" && mv "$d/.opened" "$d/opened-url"\n');
  chmodSync(join(DIR, "browser.sh"), 0o755);
  cb("init");
  cb("config", "set", "serve_port", String(PORT));
});

test.afterAll(async () => {
  try {
    process.kill(serverPid(), "SIGKILL");
  } catch {
    // never started, or already stopped
  }
  rmSync(DIR, { recursive: true, force: true });
});

test("a restart keeps the sign-in: the old tab reloads and a bookmark opens without a link (issue #141)", async ({ page, context }) => {
  const link = await openLink();
  await page.goto(link);
  await expect(page.getByRole("heading", { name: "Next step" })).toBeVisible();
  expect(page.url().includes("token=")).toBe(false);
  // The page sets the cookie with its own request (POST /api/session), and its blocks show before that answers (#142).
  await expect.poll(() => page.evaluate(() => !!localStorage.getItem("careerbrew-proof"))).toBe(true);
  const cookies = await context.cookies(BASE + "/api/session");
  const cookie = cookies.find((c) => c.name === `careerbrew-${PORT}-scoped`);
  expect(cookie?.httpOnly && cookie.sameSite === "Strict" && cookie.domain === "127.0.0.1" &&
    cookie.path === "/api/session" && cookie.expires * 1000 > Date.now()).toBe(true);
  expect(cookies.some((c) => c.value.includes(tokenOf(link)))).toBe(false);
  expect((await context.cookies(BASE)).length).toBe(0);

  // An update, a crash, or a reboot ends the server; the next `careerbrew open` (or `careerbrew`) starts it again.
  process.kill(serverPid(), "SIGKILL");
  await expect.poll(portClosed, { timeout: 15_000 }).toBe(true);
  expect(tokenOf(await openLink()) === tokenOf(link)).toBe(true);
  await page.reload();
  await expect(page.getByRole("heading", { name: "Next step" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Sign in to careerbrew" })).toHaveCount(0);

  // A bookmark: a new tab with no link and nothing in its storage signs in from the cookie.
  const tab = await context.newPage();
  await tab.goto(`${BASE}/#/week`);
  await expect(tab.getByRole("heading", { name: "Plan ahead" })).toBeVisible();
  await tab.screenshot({ path: `${OUT}/signin-bookmark.png`, fullPage: true });
  const practice = await context.newPage();
  await practice.goto(`${BASE}/exercises`);
  await practice.getByLabel("Exercise number").fill("016");
  await practice.getByRole("button", { name: "Open" }).click();
  await expect(practice.locator("pre")).toContainText("length_of_longest_substring");
});

test("blocked site storage keeps exercises working in the signed-in tab", async ({ page, context }) => {
  await context.addInitScript(() => {
    Object.defineProperty(window, "localStorage", { get() { throw new DOMException("Blocked", "SecurityError"); } });
  });
  await page.goto(await openLink());
  await expect(page.getByRole("heading", { name: "Next step" })).toBeVisible();
  let restores = 0;
  page.on("request", (req) => {
    if (req.method() === "GET" && req.url() === BASE + "/api/session") restores++;
  });
  await page.goto(BASE + "/exercises");
  const warning = "Allow site storage for this address";
  await expect(page.getByText(warning, { exact: false })).toBeVisible();
  await page.getByLabel("Exercise number").fill("016");
  await page.getByRole("button", { name: "Open" }).click();
  await expect(page.locator("pre")).toContainText("length_of_longest_substring");
  expect(restores).toBe(0);

  const tab = await context.newPage();
  await tab.goto(BASE + "/#/today");
  await expect(tab.getByRole("heading", { name: "Sign in to careerbrew" })).toBeVisible();
  await expect(tab.getByText(warning, { exact: false })).toBeVisible();
  await tab.goto(BASE + "/exercises");
  await expect(tab.getByText(warning, { exact: false })).toBeVisible();
  await expect(tab.locator("body")).toContainText("careerbrew open");
});

test("exercises keep the server's repair instructions and distinguish offline", async ({ page }) => {
  await openLink();
  const reason = "Invalid settings. Run careerbrew config show.";
  await page.route("**/api/session", (route) => route.fulfill({ status: 500, json: { error: reason } }));
  await page.goto(BASE + "/exercises");
  await expect(page.locator("body")).toHaveText(reason);
  await page.unroute("**/api/session");
  await page.route("**/api/session", (route) => route.abort("connectionrefused"));
  await page.reload();
  await expect(page.locator("body")).toHaveText("The web app does not answer. Run careerbrew open.");
  await page.unroute("**/api/session");
  await page.goto(await openLink());
  await expect(page.getByRole("heading", { name: "Next step" })).toBeVisible();
  await page.route("**/exercises", (route) => route.request().isNavigationRequest()
    ? route.continue() : route.fulfill({ status: 403, json: { error: "Exercises unavailable." } }));
  await page.goto(BASE + "/exercises");
  await expect(page.locator("body")).toHaveText("Exercises unavailable. Check your access and retry.");
});

test("a cross-site page never gets the sign-in cookie, and the server refuses it (issue #141)", async ({ page, context }) => {
  const link = await openLink();
  await page.goto(link);
  await expect(page.getByRole("heading", { name: "Next step" })).toBeVisible();
  await expect.poll(() => page.evaluate(() => !!localStorage.getItem("careerbrew-proof"))).toBe(true);
  // Record only booleans. Even on the matching path a second port must
  // receive neither the token nor the proof from this origin.
  const proof = await page.evaluate(() => localStorage.getItem("careerbrew-proof")!);
  let receivedSecret = false;
  let receivedCookie = false;
  const foreign = createHttpServer((req, res) => {
    receivedSecret ||= !!req.headers["x-careerbrew-proof"] || !!req.headers["x-careerbrew-token"] ||
      [req.url, req.headers.referer, req.headers.cookie].some((value) =>
        value?.includes(tokenOf(link)) || value?.includes(proof));
    receivedCookie ||= !!req.headers.cookie;
    res.end("<!doctype html><title>another page</title>");
  }).listen(0, "127.0.0.1");
  await once(foreign, "listening");
  const fport = (foreign.address() as AddressInfo).port;
  const other = await context.newPage();
  const steal = (url: string) => fetch(url, { credentials: "include", mode: "no-cors" }).then((r) => r.text()).then((t) => t || "nothing", () => "blocked");
  // The browser hides a refused response's headers from the test, so the server's content-free event says what came in.
  const restores = () => readFileSync(join(DIR, "data", "logs", "events.jsonl"), "utf8").trim().split("\n").map((l) => JSON.parse(l)).filter((e) => e.event === "web.session" && e.route === "restore");
  try {
    await other.goto(`http://127.0.0.1:${fport}/`);
    expect(receivedCookie).toBe(false);
    expect(await other.evaluate(() => localStorage.getItem("careerbrew-proof") === null)).toBe(true);
    await other.goto(`http://127.0.0.1:${fport}/exercises`);
    expect(receivedCookie).toBe(false);
    await other.goto(`http://127.0.0.1:${fport}/api/session`);
    expect(receivedCookie).toBe(true);
    expect(receivedSecret).toBe(false);
    const onlyCookie = await context.request.get(`${BASE}/api/session`, { headers: { "Sec-Fetch-Site": "same-origin" } });
    expect(onlyCookie.status()).toBe(401);
    // SameSite=Strict keeps the cookie from another site (localhost is not 127.0.0.1). Cookies ignore the port, so a page on
    // another 127.0.0.1 port sends it; the server refuses both, because neither is careerbrew's own page (Sec-Fetch-Site).
    for (const [origin, cookie] of [[`http://localhost:${fport}`, false], [`http://127.0.0.1:${fport}`, true]] as const) {
      await other.goto(`${origin}/`);
      const before = restores().length;
      expect(await other.evaluate(steal, `${BASE}/api/session`), origin).toBe("blocked");  // and Cross-Origin-Resource-Policy hides the answer
      await expect.poll(() => restores().length, { timeout: 15_000 }).toBe(before + 1);
      const last = restores()[before];
      expect(last, origin).toMatchObject({ status: "refused", code: 403, cookie });
    }
    expect(receivedSecret).toBe(false);
  } finally {
    foreign.close();
  }
});

test("rotate-token signs out open tabs; the sign-in page names the command and opens a signed-in tab (issue #141)", async ({ page, context, browser }) => {
  const link = await openLink();
  await page.goto(link);
  await expect(page.getByRole("heading", { name: "Next step" })).toBeVisible();
  const out = cb("web", "rotate-token", "--yes");
  expect(out).toContain("careerbrew open");
  expect(out.includes(tokenOf(link))).toBe(false);
  // The open tab notices on its next live-refresh poll (every 5 s): no reload needed.
  await expect(page.getByRole("heading", { name: "Sign in to careerbrew" })).toBeVisible();
  await expect(page.getByText("careerbrew open", { exact: true })).toBeVisible();
  await page.screenshot({ path: `${OUT}/signin-page.png`, fullPage: true });

  await page.getByRole("button", { name: "Open a signed-in tab" }).click();
  const fresh = await opened();  // the server handed the default browser a new link, as `careerbrew open` does
  expect(tokenOf(fresh) === tokenOf(link)).toBe(false);
  const tab = await context.newPage();
  await tab.goto(fresh);
  await expect(tab.getByRole("heading", { name: "Next step" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Next step" })).toBeVisible();  // the old tab signs in again from the new cookie

  // Another browser profile has no cookie: the sign-in page, never data.
  const stranger = await browser.newContext();
  const p = await stranger.newPage();
  await p.goto(`${BASE}/#/today`);
  await expect(p.getByRole("heading", { name: "Sign in to careerbrew" })).toBeVisible();
  await stranger.close();

  for (const log of ["events.jsonl", "web.log"]) {
    const text = readFileSync(join(DIR, "data", "logs", log), "utf8");
    for (const t of [tokenOf(link), tokenOf(fresh)]) expect(text.includes(t), `${log} holds no token`).toBe(false);
  }
});
