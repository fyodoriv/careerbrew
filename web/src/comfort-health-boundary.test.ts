import { describe, expect, it } from "vitest";
import { isHealthRead, isReminderRead } from "../e2e/comfort-health-boundary";

describe("PM geometry request boundary", () => {
  const origin = "http://127.0.0.1:43210";

  it("permits only the filtered same-origin interview reminder read", () => {
    const path = "/api/interviews?changed=1";
    expect(isReminderRead("GET", new URL(path, origin), origin)).toBe(true);
    expect(isReminderRead("POST", new URL(path, origin), origin)).toBe(false);
    expect(isReminderRead("GET", new URL(path, "http://127.0.0.1:43211"), origin)).toBe(false);
    for (const other of ["/api/interviews", "/api/interviews/other?changed=1", path + "&more=1", path + "&changed=0"]) {
      expect(isReminderRead("GET", new URL(other, origin), origin)).toBe(false);
    }
  });

  it("allows the exact same-origin health read", () => {
    expect(isHealthRead("GET", new URL(`${origin}/api/feed/health`), origin)).toBe(true);
  });

  it.each([
    ["POST", `${origin}/api/feed/health`],
    ["GET", "http://127.0.0.1:43211/api/feed/health"],
    ["GET", `${origin}/api/feed/health?extra=1`],
    ["GET", `${origin}/api/feed/health/other`],
  ])("refuses %s %s", (method, address) => {
    expect(isHealthRead(method, new URL(address), origin)).toBe(false);
  });
});
