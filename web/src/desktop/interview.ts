import { spawnSync } from "node:child_process";
import { existsSync, lstatSync, mkdirSync, realpathSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { command, orca } from "./host.ts";

// The calling desktop window. Only Orca can open a terminal from here.
export type Window = { host?: "claude" | "codex" | "orca"; tree?: string };

export function exerciseFile(home: string, id: string, starter: string) {
  if (!/^[a-z0-9][a-z0-9_-]{0,95}$/.test(id) || typeof starter !== "string") {
    throw new Error("Expected a coding exercise.");
  }
  const dir = join(home, "interview-practice");
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  if (!lstatSync(dir).isDirectory()) throw new Error("Check the practice folder.");
  const file = join(dir, id + ".py");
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

export function edit(id: string) {
  const profile = interviewProfile(homedir());
  if (!profile) throw new Error("Interview Vim is missing. Keep the exercise pending.");
  if (!process.stdin.isTTY || !process.stdout.isTTY) throw new Error("Use the app terminal.");
  const file = join(homedir(), "interview-practice", id + ".py");
  if (!/^[a-z0-9][a-z0-9_-]{0,95}$/.test(id) || !lstatSync(file).isFile()) throw new Error("Unknown exercise.");
  const result = spawnSync("vim", ["-u", profile, "--", file], { stdio: "inherit" });
  if (result.status !== 0) throw new Error("Interview Vim did not finish.");
}

async function current() {
  const step = await command("careerbrew", ["teach", "next", "--json"]);
  const id = step.exercise?.id;
  if (step.kind !== "exercise" || step.id !== "exercise:" + id) throw new Error("No current exercise.");
  return { id, starter: step.exercise.starter };
}

export async function exercise(practice: string | undefined, window: Window) {
  const { id, starter } = practice === undefined ? await current() : { id: practice, starter: "" };
  if (!interviewProfile(homedir())) throw new Error("Install the dotfiles Interview Vim profile first.");
  exerciseFile(homedir(), id, starter);
  // No prompt, starter, answer, home path or user-provided shell expression.
  const line = 'node "$(careerbrew where)/web/src/desktop/work.ts" edit ' + id;
  const tree = window.host === "orca" ? window.tree : undefined;
  if (tree) {
    try {
      const title = "Interview Vim · " + id.replaceAll("-", " ");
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
    } catch { /* Stay in the same app if the terminal cannot be confirmed. */ }
  }
  return { message: "In this app’s terminal, run " + line, command: line };
}
