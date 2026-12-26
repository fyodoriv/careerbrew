import { defineConfig } from "@playwright/test";
import normal from "./playwright.config";

const port = Number(process.env.CAREERBREW_E2E_PORT);
const world = process.env.CAREERBREW_PM_CUT_WORLD;
if (!world || !Number.isInteger(port) || port < 1 || port > 65535) throw new Error("US-59 requires its isolated world and port");
const appServer = Array.isArray(normal.webServer) ? normal.webServer[0] : normal.webServer;
if (!appServer) throw new Error("US-59 requires the ordinary app server template");

// The layout checks of the PM update (issue #407), on the crowded day of `pm-cut-seed`.
export default defineConfig({
  ...normal,
  captureGitInfo: { commit: false, diff: false },
  testDir: "./issue373",
  testMatch: "comfort-*.spec.ts",
  workers: 1, fullyParallel: false, retries: 0,
  use: { ...normal.use, serviceWorkers: "block", timezoneId: "America/New_York" },
  webServer: {
    ...appServer,
    command: `cd .. && exec cargo run --quiet --offline --locked -p careerbrew-day --bin pm-cut-seed -- ${port}`,
    env: { ...appServer.env, CAREERBREW_PM_CUT_WORLD: world, CAREERBREW_PM_CUT_SCENARIO: "crowded" },
  },
});
