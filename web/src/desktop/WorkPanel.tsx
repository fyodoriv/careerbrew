// The two desktop parts of the panel: live work sessions and Interview Vim.
// Chats and approvals stay in the app that owns them.
import { useEffect, useState } from "react";
import { api, ApiError, type DesktopRow } from "../api";
import { capturePanel } from "./panel";

const order: DesktopRow["attention"][] = ["now", "soon", "working", "done"];
const words = { now: "Needs you", soon: "Waiting", working: "Working", done: "Idle" };
const hosts = { claude: "Claude", codex: "Codex", orca: "Orca" };

function problem(error: unknown) {
  return error instanceof ApiError && error.status === 404
    ? "Run /work in your desktop app to see sessions here."
    : "Sessions are not available. Retry shortly.";
}

// The server lists each project before its workers. Projects that need you
// move up, and every worker stays under its own project.
function nested(rows: DesktopRow[]) {
  const depth = new Map<string, number>();
  const groups: { row: DesktopRow; depth: number }[][] = [];
  for (const row of rows) {
    const level = row.parent ? (depth.get(row.parent) ?? -1) + 1 : 0;
    depth.set(row.key, level);
    if (level === 0 || !groups.length) groups.push([]);
    groups[groups.length - 1].push({ row, depth: level });
  }
  const rank = (group: (typeof groups)[number]) => Math.min(...group.map(item => order.indexOf(item.row.attention)));
  return groups.sort((a, b) => rank(a) - rank(b)).flat();
}

export function WorkSessions() {
  const [rows, setRows] = useState<DesktopRow[] | null>(null);
  const [failed, setFailed] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState("");
  useEffect(() => {
    let stopped = false;
    let timer = 0;
    const load = async () => {
      try {
        const reply = await api.desktopSessions();
        if (stopped) return;
        setRows(reply.rows);
        setFailed("");
      } catch (error) {
        if (stopped) return;
        // A lost connection must not leave old rows that look live.
        setRows(null);
        setFailed(problem(error));
      }
      timer = window.setTimeout(() => void load(), document.hidden ? 30000 : 5000);
    };
    void load();
    return () => {
      stopped = true;
      window.clearTimeout(timer);
    };
  }, []);
  const focus = async (key: string) => {
    setBusy(key);
    setNote("");
    try {
      setNote((await api.desktopFocus(key)).message);
    } catch {
      setNote("Could not open that session. Select it in its own app.");
    } finally {
      setBusy("");
    }
  };
  return (
    <section className="card" aria-labelledby="work-sessions-title">
      <h2 id="work-sessions-title">Work sessions</h2>
      {failed && <p className="muted">{failed}</p>}
      {!failed && rows === null && <p className="muted">Loading…</p>}
      {rows?.length === 0 && <p className="muted">No active sessions.</p>}
      {rows && rows.length > 0 && (
        <ul>
          {nested(rows).map(({ row, depth }) => (
            <li key={row.key} style={{ marginInlineStart: `${depth}rem` }}>
              {row.host ? (
                <button type="button" aria-busy={busy === row.key} disabled={busy !== ""} onClick={() => void focus(row.key)}>
                  {row.label}
                </button>
              ) : <span>{row.label}</span>}
              <span className="muted"> {words[row.attention]}{row.host ? ` · ${hosts[row.host]}` : ""}</span>
            </li>
          ))}
        </ul>
      )}
      <p role="status" className="muted">{note}</p>
    </section>
  );
}

export function InterviewVim({ expected }: { expected?: string }) {
  const [busy, setBusy] = useState(false);
  const [reply, setReply] = useState<{ message: string; command?: string } | null>(null);
  const open = async () => {
    setBusy(true);
    setReply(null);
    try {
      const key = capturePanel();
      setReply(await (expected ? api.desktopVim(key, expected) : api.desktopVim(key)));
    } catch (error) {
      setReply({ message: error instanceof ApiError && error.status === 404
        ? "Run /work in your desktop app, then try again."
        : "Interview Vim did not open. Check the current exercise and your Vim profile." });
    } finally {
      setBusy(false);
    }
  };
  // The command is shown once, on its own line.
  const text = reply?.command ? reply.message.replace(reply.command, "").replace(/,? run ?$/, ", run this:") : reply?.message;
  return (
    <section className="card" aria-labelledby="interview-vim-title">
      <h2 id="interview-vim-title">Interview Vim</h2>
      <div className="buttons">
        <button type="button" className="primary" aria-busy={busy} disabled={busy} onClick={() => void open()}>
          {busy ? "Opening…" : "Practice in Interview Vim"}
        </button>
      </div>
      <p role="status">{text}</p>
      {reply?.command && <p><code>{reply.command}</code></p>}
    </section>
  );
}
