import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { destination, type Place, type Row } from "./sessions.ts";

const run = promisify(execFile);
export async function command(name: string, args: string[]) {
  const reply = await run(name, args, { timeout: 5000, maxBuffer: 8 * 1024 * 1024 });
  return JSON.parse(reply.stdout);
}

export async function orca(...args: string[]) {
  const result = await command("orca", [...args, "--environment", "local", "--json"]);
  if (!result.ok) throw new Error("Orca is unavailable.");
  return result.result;
}

export async function workspace() {
  const session = process.env.ORCA_AGENT_SESSION_ID;
  if (!session) return "current";
  const { places } = await orca("agent", "show", session);
  if (places.length !== 1) throw new Error("No unique workspace.");
  return "id:" + places[0].worktreeId;
}

// Only return location and state. Never cache transcripts or terminal output.
export async function locations(): Promise<Place[]> {
  const { agents } = await orca("agent", "list");
  return agents.map(({ orcaSessionId, state, worktreeId, terminalHandle, workspace, title }: Place) =>
    ({ orcaSessionId, state, worktreeId, terminalHandle, workspace, title }));
}

// The browser supplies only a row key. Recheck the current destination on click.
export async function navigate(row: Row) {
  if (!row.host || !row.target) return "This session has no verified desktop link.";
  const uri = destination(row.host, row.target);
  if (uri) {
    await run("/usr/bin/open", [uri], { timeout: 4000 });
    return "Requested the existing session.";
  }
  const id = "orca_session_id:" + row.target;
  const { places } = await orca("agent", "show", id) as { places: Place[] };
  if (places.length !== 1) return "No unique open tab. Check the session in Orca.";
  const place = places[0];
  if (place.terminalHandle) {
    const reply = await orca("terminal", "switch", "--terminal", place.terminalHandle);
    if (reply.focus?.navigated) return "Switched to the existing terminal.";
  } else {
    // Older Orca releases expose only workspace activation for structured chats.
    try {
      const reply = await orca("agent", "focus", id);
      if (reply.focus?.navigated) return "Switched to the existing chat.";
    } catch { /* Use its workspace below. */ }
    await orca("worktree", "activate", "--worktree", "id:" + place.worktreeId).catch(() => null);
  }
  return "In Orca, select “" + place.title + "” in " + place.workspace + ".";
}
