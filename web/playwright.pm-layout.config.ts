import { defineConfig } from "@playwright/test";
import normal from "./playwright.config";

const port = Number(process.env.CAREERBREW_E2E_PORT);
const world = process.env.CAREERBREW_PM_CUT_WORLD;
if (!world || !Number.isInteger(port) || port < 1 || port > 65535) throw new Error("US-59 requires its isolated world and port");
const appServer = Array.isArray(normal.webServer) ? normal.webServer[0] : normal.webServer;
if (!appServer) throw new Error("US-59 requires the ordinary app server template");

// Each case sets its own viewport and touch screen through `contextOptions`.
// Playwright puts `use` above those, so Desktop Chrome's own values must go.
const inherited = { ...normal.use };
delete inherited.viewport;
delete inherited.hasTouch;

// The layout checks of the PM update (issue #407), on the crowded day of `pm-cut-seed`.
export default defineConfig({
  ...normal,
  captureGitInfo: { commit: false, diff: false },
  testDir: "./issue373",
  testMatch: "comfort-*.spec.ts",
  workers: 1, fullyParallel: false, retries: 0,
  use: { ...inherited, serviceWorkers: "block", timezoneId: "America/New_York" },
  webServer: {
    ...appServer,
    // US-59 builds the seed first and hands over its path, so no build waits inside the start limit (#2025).
    command: 'cd .. && seed="${CAREERBREW_PM_CUT_SEED_BIN:-}" && if [ -z "$seed" ]; then cargo build --quiet --offline --locked -p careerbrew-day --bin pm-cut-seed && seed="${CARGO_TARGET_DIR:-target}/debug/pm-cut-seed"; fi && exec "$seed" ' + port,
    env: { ...appServer.env, CAREERBREW_PM_CUT_WORLD: world, CAREERBREW_PM_CUT_SCENARIO: "crowded" },
  },
});
