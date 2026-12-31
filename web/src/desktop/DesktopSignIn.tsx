// The first sign-in of a desktop panel tab. An already signed-in browser passes
// straight through. A new one shows a code that only the owner can approve.
import { useEffect, useState, type ReactNode } from "react";
import { pairDesktop, signIn } from "../api";
import { initialSession } from "../session";

const TAB = "careerbrew-panel-tab";

// Browser-tab scope. It never leaves this origin and works for one approval.
function tabSecret(): string {
  const saved = sessionStorage.getItem(TAB);
  if (saved) return saved;
  const bytes = crypto.getRandomValues(new Uint8Array(32));
  const secret = Array.from(bytes, b => b.toString(16).padStart(2, "0")).join("");
  sessionStorage.setItem(TAB, secret);
  return secret;
}

export function DesktopSignIn({ children }: { children: ReactNode }) {
  const [open, setOpen] = useState(() => initialSession() !== "checking");
  const [code, setCode] = useState("");
  useEffect(() => {
    if (open) return;
    let stopped = false;
    let timer = 0;
    const pair = async () => {
      const reply = await pairDesktop(tabSecret());
      if (stopped) return;
      // With no daemon, or a refusal, the app shows its usual sign-in page.
      if (typeof reply !== "object") return setOpen(true);
      setCode(reply.code);
      timer = window.setTimeout(() => void pair().catch(() => setOpen(true)), 1500);
    };
    const start = async () => {
      const state = await signIn();
      if (stopped) return;
      if (state !== "signed-out") return setOpen(true);
      await pair();
    };
    // A signed link can arrive in the already open tab. The app's own
    // hash listener only mounts after this screen closes.
    const linked = () => {
      if (/token=[A-Za-z0-9_-]+/.test(window.location.hash) && initialSession() !== "checking") setOpen(true);
    };
    window.addEventListener("hashchange", linked);
    void start().catch(() => setOpen(true));
    return () => {
      stopped = true;
      window.removeEventListener("hashchange", linked);
      window.clearTimeout(timer);
    };
  }, [open]);
  if (open) return children;
  if (!code) return <p role="status">Signing in…</p>;
  return (
    <main>
      <section className="card signin" aria-labelledby="pair-title">
        <h2 id="pair-title">Approve this panel</h2>
        <p>Code: <code>{code}</code></p>
        <p>Approval gives this browser full access to Careerbrew. New tabs and restarts stay signed in until the sign-in expires or you run <code>careerbrew web rotate-token</code>.</p>
        <p>In this app’s terminal, run this and type the code:</p>
        <p><code>node "$(careerbrew where)/web/src/desktop/work.ts" approve</code></p>
        <p className="muted">Type only the code you see in your own panel. It works once and expires in two minutes. If this window sets <code>CAREERBREW_HOME</code>, set the same value in that terminal.</p>
        <div className="buttons">
          <button type="button" onClick={() => setOpen(true)}>Use the usual sign-in</button>
        </div>
      </section>
    </main>
  );
}
