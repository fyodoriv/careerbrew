// Health belongs to this mounted browser view. The server owns acquisition age.
import type { FeedHealth, ResultRow, SourceHealth, SourceHealthStatus } from "./api";
import { checkInSetup, hasOutlookSignIn, hasSetupStep, outlookCommand as command, outlookSettings as settings, visibleSources, warningShown } from "./useFeedHealth";
import { BlockError } from "./views";

const messages: Record<SourceHealthStatus, string> = {
  healthy: "Work sources are current.", missing: "Work sources are not set up.",
  stopped: "Work source refresh is stopped.", stale: "Work sources need a fresh pull.",
  error: "The latest work source check failed.", unknown: "Work source freshness is unknown.",
};

const lastCheck: Record<SourceHealthStatus, string> = {
  healthy: "Work sources were current.", missing: "Work sources were not set up.",
  stopped: "Work source refresh was stopped.", stale: "Work sources needed a fresh pull.",
  error: "The previous work source check failed.", unknown: "Work source freshness was unknown.",
};

const sourceStatus: Record<SourceHealthStatus, string> = {
  healthy: "is current", missing: "has no data", stopped: "is no longer refreshing",
  stale: "needs a fresh pull", error: "could not refresh", unknown: "has no freshness information",
};

function age(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds) || seconds < 0) return "unknown age";
  if (seconds < 60) return "less than a minute ago";
  const minutes = Math.floor(seconds / 60);
  return minutes < 60 ? `${minutes} min ago` : `${Math.floor(minutes / 60)} h ago`;
}

function sourceDescription(source: SourceHealth) {
  const seconds = source.age_seconds;
  const acquired = seconds !== null && Number.isFinite(seconds) && seconds >= 0 ? ` Last acquired ${age(seconds)}.` : "";
  return `${sourceStatus[source.health]}.${acquired}`;
}

function RepairRequest({ status, missingFile }: { status: SourceHealthStatus; missingFile?: boolean }) {
  if (missingFile) return <p>Recent work may be missing from Today and Standup. Restore the missing file, then run <code>careerbrew work live cycle</code>.</p>;
  const request = status === "missing" ? "Set up my Careerbrew work feed." : status === "stopped" ? "Start refreshing my Careerbrew work feed." : "Check and refresh my Careerbrew work sources.";
  return <p>Recent work may be missing from Today and Standup. In your work chat, ask “{request}”</p>;
}

// Keep each failure on screen. Share the command with the first visible
// Outlook failure unless Today already shows the step above this notice.
function sourceNotes(sources: SourceHealth[], outlookStepShown: boolean | "feed", connectionShown: boolean) {
  let shown = outlookStepShown === true;
  let feedShown = outlookStepShown === "feed";
  return visibleSources(sources).map(source => {
    let text = source.note ?? sourceDescription(source);
    if (text.endsWith(checkInSetup)) text = text.slice(0, -checkInSetup.length);
    if (connectionShown && !(source.name.startsWith("outlook connector") && text.endsWith(command))) {
      text = text.replace(/ Run `careerbrew (?:connect [a-z]+|secret set [\w.-]+)`\./g, "");
    }
    if (source.name.startsWith("outlook connector") && text.endsWith(command)) {
      if (shown) text = text.slice(0, -command.length);
      shown = true;
    }
    if (source.name.startsWith("outlook connector") && text.endsWith(settings)) {
      if (feedShown) text = text.slice(0, -settings.length);
      feedShown = true;
    }
    return <li key={source.name}>{source.name}: {text}</li>;
  });
}

export function FeedHealthNotice({ data, loading = false, error = null, onRetry, outlookStepShown = false, connectionShown = false }: { data: FeedHealth | null; outlookStepShown?: boolean | "feed"; connectionShown?: boolean; loading?: boolean; error?: string | null; onRetry?: () => void }) {
  const valid = data && data.version === 1 ? data : null;
  const message = error?.startsWith("This view is not available here:") ? `${error}. Fix: check the machine role in Setup.` : error;
  const failure = message && <BlockError label="work source health" error={message.replace(".. Fix:", ". Fix:")}
    retry={onRetry ?? (() => window.location.reload())} busy={loading} />;
  if (!valid && failure) return <section className="feed-health" aria-label="Work source health">{failure}</section>;
  if (!valid && loading) {
    return <section className="callout feed-health" aria-label="Work source health" aria-busy="true"><p aria-live="polite"><strong>Checking work source freshness…</strong></p></section>;
  }
  // A missing/invalid response must not look like a successful source check.
  if (!valid) return <section className="callout callout-warn feed-health" aria-label="Work source health"><p><strong>Work source freshness is unknown.</strong></p><RepairRequest status="unknown" /></section>;
  const warning = warningShown(valid);
  const showSetup = !connectionShown && !hasOutlookSignIn(valid) && hasSetupStep(valid);
  const missingFile = valid.status === "missing" && valid.reason === "required-gap";
  const status = missingFile ? `A required work source file ${error ? "was" : "is"} missing.` : (error ? lastCheck : messages)[valid.status];
  return <section className={`${warning ? "callout callout-warn" : "callout"} feed-health`} aria-label="Work source health">
    {failure}
    <p><strong>{error ? `Last known status: ${status}` : status}</strong>{valid.mode === "direct" && <> Direct batch coverage: {valid.healthy} of {valid.required} required sources. Adapters {valid.running ? "running" : "stopped"}.</>}</p>
    {valid.reason === "optional-gap" && <p>An optional source needs attention.</p>}
    {warning && valid.sources.length > 0 && <ul>{sourceNotes(valid.sources, outlookStepShown, connectionShown || showSetup || hasOutlookSignIn(valid))}</ul>}
    {showSetup && <p><a href="#/setup">Check the failed connection in Setup</a></p>}
    {warning && valid.sources.length > 4 && <p>{valid.sources.length - 4} more sources are included in this check.</p>}
    {warning && (!(connectionShown || showSetup) || valid.status !== "missing" || missingFile) && <RepairRequest status={valid.status} missingFile={missingFile} />}
    {valid.row_review.status !== "current" && <p>Row facts {valid.row_review.status === "due" ? `were supplied ${age(valid.row_review.age_seconds)}; review is due` : "have an unknown review time"}. In your work chat, ask for a review of the saved row facts before updating them. New activity does not review them.</p>}
  </section>;
}

export function SourceAge({ row, health }: { row: ResultRow; health: FeedHealth | null }) {
  const source = health?.sources?.find((item) => item.name === row.feed_source);
  return <span className="muted small source-age"> Source {source ? sourceDescription(source) : "freshness unknown."}</span>;
}
