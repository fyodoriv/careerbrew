import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { isolatedServer } from "./pm-slack-fixture";
import { finishVisit } from "./controls-route-owner";
import { expect, test } from "@playwright/test";
import { NOW, TOKEN } from "../playwright.config";

// A new panel has no disclosure preferences. Use the real signed-in app and
// replace only the native window operations with a synthetic desktop.
test.use({ viewport: { width: 360, height: 780 }, storageState: { cookies: [], origins: [] } });
const windowKey = "a".repeat(32);
const project = "b".repeat(32);
const worker = "c".repeat(32);

for (const role of ["personal", "corporate"]) {
  test(`US-124: one narrow ${role} panel keeps the worker and exercise in their app`, async ({ page, context }) => {
    const requests: string[] = [];
    const actions: unknown[] = [];
    page.on("request", req => { requests.push(new URL(req.url()).pathname); });
    await page.route("**/api/overview", async route => {
      const response = await route.fetch();
      await route.fulfill({ response, json: { ...await response.json(), role } });
    });
    await page.route("**/api/desktop/sessions", route => route.fulfill({ json: { rows: [
      { key: project, label: "Plan release", attention: "working" },
      { key: worker, parent: project, label: "Check release", attention: "now", host: "orca" },
    ] } }));
    await page.route(/\/api\/desktop\/(focus|vim)$/, async route => {
      actions.push(route.request().postDataJSON());
      await route.fulfill({ json: { message: "Requested in this app." } });
    });
    await page.goto(`/?panel=${windowKey}#/today&token=${TOKEN}`);
    const nav = page.getByRole("navigation", { name: "Views", exact: true });
    await expect(nav.getByRole("link")).toHaveText(role === "personal" ? ["Today", "Jobs", "Practice"] : ["Today", "Practice"]);
    await expect(page.locator('details[data-section="plan"]')).toHaveJSProperty("open", false);
    const sessions = page.getByRole("region", { name: "Work sessions" });
    await expect(sessions.getByRole("listitem")).toHaveText([/Plan release/, /Check release.*Needs you/]);
    await sessions.getByRole("button", { name: "Check release" }).click();
    await expect(sessions.getByRole("status")).toHaveText("Requested in this app.");
    await nav.getByRole("link", { name: "Practice" }).click();
    await expect(page.getByRole("region", { name: "Interview Vim" })).toBeVisible();
    await page.reload();
    const vim = page.getByRole("region", { name: "Interview Vim" });
    await vim.getByRole("button", { name: /Interview Vim/ }).click();
    await expect(vim.getByRole("status")).toHaveText("Requested in this app.");
    expect(actions).toEqual([{ key: worker }, { window: windowKey }]);
    expect(context.pages()).toHaveLength(1);
    if (role === "corporate") {
      expect(requests.filter(p => /^\/api\/(jobs|interviews|cards|library|drill|exercises|study|indie)(\/|$)/.test(p))).toEqual([]);
    }
  });
}

test("US-117 jobs_tab_first: next actions and pipeline are on Jobs, the rest is one link away", async ({ page }) => {
  await page.goto(`/?panel=${windowKey}#/jobs&token=${TOKEN}`);
  const next = page.getByRole("heading", { name: "Next 3 actions", exact: true });
  const pipeline = page.getByRole("heading", { name: "Pipeline", exact: true });
  await expect(next).toBeVisible();
  await expect(pipeline).toBeVisible();
  await page.getByRole("link", { name: "Target, openings, news and hours" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Command center" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Target and timeline", exact: true })).toBeVisible();
  await expect(next).toHaveCount(0);
  await expect(pipeline).toHaveCount(0);
});

