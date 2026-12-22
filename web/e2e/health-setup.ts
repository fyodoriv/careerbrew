import { expect } from "@playwright/test";
import type { Page, Request } from "@playwright/test";
import { readdirSync, statSync } from "node:fs";
import { join } from "node:path";

// Only the live-health fixture owns this scratch root. Include bookkeeping
// siblings for diagnosis, but leave the version and skip rules to the server.
export function changeMetadata(root: string): Map<string, string> {
  const files = new Map<string, string>();
  function visit(dir: string) {
    const base = join(root, "records", dir);
    for (const entry of readdirSync(base, { withFileTypes: true })) {
      const name = join(dir, entry.name);
      if (entry.isDirectory()) visit(name);
      if (!entry.isFile()) continue;
      const stat = statSync(join(base, entry.name), { bigint: true, throwIfNoEntry: false });
      if (stat) files.set(name, `size=${stat.size} mtimeNs=${stat.mtimeNs} inode=${stat.ino}`);
    }
  }
  visit("work");
  visit("day");
  return files;
}

export function changeDiff(before: Map<string, string>, after: Map<string, string>): string {
  return [...new Set([...before.keys(), ...after.keys()])].sort()
    .filter(name => before.get(name) !== after.get(name))
    .map(name => `${name}: ${before.get(name) ?? "absent"} -> ${after.get(name) ?? "absent"}`)
    .join("\n");
}

export function trackInitialDayLog(page: Page): { isReady: () => boolean; wait: () => Promise<void> } {
  const pending = new Set<Request>();
  let completed = 0;
  let failed = false;
  page.on("request", request => {
    if (request.method() === "GET" && new URL(request.url()).pathname === "/api/daylog") pending.add(request);
  });
  page.on("response", response => {
    if (pending.has(response.request()) && !response.ok()) failed = true;
  });
  page.on("requestfinished", request => {
    if (pending.delete(request)) completed++;
  });
  page.on("requestfailed", request => {
    if (pending.delete(request)) failed = true;
  });
  const isReady = () => completed > 0 && pending.size === 0 && !failed;
  return { isReady, wait: async () => {
    await expect.poll(isReady, { message: "initial Day log requests must finish before the baseline" }).toBe(true);
  } };
}

export async function waitForInitialDayLogs(trackers: { isReady: () => boolean }[]): Promise<void> {
  await expect.poll(() => trackers.every(tracker => tracker.isReady()), { message: "both pages' initial Day log requests must finish before the baseline" }).toBe(true);
}

export async function waitForTodayDayLogs(page: Page, trackers: { isReady: () => boolean }[]): Promise<void> {
  await expect(page.locator('[data-block="copy-update"]')).toHaveAttribute("data-daylog-fresh", "true");
  await expect(page.locator('[data-block="pm-update"]')).toHaveAttribute("data-daylog-fresh", "true");
  await waitForInitialDayLogs(trackers);
}
