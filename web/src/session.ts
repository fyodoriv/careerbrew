// Sign-in state for the app (issue #141): the token lasts across restarts, and the server keeps it in an
// HttpOnly cookie, so a reload, a new tab, or a bookmark signs in by itself.
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { captureToken, keepSignIn, SIGNED_OUT_EVENT, signIn, type SignIn } from "./api";

export type Session = SignIn | "checking";

const storageError = { error: "This tab cannot save your sign-in. Allow browser storage and retry." };
export function initialSession(): Session {
  try {
    return captureToken() ? "ok" : "checking";
  } catch {
    return storageError;
  }
}

// Lifecycle: browser-page scope (App's state). A tab that holds the token renders at once and asks for the
// cookie; one without it signs in from the cookie first. A 401 later (rotate-token, expiry) signs in from
// the cookie again, else shows the sign-in page. `epoch` moves on each sign-in, so views refetch with the token.
export function useSession(): { state: Session; epoch: number; retrying: boolean; retry: () => void; adopt: () => void } {
  const [initial] = useState(initialSession);
  const [state, setState] = useState<Session>(initial);
  const [epoch, setEpoch] = useState(0);
  // Each App instance owns its current check. Adopting a new link invalidates it.
  const busy = useRef<symbol | null>(null);
  const [retrying, setRetrying] = useState(false);
  const retry = useCallback(() => {
    if (busy.current) return;
    const check = Symbol();
    busy.current = check;
    setRetrying(true);
    signIn()
      .then((s) => {
        if (busy.current !== check) return;
        setState(s);
        if (s === "ok") setEpoch((e) => e + 1);
      })
      .catch(() => { if (busy.current === check) setState(storageError); })
      .finally(() => {
        if (busy.current !== check) return;
        busy.current = null;
        setRetrying(false);
      });
  }, []);
  // Take up a token that a new link or a panel approval just put in this tab.
  const adopt = useCallback(() => {
    const next = initialSession();
    // The router reads the hash synchronously. Drop the prior role first.
    flushSync(() => {
      busy.current = null;
      setRetrying(false);
      setState(next);
      if (next === "ok") setEpoch((e) => e + 1);
    });
  }, []);
  // Capture new links before the router reads them, including in an already open tab.
  useLayoutEffect(() => {
    const capture = () => {
      if (!/token=[A-Za-z0-9_-]+/.test(window.location.hash)) return;
      adopt();
      keepSignIn().catch(() => undefined);
    };
    window.addEventListener("hashchange", capture);
    return () => window.removeEventListener("hashchange", capture);
  }, [adopt]);
  useEffect(() => {
    if (initial === "ok") keepSignIn().catch(() => undefined);  // a server restart need not interrupt this tab
    else if (initial === "checking") retry();
  }, [initial, retry]);
  useEffect(() => {
    window.addEventListener(SIGNED_OUT_EVENT, retry);
    return () => window.removeEventListener(SIGNED_OUT_EVENT, retry);
  }, [retry]);
  return { state, epoch, retrying, retry, adopt };
}
