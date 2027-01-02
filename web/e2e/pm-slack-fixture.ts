import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repo = fileURLToPath(new URL("../..", import.meta.url));

export async function disconnectedSlackServer(now: string) {
  return isolatedServer(now, (env) => {
    execFileSync(join(repo, "target/release/careerbrew-native"), ["config", "set", "pm_slack", "#e2e-disconnected"], {
      cwd: repo, env, stdio: "ignore",
    });
  });
}

// Start a native server on its own port and remove only its synthetic home.
export async function isolatedServer(now: string, seedHome: (env: Record<string, string> & { CAREERBREW_HOME: string }) => void) {
  const root = mkdtempSync(join(tmpdir(), "careerbrew-web-fixture-"));
  const home = join(root, "home");
  mkdirSync(home);
  writeFileSync(join(root, ".data.careerbrew-test-owner"), "");  // #1577: test-only switches need the mark
  const env = {
    PATH: "/usr/bin:/bin",
    HOME: home,
    XDG_CONFIG_HOME: join(home, "config"),
    XDG_CACHE_HOME: join(home, "cache"),
    XDG_STATE_HOME: join(home, "state"),
    CAREERBREW_HOME: join(root, "data"),
    CAREERBREW_KEY_FILE: join(root, "key"),
    CAREERBREW_PAIR_KEY_FILE: join(root, "pair"),
    CAREERBREW_PUBLIC_CARDS: join(root, "cards"),
    CAREERBREW_BACKUP_DIRS: join(root, "backups"),
    CAREERBREW_COMMANDS_DIR: join(root, "commands"),
    CAREERBREW_CLAUDE_CONFIG: join(home, "claude.json"),
    CAREERBREW_CODEX_CONFIG: join(home, "codex.toml"),
    CAREERBREW_NOW: now,
    CAREERBREW_HTTP_FIXTURES: join(repo, "tests/fixtures/http"),
    CAREERBREW_LLM: "off",
    CAREERBREW_NOTIFY: "off",
    CAREERBREW_EVENTS: "off",
    CAREERBREW_POSTHOG_KEY: "",
    CAREERBREW_TELEMETRY_URL: "http://127.0.0.1:9",
    CAREERBREW_SERVE_TOKEN: "e2e-token-not-secret",
    CAREERBREW_NATIVE_PYTHON: "off",
  };
  const seed = process.env.CAREERBREW_WEB_SEED_BIN;
  const front = join(seed ? dirname(seed) : join(repo, "target/debug"), "web-component");
  try {
    seedHome(env);
  } catch (error) {
    rmSync(root, { recursive: true, force: true });
    throw error;
  }
  const child = spawn(front, ["serve", "--port", "0", "--dist", join(repo, "web/dist")], {
    cwd: repo, env,
    stdio: ["ignore", "pipe", "pipe"],
  });
  let closed = false;
  const closing = new Promise<void>((resolve) => {
    child.once("close", () => { closed = true; resolve(); });
  });
  child.stderr.resume();
  let stopping: Promise<void> | undefined;
  const waitForClose = (ms: number) => new Promise<boolean>((resolve) => {
    const timer = setTimeout(() => resolve(false), ms);
    void closing.then(() => { clearTimeout(timer); resolve(true); });
  });
  const stop = () => {
    stopping ??= (async () => {
      if (!closed && child.pid !== undefined && child.exitCode === null && child.signalCode === null) child.kill("SIGTERM");
      if (!await waitForClose(2_000)) {
        if (child.exitCode === null && child.signalCode === null) child.kill("SIGKILL");
        if (!await waitForClose(2_000)) throw new Error("Native fixture did not close");
      }
      // A day log child can finish a write after the server exits.
      // Retry only directory removal. A persistent failure still fails the test.
      rmSync(root, { recursive: true, force: true, maxRetries: 3, retryDelay: 100 });
    })();
    return stopping;
  };
  try {
    const port = await new Promise<number>((resolve, reject) => {
      let line = "";
      const timer = setTimeout(() => reject(new Error("Native fixture readiness timed out")), 10_000);
      child.once("error", () => { clearTimeout(timer); reject(new Error("Could not start native fixture")); });
      child.once("close", () => { clearTimeout(timer); reject(new Error("Native fixture closed before readiness")); });
      child.stdout.on("data", (data: Buffer) => {
        line += data.toString();
        const match = /^careerbrew web app \(native\): http:\/\/127\.0\.0\.1:([1-9][0-9]{0,4})\//m.exec(line);
        if (!line.includes("\n") || !match || Number(match[1]) > 65535) return;
        clearTimeout(timer);
        resolve(Number(match[1]));
      });
    });
    return { origin: `http://127.0.0.1:${port}`, stop };
  } catch (error) {
    await stop();
    throw error;
  }
}
