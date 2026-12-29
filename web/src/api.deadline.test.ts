import { afterEach, expect, it, vi } from "vitest";
import { api } from "./api";
import { explain } from "./act";

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it.each([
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
