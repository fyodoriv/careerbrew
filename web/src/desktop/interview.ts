import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, lstatSync, mkdirSync, realpathSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { checkout, command, dataRoot, launch, orca, withPreviousLock } from "./host.ts";

// The calling desktop window. Only Orca can open a terminal from here.
export type Window = { host?: "claude" | "codex" | "orca"; tree?: string };

export const validExercise = (id: unknown): id is string =>
  typeof id === "string" && /^[a-z0-9][a-z0-9_-]{0,95}$/.test(id);

// Which drafts belong to the data root in use. The checkout's own `private`
// folder, the default, gets "". Any other root gets a short hash of its real
// path. Both sides are resolved on each call, so a link to the checkout or an
// update that moves it cannot point at another root's drafts.
export function draftScope(env: NodeJS.ProcessEnv, checkout: () => string) {
  if (env.CAREERBREW_HOME === undefined) return "";
  const root = dataRoot(env, checkout);
  const own = join(checkout(), "private");
  if (existsSync(own) && realpathSync.native(own) === root) return "";
  return createHash("sha256").update(root).digest("hex").slice(0, 16);
}

export function draftFile(home: string, id: string, scope = "") {
  if (!validExercise(id) || !/^(?:[a-f0-9]{16})?$/.test(scope)) throw new Error("Expected a coding exercise.");
  return join(home, "interview-practice", scope, id + ".py");
}

export function exerciseFile(home: string, id: string, starter: string, scope = "") {
  const file = draftFile(home, id, scope);
  if (typeof starter !== "string") throw new Error("Expected a coding exercise.");
  const dir = dirname(file);
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  if (![join(home, "interview-practice"), dir].every(path => lstatSync(path).isDirectory())) {
    throw new Error("Check the practice folder.");
  }
  try {
    writeFileSync(file, starter, { mode: 0o600, flag: "wx" });
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "EEXIST" || !lstatSync(file).isFile()) throw error;
  }
  return file;
}

export function interviewProfile(home: string) {
  const paths = [join(home, ".vimrc-interview"), join(home, "apps/tooling/dotfiles/home", "vimrc-interview")];
  // The installed vimrc links to the dotfiles checkout, wherever it lives.
  const rc = join(home, ".vimrc");
  if (existsSync(rc) && lstatSync(rc).isSymbolicLink()) {
    paths.unshift(join(dirname(realpathSync(rc)), "vimrc-interview"));
  }
  return paths.find(p => statSync(p, { throwIfNoEntry: false })?.isFile());
}

export function edit(id: string, scope = "") {
  const profile = interviewProfile(homedir());
  if (!profile) throw new Error("Interview Vim is missing. Keep the exercise pending.");
  if (!process.stdin.isTTY || !process.stdout.isTTY) throw new Error("Use the app terminal.");
  const file = draftFile(homedir(), id, scope);
  if (![dirname(file), file].every((path, n) => n ? lstatSync(path).isFile() : lstatSync(path).isDirectory())) {
    throw new Error("Unknown exercise.");
  }
  const result = spawnSync("vim", ["-u", profile, "--", file], { stdio: "inherit" });
  if (result.status !== 0) throw new Error("Interview Vim did not finish.");
}

async function current() {
  const step = await command("careerbrew", ["teach", "next", "--json"]);
  if (["approve", "card", "done", "drill", "goal", "lesson", "mistake", "resume", "validate"].includes(step.kind)) {
    return null;
  }
  const id = step.exercise?.id;
  if (step.kind !== "exercise" || step.id !== "exercise:" + id) throw new Error("No current exercise.");
  return { id, starter: step.exercise.starter };
}

// `expected` is the lesson exercise a page shows. It never picks what to open.
export async function exercise(practice: string | undefined, window: Window, expected?: string, allowScratch = false) {
  const lesson = practice === undefined ? await current() : { id: practice, starter: "" };
  if (practice === undefined && expected !== undefined && expected !== lesson?.id) {
    return { message: "This exercise is no longer current. Press Load the current step, then try again." };
  }
  if (!lesson && !allowScratch) throw new Error("No current exercise.");
  const { id, starter } = lesson ?? { id: "practice", starter: "" };
  if (!interviewProfile(homedir())) throw new Error("Install the dotfiles Interview Vim profile first.");
  const scope = draftScope(process.env, checkout);
  if (!validExercise(id)) throw new Error("Expected a coding exercise.");
  // No prompt, starter, answer, home path or user-provided shell expression.
  const line = 'node "$(careerbrew where)/web/src/desktop/work.ts" ' + (scope ? "edit-in " + scope : "edit") + " " + id;
  const tree = window.host === "orca" ? window.tree : undefined;
  const manual = { message: "In this app’s terminal, run " + line, command: line };
  if (!tree) {
    exerciseFile(homedir(), id, starter, scope);
    return manual;
  }
  // Match exactly the workspace and title used to find an existing terminal.
  const title = "Interview Vim · " + id.replace(/-/g, " ") + (scope && " · " + scope);
  const key = createHash("sha256").update(JSON.stringify([tree, title])).digest("hex");
  return launch("practice-" + key, async () => {
    exerciseFile(homedir(), id, starter, scope);
    try {
      const opened = await withPreviousLock(async () => {
        const list = await orca("terminal", "list", "--worktree", tree);
        const previous = list.terminals.find((t: {title: string}) => t.title === title);
        if (previous) {
          const reply = await orca("terminal", "switch", "--terminal", previous.handle);
          if (reply.focus?.navigated) {
            return { message: "Selected the existing practice terminal. If Vim has closed, run " + line, command: line };
          }
        } else if (!list.truncated) {
          const reply = await orca("terminal", "create", "--worktree", tree, "--title", title, "--command", "exec " + line, "--focus");
          if (reply.terminal?.handle) return { message: "Requested Interview Vim in Orca." };
        }
      });
      if (opened) return opened;
    } catch { /* Stay in the same app if the terminal cannot be confirmed. */ }
    return manual;
  });
}