test("US-124 work_page_needs_you_first: many decisions fold to previews and a waiting worker stays on the first screen", async ({ page }) => {
  // US-30 also runs this case with its own live watcher and signed-in server.
  // Its two staged replacements belong to the shell story's scratch folder.
  const watcher = process.env.CAREERBREW_US30_BIN;
  const port = process.env.CAREERBREW_US30_PORT;
  let failed = false;
  if (watcher || port) {
    expect(watcher).toMatch(/\/careerbrew-e2e\.[a-zA-Z0-9]+\/bin\/careerbrew-native$/);
    expect(port).toMatch(/^\d+$/);
  } else {
    await page.route("**/api/changes", route => route.fulfill({ json: {
      version: "same", watch_reload_failed: failed,
    } }));
  }
  const sent: string[] = [];
  page.on("request", req => {
    const path = new URL(req.url()).pathname;
    if (req.method() !== "GET" && path !== "/api/desktop/sessions" && /^\/api\/(inbox|inbox-group|actions|desktop)(\/|-|$)/.test(path)) sent.push(path);
  });
  const long = "with a long synthetic title that cannot fit on one line of a narrow panel";
  const asks = Array.from({ length: 25 }, (_, i) => ({
    id: `ask-${i + 1}`, source: "slack", kind: "ask", at: `${NOW.slice(0, 10)}T08:00`, title: `Synthetic ask ${i + 1} ${long}`,
    url: "", waiting_minutes: 60, work_minutes: 60, overdue: false,
  }));
  const inbox = ["question", "proposal"].flatMap(type => Array.from({ length: 6 }, (_, i) => ({
    id: `${type}-${i + 1}`, type, kind: type === "question" ? "question" : "task", text: `Synthetic ${type} ${i + 1} ${long}`, status: "open",
  })));
  await page.route(/\/api\/feed\/asks(\?|$)/, route => route.fulfill({ json: { asks, total: 25, limit: 200, events: 25, overdue_hours: 24 } }));
  await page.route(/\/api\/inbox$/, route => route.fulfill({ json: { inbox } }));
  await page.route("**/api/desktop/sessions", route => route.fulfill({ json: { rows: [
    { key: project, label: "Plan release", attention: "working" },
    { key: worker, parent: project, label: "Check release", attention: "now", host: "orca" },
  ] } }));
  const origin = port ? `http://127.0.0.1:${port}` : "";
  const nextWatcherResult = async () => {
    const response = await page.waitForResponse("**/api/changes");
    expect(response.status()).toBe(200);
    return (await response.json() as { watch_reload_failed?: boolean | null }).watch_reload_failed;
  };
  const initial = nextWatcherResult();
  await page.goto(`${origin}/?panel=${windowKey}#/today&token=${TOKEN}`);
  expect(await initial).toBe(false);

  const block = (title: string) => page.locator("details.decision").filter({ has: page.locator("summary", { hasText: title }) });
  const asked = block("Open asks (25)");
  const questions = block("Questions for you (6)");
  const suggestions = block("careerbrew suggests (6)");
  for (const b of [asked, questions, suggestions]) {
    await expect(b).toHaveJSProperty("open", false);
    await expect(b.locator("summary").first()).toBeInViewport({ ratio: 1 });
  }
  await expect(asked.getByText(/^Synthetic ask 1 /).first()).toHaveCSS("text-overflow", "ellipsis");
  const sessions = page.getByRole("region", { name: "Work sessions" });
  await expect(sessions.getByRole("listitem").filter({ hasText: "Needs you" })).toBeInViewport({ ratio: 1 });
  const next = page.locator('[data-block="next-step"]').first();
  expect((await sessions.boundingBox())!.y).toBeLessThan((await next.boundingBox())!.y);

  // One tap opens the same controls in place; a second tap folds them again.
  const done = asked.getByRole("button", { name: /^Done: Synthetic ask 1 / });
  await expect(done).toBeHidden();
  await asked.locator("summary").first().click();
  await expect(done).toBeVisible();
  await asked.locator("summary").first().click();
  await expect(done).toBeHidden();

  // The keyboard does the same, and a typed draft stays.
  const summary = questions.locator("summary").first();
  await summary.focus();
  await page.keyboard.press("Enter");
  const answer = questions.getByRole("textbox", { name: /^Answer: Synthetic question 1 / });
  await answer.fill("A synthetic draft");
  await summary.focus();
  await page.keyboard.press("Space");
  await expect(answer).toBeHidden();
  await page.keyboard.press("Enter");
  await expect(answer).toHaveValue("A synthetic draft");

  // US-30: only the watcher status changes. Keep the open question and its edits.
  const warning = page.getByRole("status").filter({ hasText: "The day watcher could not update" });
  await expect(warning).toHaveCount(0);
  const poll = () => page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  if (watcher) renameSync(watcher + ".reject", watcher);
  failed = true;
  await poll();
  await expect(warning).toHaveCount(1);
  await expect(warning).toContainText("careerbrew day watch status");
  await expect(answer).toHaveValue("A synthetic draft");
  await summary.click();
  await page.evaluate(() => window.scrollTo(0, 0));
  await expect(sessions.getByRole("listitem").filter({ hasText: "Needs you" })).toBeInViewport({ ratio: 1 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  const repeat = nextWatcherResult();
  await poll();
  expect(await repeat).toBe(true);
  await expect(warning).toHaveCount(1);
  if (watcher) renameSync(watcher + ".restore", watcher);
  failed = false;
  await poll();
  await expect(warning).toHaveCount(0);
  await summary.click();
  await expect(answer).toHaveValue("A synthetic draft");

  // A link to a page of a list opens its block.
  await page.evaluate(() => { window.location.hash = "#/today?suggestions=2"; });
  await expect(suggestions).toHaveJSProperty("open", true);
  expect(sent).toEqual([]);
});

test("US-11: Today offers one decision for the last review without running another", async ({ page }) => {
  let history = "";
  const saved = (status: string) => JSON.stringify({
    at: `${NOW.slice(0, 10)}T09:00:00+00:00`,
    values: { synthetic_private: 4, estimate_ratio: 4 },
    status: { synthetic_private: status, estimate_ratio: status },
  }) + "\n";
  const original = saved("KEEP") + saved("PIVOT");
  const server = await isolatedServer(NOW, env => {
    mkdirSync(env.CAREERBREW_HOME, { recursive: true });
    writeFileSync(join(env.CAREERBREW_HOME, ".plaintext"), "");
    writeFileSync(join(env.CAREERBREW_HOME, "settings.yaml"), "timezone: Etc/UTC\n");
    history = join(env.CAREERBREW_HOME, "review.jsonl");
    writeFileSync(history, original);
  });
  try {
    const visits: string[] = [];
    page.on("request", req => {
      if (new URL(req.url()).pathname === "/api/review") visits.push(req.method());
    });
    await page.route("**/api/desktop/sessions", route => route.fulfill({ json: { rows: [
      { key: worker, label: "Check release", attention: "now", host: "orca" },
    ] } }));
    await page.route("**/api/inbox", route => route.fulfill({ json: { inbox: [
      { id: "ask", type: "question", kind: "question", text: "What next?", status: "open" },
    ] } }));
    const first = page.waitForResponse("**/api/today");
    const poll = page.waitForResponse("**/api/changes");
    await page.goto(`${server.origin}/?panel=${windowKey}#/today&token=${TOKEN}`);
    expect((await poll).status()).toBe(200);
    const response = await first;
    expect(response.status()).toBe(200);
    expect(await response.text()).not.toContain("synthetic_private");
    const notice = page.getByRole("complementary", { name: "Last review" });
    await expect(notice).toHaveCount(1);
    await expect(notice.getByRole("link")).toHaveAttribute("href", "#/review");
    expect(readFileSync(history, "utf8")).toBe(original);
    const questions = page.locator("details.decision").filter({ hasText: "Questions for you" });
    await questions.locator("summary").first().click();
    const draft = questions.getByRole("textbox", { name: /Answer: What next/ });
    await draft.fill("An unsent draft");
    writeFileSync(history, original + '"invalid record"\n');
    await expect(notice).toContainText("could not be read");
    await expect(notice.getByRole("link")).toHaveCount(0);
    const recovered = original + saved("KEEP");
    writeFileSync(history, recovered);
    await expect(notice).toHaveCount(0);
    await expect(draft).toHaveValue("An unsent draft");
    await expect(page.getByRole("button", { name: "Check release" })).toHaveCount(1);
    expect(readFileSync(history, "utf8")).toBe(recovered);
    expect(visits).toEqual([]);
  } finally {
    await server.stop();
  }
});

test("US-31: prep confirmation removes only the reviewed interview from Today", async ({ page }) => {
  const seed = process.env.CAREERBREW_WEB_SEED_BIN;
  const cli = join(seed ? dirname(seed) : fileURLToPath(new URL("../../target/debug", import.meta.url)), "careerbrew-native");
  let confirm: (company: string) => void;
  const server = await isolatedServer(NOW, env => {
    const root = env.CAREERBREW_HOME;
    mkdirSync(join(root, "prep"), { recursive: true });
    writeFileSync(join(root, ".plaintext"), "");
    writeFileSync(join(root, "settings.yaml"), "timezone: Etc/UTC\n");
    // The first display name is the second company's ID. Confirmation must use the ID in the detail.
    const plugin = join(root, "plugins/sample");
    mkdirSync(plugin, { recursive: true });
    writeFileSync(join(root, "plugins.lock.json"), JSON.stringify({ plugins: { sample: { name: "sample", version: "1.0.0", origin: "plugin:sample" } } }));
    writeFileSync(join(plugin, "careerbrew-plugin.yaml"), "name: sample\nversion: 1.0.0\nprovides: {knowledge: [company-meadow.yaml, company-other.yaml]}\n");
    for (const [id, name] of [["meadow", "Summit & Field"], ["other", "Meadow"]]) {
      writeFileSync(join(plugin, `company-${id}.yaml`), `id: ${id}\nname: ${name}\n${id === "other" ? "aliases: [Acorn]\n" : ""}complete: true\nloop: [{step: recruiter-screen}]\n`);
    }
    writeFileSync(join(root, "prep/stale.json"), JSON.stringify({
      "meadow": { company: "Meadow", reason: "New technical round", at: NOW.slice(0, 10) },
      "summit & field": { company: "Summit & Field", reason: "New first round", at: NOW.slice(0, 10) },
    }));
    confirm = company => {
      execFileSync(cli, ["prep", "check", company, "--yes", "company:changed", "--json"], { env, stdio: "pipe" });
    };
  });
  try {
    const query = /\/api\/interviews\?changed=1$/;
    await page.route("**/api/desktop/sessions", route => route.fulfill({ json: { rows: [] } }));
    await page.route("**/api/inbox", route => route.fulfill({ json: { inbox: [
      { id: "ask", type: "question", kind: "question", text: "What next?", status: "open" },
    ] } }));
    await page.goto(`${server.origin}/?panel=${windowKey}#/today&token=${TOKEN}`);
    const notice = page.getByRole("complementary", { name: "Interview changes" });
    await expect(notice).toHaveCount(1);
    const questions = page.locator("details.decision").filter({ hasText: "Questions for you" });
    await questions.locator("summary").first().click();
    const draft = questions.getByRole("textbox", { name: /Answer: What next/ });
    await draft.fill("An unsent draft");
    await notice.locator("summary").click();
    await expect(notice.getByRole("link")).toHaveText(["Meadow", "Summit & Field"]);
    await expect(notice.getByRole("link").last()).toHaveAttribute("href", "#/interviews/meadow");
    await expect(draft).toHaveValue("An unsent draft");
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await notice.getByRole("link", { name: "Meadow" }).click();
    await expect(page.getByRole("heading", { name: "Interview loop: Meadow" })).toBeVisible();
    await expect(page.getByText(/Process changed on .*New technical round/)).toBeVisible();
    const today = page.getByRole("navigation", { name: "Views", exact: true }).getByRole("link", { name: "Today" });
    const prepId = page.locator("p.callout-error code");
    await expect(prepId).toHaveText("other");
    const firstId = await prepId.innerText();
    await page.getByRole("link", { name: /All companies/ }).click();
    await page.getByLabel("Any company").fill("Acorn");
    await page.getByRole("button", { name: "Open loop" }).click();
    await expect(page.getByRole("heading", { name: "Interview loop: Meadow" })).toBeVisible();
    await expect(page.locator("p.callout-error")).toContainText("For the prep check, use Acorn.");
    confirm!(firstId);
    await today.click();
    await expect(notice.getByRole("link")).toHaveAccessibleName(/Summit & Field/);
    await notice.getByRole("link").click();
    await expect(page.getByText(/Process changed on .*New first round/)).toBeVisible();
    await expect(prepId).toHaveText("meadow");
    confirm!(await prepId.innerText());
    const cleared = page.waitForResponse(query);
    await today.click();
    expect(await (await cleared).json()).toEqual({ changed: [] });
    await expect(questions).toBeVisible();
    await expect(notice).toHaveCount(0);
    expect(page.context().pages()).toHaveLength(1);
  } finally {
    await server.stop();
  }
});

test("US-42: Today points to one missing connection step and Setup keeps the list", async ({ page }) => {
  let file = "";
  const configure = (jira: boolean, slack: boolean) => writeFileSync(file, JSON.stringify({
    connectors: [
      { kind: "jira", base_url: "https://demo.example.com", token: "env:SYNTHETIC_JIRA", ...(jira && { email: "demo@example.com" }) },
      { kind: "slack", ...(slack && { token: "env:SYNTHETIC_SLACK" }) },
    ],
  }));
  const server = await isolatedServer(NOW, env => {
    mkdirSync(join(env.CAREERBREW_HOME, "work"), { recursive: true });
    writeFileSync(join(env.CAREERBREW_HOME, ".plaintext"), "");
    writeFileSync(join(env.CAREERBREW_HOME, "settings.yaml"), "timezone: Etc/UTC\n");
    file = join(env.CAREERBREW_HOME, "work/connectors.yaml");
    configure(false, false);
  });
  try {
    const setup: string[] = [];
    page.on("request", req => {
      if (new URL(req.url()).pathname === "/api/setup") setup.push(req.method());
    });
    await page.route("**/api/desktop/sessions", route => route.fulfill({ json: { rows: [
      { key: worker, label: "Check release", attention: "now", host: "orca" },
    ] } }));
    const first = page.waitForResponse("**/api/today");
    const poll = page.waitForResponse("**/api/changes");
    await page.goto(`${server.origin}/?panel=${windowKey}#/today&token=${TOKEN}`);
    expect((await poll).status()).toBe(200);
    const response = await first;
    expect(response.status()).toBe(200);
    expect(await response.text()).not.toMatch(/demo\.example\.com|SYNTHETIC_JIRA|SYNTHETIC_SLACK/);
    const repair = page.getByRole("link", { name: /Finish .+ in Setup/ });
    await expect(repair).toHaveCount(1);
    await expect(repair).toHaveText("Finish Jira in Setup");
    await expect(page.getByText("Add the missing email address.")).toBeVisible();
    await expect(page.getByRole("link", { name: "Connect a work tool" })).toHaveCount(0);
    await expect(page.getByText(/Set up my Careerbrew work feed/)).toHaveCount(0);
    const asks = page.locator("details.decision").filter({ hasText: "Open asks" });
    await asks.locator(":scope > summary").click();
    await expect(asks.getByText(/No work feed yet/)).toBeVisible();
    await expect(asks).not.toContainText("careerbrew connect slack");
    configure(true, false);
    await expect(repair).toHaveText("Finish Slack in Setup", { timeout: 12000 });
    configure(true, true);
    await expect(repair).toHaveCount(0, { timeout: 12000 });
    await expect(page.getByRole("button", { name: "Check release" })).toBeVisible();
    expect(setup).toEqual([]);
    configure(false, false);
    await expect(repair).toHaveText("Finish Jira in Setup", { timeout: 12000 });
    await repair.click();
    const list = page.getByRole("region", { name: "Connectors" });
    await expect(list.getByText("needs setup", { exact: true })).toHaveCount(2);
    await expect(list).toContainText("careerbrew connect jira");
    await expect(list).toContainText("careerbrew connect slack");
  } finally {
    await server.stop();
  }
});

test("US-42: a separate source and a plugin never replace a working connector", async ({ page }) => {
  let sources = "";
  let plugin = "";
  const server = await isolatedServer(NOW, env => {
    const root = env.CAREERBREW_HOME;
    env.SYNTHETIC_SLACK = "fixture-only";
    mkdirSync(join(root, "work"), { recursive: true });
    mkdirSync(join(root, "plugins/sample"), { recursive: true });
    writeFileSync(join(root, ".plaintext"), "");
    writeFileSync(join(root, "settings.yaml"), "timezone: Etc/UTC\n");
    writeFileSync(join(root, "work/connectors.yaml"), "connectors: [{kind: slack, token: 'env:SYNTHETIC_SLACK'}]\n");
    sources = join(root, "work/sources.yaml");
    writeFileSync(sources, "sources: [{kind: jira}]\n");
    writeFileSync(join(root, "plugins.lock.json"), JSON.stringify({ plugins: { sample: { name: "sample", version: "1.0.0", origin: "plugin:sample", exec_allowed: false } } }));
    writeFileSync(join(root, "plugins/sample/careerbrew-plugin.yaml"), "name: sample\nversion: 1.0.0\nprovides: {evidence_sources: sources.yaml}\n");
    plugin = join(root, "plugins/sample/sources.yaml");
    writeFileSync(plugin, "connectors: [{kind: slack}]\n");
  });
  try {
    await page.goto(`${server.origin}/#/setup&token=${TOKEN}`);
    const list = page.getByRole("region", { name: "Connectors" });
    await expect(list).toContainText("work/sources.yaml");
    await expect(list).toContainText("plugin");
    await expect(list).not.toContainText("careerbrew connect");
    await expect(list.getByText("ready", { exact: true })).toHaveCount(1);
    await page.goto(`${server.origin}/#/today`);
    const repair = page.getByRole("link", { name: /Finish .+ in Setup/ });
    await expect(repair).toHaveText("Finish Jira in Setup");
    writeFileSync(sources, "sources: []\n");
    await expect(repair).toHaveText("Finish Slack in Setup", { timeout: 12000 });
    writeFileSync(plugin, "connectors: [{kind: slack, token: 'env:SYNTHETIC_SLACK'}]\n");
    await expect(repair).toHaveCount(0, { timeout: 12000 });
    writeFileSync(plugin, "connectors: [{kind: github, token: 'env:SYNTHETIC_SLACK'}, {kind: slack, token: 'env:SYNTHETIC_DISABLED'}]\n");
    await page.goto(`${server.origin}/#/setup`);
    await expect(list).toContainText("private");
    await expect(list).toContainText("username");
    await expect(list).toContainText("local credential");
    await expect(list).not.toContainText("plugin maintainer");
    await expect(list).not.toContainText("careerbrew connect");
  } finally {
    await server.stop();
  }
});

test("US-42: a failed second account keeps its date and one safe repair", async ({ page }) => {
  await page.route("**/api/feed/health", async route => {
    const response = await route.fetch();
    const data = await response.json();
    data.sources.unshift(...Array.from({ length: 4 }, (_, i) => ({ name: `Source ${i}`, health: "error" })));
    await route.fulfill({ response, json: data });
  });
  let config = "";
  const accounts = [
    { kind: "slack", token: "env:SYNTHETIC_FIRST" },
    { kind: "slack", token: "env:SYNTHETIC_DISABLED" },
  ];
  const server = await isolatedServer(NOW, env => {
    const root = env.CAREERBREW_HOME;
    env.SYNTHETIC_FIRST = "fixture-only";
    mkdirSync(join(root, "work/feed"), { recursive: true });
    writeFileSync(join(root, ".plaintext"), "");
    writeFileSync(join(root, "settings.yaml"), "timezone: Etc/UTC\n");
    config = join(root, "work/connectors.yaml");
    writeFileSync(config, JSON.stringify({ connectors: [{ kind: "jira" }, ...accounts] }));
    writeFileSync(join(root, "work/feed/source-errors.json"), JSON.stringify({ second: {
      kind: "slack", origin: "user", place: 2, of: 2, since: NOW.slice(0, 10) + "T09:00:00Z",
      error: "MissingSecretError", fix: "careerbrew connect slack",
    } }));
  });
  try {
    await page.goto(`${server.origin}/#/today&token=${TOKEN}`);
    const list = page.getByRole("region", { name: "Work source health" });
    await expect(list).toContainText("slack connector 2");
    await expect(list).toContainText("09:00 UTC");
    await expect(page.getByRole("link", { name: "Finish Jira in Setup" })).toBeVisible();
    await expect(list.getByRole("link")).toHaveCount(0);
    await expect(page.locator("main")).not.toContainText("careerbrew connect slack");
    writeFileSync(config, JSON.stringify({ connectors: accounts }));
    const safe = list.getByRole("link", { name: "Check the failed connection in Setup" });
    await expect(safe).toBeVisible();
    const asks = page.locator("details.decision").filter({ hasText: "Open asks" });
    // In the full page this section is already open.
    await expect(asks.getByText(/No work feed yet/)).toBeVisible();
    await expect(asks).not.toContainText("careerbrew connect slack");
    await safe.click();
    const setup = page.getByRole("region", { name: "Connectors" });
    await expect(setup).toContainText("work/connectors.yaml");
    await expect(setup).not.toContainText("careerbrew connect slack");
    expect(JSON.parse(readFileSync(config, "utf8")).connectors).toEqual(accounts);
  } finally {
    try {
      await finishVisit(page);
    } finally {
      await server.stop();
    }
  }
});

test("US-42: Outlook feed sign-in takes priority over a missing field", async ({ page }) => {
  let expired = true;
  let missing = true;
  let credential = true;
  let delayed = true;
  await page.route(/\/api\/feed\/asks(\?|$)/, route => route.fulfill({ json: {
    asks: [], total: 0, limit: 200, events: 0, overdue_hours: 24,
  } }));
  await page.route("**/api/feed/health", async route => {
    const response = await route.fetch();
    const data = await response.json();
    if (expired) {
      data.status = "error";
      data.sources = [
        ...Array.from({ length: 4 }, (_, i) => ({ name: `Source ${i}`, health: "error" })),
        { name: "outlook connector", health: "error", note: "Sign in. Run `careerbrew connect outlook`." },
      ];
    } else if (credential) {
      data.status = "error";
      data.sources = [{ name: "slack connector (plugin:sample)", health: "error", note: "Failed since 09:00 UTC. Run `careerbrew secret set synthetic.slack`." }];
    } else if (delayed) {
      data.status = "error";
      data.sources = [{ name: "slack connector", health: "error", note: "slack: thread replies stopped after 2 threads (ratelimited). Run `careerbrew work feed pull` again later." }];
    } else {
      data.status = "healthy";
      data.reason = null;
      data.sources = [];
    }
    await route.fulfill({ response, json: data });
  });
  await page.route("**/api/today", async route => {
    const response = await route.fetch();
    const data = await response.json();
    if (missing) data.connection_setup = { tool: "Jira", missing: "email" };
    else delete data.connection_setup;
    await route.fulfill({ response, json: data });
  });
  try {
    await page.goto(`/#/today&token=${TOKEN}`);
    const repair = page.getByRole("link", { name: "Finish Jira in Setup" });
    await expect(page.getByText(/careerbrew connect outlook/)).toBeVisible();
    await expect(repair).toHaveCount(0);
    expired = false;
    await page.reload();
    await expect(repair).toBeVisible();
    await expect(page.getByText(/careerbrew connect outlook/)).toHaveCount(0);
    const warning = page.getByRole("region", { name: "Work source health" });
    await expect(warning).toContainText("09:00 UTC");
    await expect(warning).not.toContainText("careerbrew secret set");
    missing = false;
    await page.reload();
    await expect(warning).toContainText("careerbrew secret set synthetic.slack");
    const asks = page.locator("details.decision").filter({ hasText: "Open asks" });
    await expect(asks).toContainText("No work feed yet");
    await expect(asks).not.toContainText("careerbrew connect slack");
    credential = false;
    await page.reload();
    await expect(warning).toContainText("again later");
    await expect(asks).toContainText("No work feed yet");
    await expect(asks).not.toContainText("careerbrew connect slack");
    delayed = false;
    await page.reload();
    await expect(asks).toContainText("careerbrew connect slack");
  } finally {
    await finishVisit(page);
  }
});

test("US-31: an ambiguous mark leaves the other interview link usable", async ({ page }) => {
  await page.route(/\/api\/interviews\?changed=1$/, route => route.fulfill({ json: {
    changed: [{ name: "Synthetic", target: "other" }], incomplete: true,
  } }));
  await page.goto(`/#/today&token=${TOKEN}`);
  const notice = page.getByRole("complementary", { name: "Interview changes" });
  await expect(notice.getByRole("link")).toHaveAttribute("href", "#/interviews/other");
  await expect(notice.getByRole("status")).toContainText("Check the remaining interview changes in Jobs");
});

test("US-31: an unknown machine role makes no interview request", async ({ page }) => {
  const requests: string[] = [];
  page.on("request", req => {
    if (new URL(req.url()).pathname.startsWith("/api/interviews")) requests.push(req.url());
  });
  await page.route("**/api/overview", route => route.fulfill({ json: {} }));
  await page.goto(`/#/today&token=${TOKEN}`);
  await expect(page.getByText(/Personal views are unavailable/)).toBeVisible();
  await expect(page.locator('[data-block="next-step"]').first()).toBeVisible();
  expect(requests).toEqual([]);
});
