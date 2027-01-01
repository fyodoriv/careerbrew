// Sign-in for a desktop panel tab with no token and no cookie: at first, or after rotation or expiry.
// It shows a code that only the owner can approve. The panel never offers to open another browser:
// that browser has its own cookies, so it cannot sign this tab in.
import { useEffect, useState } from "react";
import { pairDesktop } from "../api";

const TAB = "careerbrew-panel-tab";
const POLL = 1500;
const RETRY = [POLL, 3000, 6000];  // then stop, and wait for "Check again"

// Browser-tab scope. It never leaves this origin and works for one approval.
function tabSecret(): string {
  const saved = sessionStorage.getItem(TAB);
  if (saved) return saved;
  const bytes = crypto.getRandomValues(new Uint8Array(32));
  const secret = Array.from(bytes, b => b.toString(16).padStart(2, "0")).join("");
  sessionStorage.setItem(TAB, secret);
  return secret;
}

export function DesktopSignIn({ onPaired, onRecheck, busy }: { onPaired: () => void; onRecheck: () => void; busy: boolean }) {
  const [code, setCode] = useState("");
  const [failed, setFailed] = useState(false);
  const [round, setRound] = useState(0);
  useEffect(() => {
    let stopped = false;
    let pending = false;
    let timer = 0;
    let misses = 0;
    const pair = async () => {
      if (stopped || pending || document.hidden) return;
      pending = true;
      let reply: Awaited<ReturnType<typeof pairDesktop>>;
      // Blocked storage or a failed request counts as one miss.
      try { reply = await pairDesktop(tabSecret()); } catch { reply = "unavailable"; }
      pending = false;
      if (stopped) return;
      if (reply === "ready") return onPaired();
      if (document.hidden) return;
      if (reply !== "unavailable") {
        misses = 0;
        setCode(reply.code);
      } else if (misses === RETRY.length) {
        setCode("");
        stopped = true;
        return setFailed(true);
      }
      timer = window.setTimeout(() => void pair(), reply === "unavailable" ? RETRY[misses++] : POLL);
    };
    const visibility = () => {
      window.clearTimeout(timer);
      if (!document.hidden) void pair();
    };
    document.addEventListener("visibilitychange", visibility);
    void pair();
    return () => {
      document.removeEventListener("visibilitychange", visibility);
      stopped = true;
      window.clearTimeout(timer);
    };
  }, [round, onPaired]);
  // Try the cookie again (another tab may have signed in), and restart stopped polling.
  const recheck = () => {
    onRecheck();
    if (!failed) return;
    setFailed(false);
    setRound(n => n + 1);
  };
  return (
    <section className="card signin" aria-labelledby="pair-title">
      <h2 id="pair-title">Approve this panel</h2>
      {failed ? (
        <p role="alert">No code yet: careerbrew did not give this panel one. Run <code>/work</code> again in this app, then check again.</p>
      ) : !code ? (
        <p role="status">Getting a code…</p>
      ) : (
        <>
          <p>Code: <code>{code}</code></p>
          <p>Approval gives this browser full access to Careerbrew. New tabs and restarts stay signed in until the sign-in expires or you run <code>careerbrew web rotate-token</code>.</p>
          <p>In this app’s terminal, run this and type the code:</p>
          <p><code>node "$(careerbrew where)/web/src/desktop/work.ts" approve</code></p>
          <p className="muted">Type only the code you see in your own panel. It works once and expires in two minutes. If this window sets <code>CAREERBREW_HOME</code>, set the same value in that terminal.</p>
        </>
      )}
      <div className="buttons">
        <button type="button" aria-busy={busy} aria-disabled={busy} onClick={busy ? undefined : recheck}>{busy ? "Checking…" : "Check again"}</button>
      </div>
    </section>
  );
}
