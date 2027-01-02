import { Fragment, useEffect, useState } from "react";
import { ActionsView } from "./actions";
import { IndieView } from "./indie";
import { api } from "./api";
import { startLiveRefresh, useLiveStatus } from "./live";
import { ReportsView } from "./reports";
import { JobSearchView, PipelineFirst } from "./search";
import { DesktopSignIn } from "./desktop/DesktopSignIn";
import { capturePanel } from "./desktop/panel";
import { InterviewVim } from "./desktop/WorkPanel";
import { BackLink, DetailNav, PanelNav } from "./nav";
import { isBlocked, personalOnly, type Role, useRoute, VIEWS } from "./router";
import { NotificationsView } from "./notifications";
import { ProjectsView } from "./projects";
import { useSession } from "./session";
import { SignInPage } from "./signin";
import { StandupView } from "./standup";
import { WorkDayView } from "./workday";
import { GoalsView, TeachView } from "./teach";
import { ProfessionSwitchBlock } from "./profession";
import { BlockError, DashboardView, InterviewsView, JobsView, LibraryView, Loading, PracticeView, ReviewView, SetupView, TodayView, WeekView, WorkView } from "./views";

export default function App() {
  const session = useSession();
  const route = useRoute();
  const signedIn = session.state === "ok";
  const [lookup, setLookup] = useState<{ epoch: number; role: Role; attempt: number }>();
  const [attempt, setAttempt] = useState(0);
  const role = signedIn && lookup?.epoch === session.epoch ? lookup.role : undefined;
  useEffect(() => {
    if (!signedIn) return;
    let active = true;
    const finish = (value: Role) => {
      if (active) setLookup({ epoch: session.epoch, attempt, role: value === "personal" || value === "corporate" ? value : null });
    };
    api.overview().then((o) => finish(o.role)).catch(() => finish(null));
    return () => { active = false; };
  }, [signedIn, session.epoch, attempt]);
  useEffect(() => (signedIn ? startLiveRefresh() : undefined), [signedIn]);
  const live = useLiveStatus();
  const current = VIEWS.find((v) => v.id === route.view)!;
  const projectsPage = route.view === "work" && route.param === "projects";
  const title = projectsPage ? "Projects" : current.label;
  const hint = projectsPage
    ? "Every project in one place: what is active now, and what is inactive with why and since when."
    : current.hint;
  useEffect(() => {
    document.title = `${title} · careerbrew`;
  }, [title]);
  const view = {
    dashboard: <DashboardView />,
    teach: <TeachView />,
    goals: <GoalsView />,
    today: <TodayView personal={role === "personal"} liveStale={live.stale} watchReloadFailed={live.watchReloadFailed} budgetWarning={live.budgetWarning} />,
    workday: <WorkDayView />,
    standup: <StandupView />,
    notifications: <NotificationsView focus={route.param} />,
    week: <WeekView epoch={session.epoch} />,
    search: <JobSearchView />,
    jobs: <div className="stack"><PipelineFirst /><JobsView /><ProfessionSwitchBlock /></div>,
    interviews: <InterviewsView company={route.param} />,
    practice: (
      <div className="stack">
        <p className="more-link"><a href="#/teach">Continue your lesson</a></p>
        {capturePanel() && <InterviewVim />}
        {/* Cards and study hours are job-hunt data: a corporate or unknown machine never asks for them. */}
        {role === "personal" && <PracticeView />}
      </div>
    ),
    library: <LibraryView pageId={route.param} />,
    indie: <IndieView />,
    work: projectsPage ? <ProjectsView /> : <WorkView />,
    review: <ReviewView />,
    reports: <ReportsView id={route.param} />,
    setup: <SetupView budgetWarning={live.budgetWarning} />,
    actions: <ActionsView name={route.param} />,
  }[route.view];
  // Job-hunt views answer 403 on a corporate-role machine by design: hide them, skip their fetches (#52, #65).
  const blocked = isBlocked(current, role);
  return (
    <div className="app">
      <PanelNav current={route.view} param={route.param} role={role} />
      <main>
        <BackLink current={route.view} />
        {!(route.view === "standup" && session.state === "ok" && !blocked) && <header className="page-head">
          <h1>{title}</h1>
          <p className="muted">{hint}</p>
        </header>}
        {/* One gap between every stacked block of every view (issue #142). */}
        <div className="stack view">
          {signedIn && live.stale && (
            // Issue #842: live views keep their last answer while the server does not answer; say so once for the page.
            <p className="callout callout-warn live-stale" role="status">
              <span>Live refresh stopped: careerbrew is not answering. {live.lastOk === null ? "No update since this page opened." : `Last update ${new Date(live.lastOk).toTimeString().slice(0, 5)}.`}</span>{" "}
              This page may be outdated. <button type="button" onClick={live.retry}>Retry</button>
            </p>
          )}
          {!route.broken && role === null && (
            <BlockError label="the machine role" error="Personal views are unavailable. Retry to check this machine." busy={lookup?.attempt !== attempt} retry={() => setAttempt((n) => n + 1)} />
          )}
          {route.broken ? (
            <BlockError label="this page" error="This link is broken. Retry to open Today." retry={() => { window.location.hash = "#/today"; }} />
          ) : session.state === "checking" ? (
            <Loading label="your sign-in" />
          ) : typeof session.state === "object" ? (
            <BlockError label="your sign-in" error={session.state.error} busy={session.retrying} retry={session.retry} />
          ) : session.state === "signed-out" && capturePanel() ? (
            <DesktopSignIn onPaired={session.adopt} onRecheck={session.retry} busy={session.retrying} />
          ) : session.state !== "ok" ? (
            <SignInPage state={session.state} view={route.view} onRetry={session.retry} busy={session.retrying} />
          ) : blocked && role === null ? null : blocked && role === "corporate" ? (
            <p className="callout" role="status">This view is not available here: job-hunt views are personal-only, and this is a corporate machine.</p>
          ) : personalOnly(current) && role === undefined ? (
            <Loading label={current.label.toLowerCase()} />
          ) : (
            <Fragment key={route.view === "week" ? "week" : session.epoch}>{view}</Fragment>
          )}
          {signedIn && !route.broken && "tab" in current && <DetailNav home={current.id} role={role} />}
        </div>
      </main>
    </div>
  );
}
