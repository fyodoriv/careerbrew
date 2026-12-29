import { afterEach, expect, it, vi } from "vitest";
import { api } from "./api";
import { explain } from "./act";

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const read = "This takes too long. Retry.";
const write = "We have no answer. Check whether the change was saved before you try again.";

it.each([
  ["changes", () => api.runAction("changes", {}), 30_000, read],
  ["changes --fetch", () => api.runAction("changes", { fetch: true }), 660_000, write],
  ["signals", () => api.runAction("signals", {}), 30_000, read],
  ["settings.team", () => api.runAction("settings.team", {}), 30_000, read],
  ["settings.team name", () => api.runAction("settings.team", { name: "demo" }), 120_000, write],
  ["metrics.weekly", () => api.runAction("metrics.weekly", {}), 120_000, write],
  ["metrics.weekly preview", () => api.runAction("metrics.weekly", { dry_run: true }), 30_000, read],
  ["drill.progress", () => api.runAction("drill.progress", {}), 120_000, write],
  ["signals reset", () => api.runAction("signals", { action: "reset", kind: "cut", source: "Other" }), 120_000,
    "We have no answer. Run `careerbrew signals` to check whether the reset was saved before you try again."],
  ["config.show", () => api.runAction("config.show", {}), 30_000, read],
  ["checkup", () => api.runAction("checkup", {}), 660_000, write],
  ["live cycle", () => api.runAction("work.live.cycle", {}), 660_000, write],
  ["feed cycle", () => api.runAction("work.feed.cycle", {}), 660_000, write],
  ["Notion", () => api.runAction("import.notion", {}), 660_000, write],
  ["import preview", () => api.runAction("import.notion", { check: true }), 660_000, read],
  ["mail", () => api.runAction("mail.scan", {}), 660_000, read],
  ["levels", () => api.runAction("jobs.levels", {}), 660_000, read],
  ["exercises", () => api.runAction("exercises.check", {}), 660_000, read],
  ["voice", () => api.drillVoice({ item: "sample", text: "answer" }), 660_000, read],
  ["voice action", () => api.runAction("drill.speak", {}), 660_000, write],
  ["voice confirmation", () => api.drillVoiceConfirm({ item: "sample", met: [], source: "typed" }), 660_000, write],
  ["overview", () => api.overview(), 30_000, "This takes too long. Retry."],
  ["save", () => api.setConfig("sample", "1"), 120_000, "We have no answer. Check whether the change was saved before you try again."],
  ["profession", () => api.askProfession({}), 660_000, "We have no answer. Check whether the change was saved before you try again."],
  ["install", () => api.runAction("ops.install", {}), 432_060_000, "We have no answer. Check whether the change was saved before you try again."],
] as const)("bounds %s without replaying it (#3275)", async (_, request, limit, message) => {
  vi.useFakeTimers();
  const fetcher = vi.fn((_url: string, init: RequestInit) => new Promise((_resolve, reject) => {
    init.signal?.addEventListener("abort", () => reject(init.signal?.reason));
  }));
  vi.stubGlobal("fetch", fetcher);
  const failed = vi.fn();
  void request().catch((error) => failed(explain(error)));
  await vi.advanceTimersByTimeAsync(limit - 1);
  expect(failed).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(1);
  expect(failed).toHaveBeenCalledWith(message);
  expect(fetcher).toHaveBeenCalledTimes(1);
});
