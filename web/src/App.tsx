import { Fragment, useEffect, useState } from "react";
import { ActionsView } from "./actions";
import { IndieView } from "./indie";
import { api } from "./api";
import { startLiveRefresh, useLiveStatus } from "./live";
import { ReportsView } from "./reports";
import { JobSearchView } from "./search";
import { followLink, isBlocked, navGroups, personalOnly, type Role, useRoute, VIEWS } from "./router";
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
  // On a phone the views sit behind one Menu button (comfort budget, goal 2026-10-22); opening a view closes it.
  const [menuOpen, setMenuOpen] = useState(false);
  useEffect(() => setMenuOpen(false), [route.view, route.param]);
  const view = {
    dashboard: <DashboardView />,
    teach: <TeachView />,
    goals: <GoalsView />,
    today: <TodayView />,
    workday: <WorkDayView />,
    standup: <StandupView />,
    notifications: <NotificationsView focus={route.param} />,
    week: <WeekView epoch={session.epoch} />,
    search: <JobSearchView />,
    jobs: <div className="stack"><JobsView /><ProfessionSwitchBlock /></div>,
    interviews: <InterviewsView company={route.param} />,
    practice: <PracticeView />,
    library: <LibraryView pageId={route.param} />,
    indie: <IndieView />,
    work: projectsPage ? <ProjectsView /> : <WorkView />,
    review: <ReviewView />,
    reports: <ReportsView id={route.param} />,
    setup: <SetupView />,
    actions: <ActionsView name={route.param} />,
  }[route.view];
  // Job-hunt views answer 403 on a corporate-role machine by design: hide them, skip their fetches (#52, #65).
  const blocked = isBlocked(current, role);
  return (
    <div className="app">
      <aside className="side" data-menu={menuOpen ? "open" : "closed"}>
        <a className="brand" href="#/today"><span className="brand-mark" aria-hidden="true">cb</span>careerbrew</a>
        <button type="button" className="menu-toggle" aria-expanded={menuOpen} aria-controls="views-nav" onClick={() => setMenuOpen((o) => !o)}>
          <span aria-hidden="true">{menuOpen ? "✕" : "☰"}</span> Menu
        </button>
        <nav aria-label="Views" id="views-nav" onClick={(e) => (e.target as HTMLElement).closest("a") && setMenuOpen(false)}>
          {navGroups(VIEWS, role).map(({ group, views }) => (
            <div key={group} className="nav-group">
              <div className="nav-label">{group}</div>
              {views.map((v) => (
                <a key={v.id} href={`#/${v.id}`} aria-current={route.view === v.id ? "page" : undefined} onClick={(e) => followLink(e, `#/${v.id}`)}>{v.label}</a>
              ))}
            </div>
          ))}
        </nav>
        <p className="side-foot">Local only · 127.0.0.1</p>
      </aside>
      <main>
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
            <BlockError label="this page" error="This link is broken. Retry to open the dashboard." retry={() => { window.location.hash = "#/dashboard"; }} />
          ) : session.state === "checking" ? (
            <Loading label="your sign-in" />
          ) : typeof session.state === "object" ? (
            <BlockError label="your sign-in" error={session.state.error} busy={session.retrying} retry={session.retry} />
          ) : session.state !== "ok" ? (
            <SignInPage state={session.state} view={route.view} onRetry={session.retry} busy={session.retrying} />
          ) : blocked && role === null ? null : blocked && role === "corporate" ? (
            <p className="callout" role="status">This view is not available here: job-hunt views are personal-only, and this is a corporate machine.</p>
          ) : personalOnly(current) && role === undefined ? (
            <Loading label={current.label.toLowerCase()} />
          ) : (
            <Fragment key={route.view === "week" ? "week" : session.epoch}>{view}</Fragment>
          )}
        </div>
      </main>
    </div>
  );
}
