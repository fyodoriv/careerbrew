// The sign-in page (issue #141): it shows only when a tab cannot sign in by itself: no link and no
// cookie yet, or the token was rotated or expired. It names the one command that fixes it.
import { useEffect, useState } from "react";
import { capturePanel } from "./desktop/panel";
import { openSignedInTab, storageWarning } from "./api";

export function SignInPage({ state, view, onRetry, busy }: { busy: boolean; state: "signed-out" | "offline"; view: string; onRetry: () => void }) {
  const [warning] = useState(storageWarning);
  const [note, setNote] = useState<string | null>(null);
  const [waiting, setWaiting] = useState(false);
  useEffect(() => {
    if (!waiting) return;
    let tries = 0;
    const timer = window.setInterval(() => {  // the new tab sets the cookie; then this tab signs in from it
      tries += 1;
      onRetry();
      if (tries >= 15) setWaiting(false);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [waiting, onRetry]);
  const open = async () => {
    setNote(null);
    const error = await openSignedInTab(view);
    if (error) return setNote(error);
    if (warning) return setNote("Continue in the signed-in tab that just opened.");
    setNote("A signed-in tab opened in your default browser. This tab signs in again in a moment.");
    setWaiting(true);
  };
  const offline = state === "offline";
  return (
    <section className="card signin" aria-labelledby="signin-title">
      <h2 id="signin-title">{offline ? "careerbrew does not answer" : "Sign in to careerbrew"}</h2>
      <p>{offline ? "The web app does not run on this port, or it is restarting." : "This tab is not signed in: it was opened without a careerbrew link, this browser has no careerbrew sign-in yet, or the token was rotated or expired."}</p>
      {warning && <p>{warning}</p>}
      {offline && capturePanel()
        ? <p>Run <code>/work</code> again in this chat, then retry here.</p>
        : <p>Fix: run <code>careerbrew open</code> in a terminal.</p>}
      <div className="buttons">
        {!offline && <button type="button" className="primary" onClick={() => void open()}>Open a signed-in tab</button>}
        <button type="button" aria-busy={busy} aria-disabled={busy} onClick={busy ? undefined : onRetry}>{busy ? "Retrying…" : "Try again"}</button>
      </div>
      {note && <p role="status" className="muted">{note}</p>}
    </section>
  );
}
