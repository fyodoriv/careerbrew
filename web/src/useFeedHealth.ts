// Each mounted browser view owns its health refresh and cleanup.
import { useEffect } from "react";
import { api, type FeedHealth, type SourceHealth } from "./api";
import { useData } from "./useData";

export const outlookCommand = " Run `careerbrew connect outlook`.";
export const outlookSettings = " Renew the failed Outlook sign-in in your work feed settings.";
export const warningShown = (data: FeedHealth) => data.status !== "healthy" || data.reason === "optional-gap";
export const checkInSetup = " Check this connection in Setup.";
const needsSetup = (source: SourceHealth) => source.note?.endsWith(checkInSetup);
const needsOutlook = (source: SourceHealth) => source.name.startsWith("outlook connector")
  && (source.note?.endsWith(outlookCommand) || source.note?.endsWith(outlookSettings));

export function visibleSources(sources: SourceHealth[]) {
  const outlook = sources.findIndex(needsOutlook);
  const first = outlook < 0 ? sources.findIndex(needsSetup) : outlook;
  return first < 4 ? sources.slice(0, 4) : [sources[first], ...sources.slice(0, 3)];
}

// Only an instruction that the person can see should defer another repair.
export function hasOutlookSignIn(data: FeedHealth | null): boolean {
  return data?.version === 1 && warningShown(data) && data.sources.some(needsOutlook);
}

export function hasSetupStep(data: FeedHealth | null): boolean {
  return data?.version === 1 && warningShown(data) && data.sources.some(needsSetup);
}

// A visible repair takes the place of the empty feed's getting-started tip.
export function hasFeedRepair(data: FeedHealth | null): boolean {
  return data?.version === 1 && warningShown(data) && visibleSources(data.sources).some(
    source => /Run `careerbrew (?:connect [a-z]+|secret set [\w.-]+|work feed pull)`\./.test(source.note ?? ""),
  );
}

export function useFeedHealth() {
  const q = useData(api.feedHealth, [], { live: true, key: null });
  const { data, loading, error, reload } = q;
  useEffect(() => {
    // Server-relative delay avoids trusting the browser's wall clock. A visible
    // one-minute bound also covers new row-review and acquisition deadlines.
    const until = data?.next_expiry ? Date.parse(data.next_expiry) - Date.parse(data.as_of) : 60000;
    const delay = Number.isFinite(until) ? Math.min(60000, Math.max(1000, until)) : 60000;
    const timer = document.visibilityState === "visible" && !loading ? window.setTimeout(reload, delay) : null;
    const visible = () => {
      if (document.visibilityState === "visible") reload();
      else if (timer !== null) window.clearTimeout(timer);
    };
    document.addEventListener("visibilitychange", visible);
    return () => {
      if (timer !== null) window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", visible);
    };
  }, [data, reload, loading, error]);
  return q;
}
