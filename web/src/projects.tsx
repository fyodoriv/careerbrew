import { useState } from "react";
import { ActStatus } from "./act-status";
import { useAct } from "./act";
import { api, localDate, type WorkProject } from "./api";
import { PAGE_SIZE } from "./order";
import { Paged } from "./pager";
import { Empty, Section, State } from "./views";
import { keepDates, withCode } from "./text";
import { useData } from "./useData";

// Issue #520: every project once, grouped by status (`#/work/projects`). Deactivate asks for a one-line reason
// and runs `work.project.deactivate`; Activate runs `work.project.activate`. Both go through the registered
// actions, so the CLI and the web app share one handler. The reason draft lives here, outside `State`, so a
// background refresh never wipes what the owner is typing.
export function ProjectsView() {
  const q = useData(api.workProjects);
  const act = useAct();
  const [pausing, setPausing] = useState<string | null>(null);
  const [reason, setReason] = useState("");
  const [cliError, setCliError] = useState("");

  const startPause = (name: string) => {
    setPausing(name);
    setReason("");
    setCliError("");
    act.clear();
  };

  const cancelPause = () => {
    setPausing(null);
    setReason("");
    setCliError("");
  };

  const confirmPause = async (p: WorkProject) => {
    const trimmed = reason.trim();
    if (!trimmed || trimmed.length > 500 || trimmed.includes("\n")) {
      setCliError("Give a one-line reason of 1 to 500 characters.");
      return;
    }
    const res = await act.run(() => api.runAction("work.project.deactivate", { name: p.name, reason: trimmed }));
    if (!res) return;
    if (res.exit !== 0) {
      setCliError(res.output.trim() || `careerbrew work project deactivate exited ${res.exit}`);
      return;
    }
    cancelPause();
    q.reload();
  };

  const activate = async (p: WorkProject) => {
    setCliError("");
    const res = await act.run(() => api.runAction("work.project.activate", { name: p.name }));
    if (!res) return;
    if (res.exit !== 0) {
      setCliError(res.output.trim() || `careerbrew work project activate exited ${res.exit}`);
      return;
    }
    if (pausing === p.name) cancelPause();
    q.reload();
  };

  return (
    <State q={q} label="your projects">
      {(d) => {
        const active = d.projects.filter((p) => p.status === "active");
        const inactive = d.projects
          .filter((p) => p.status !== "active")
          .sort((a, b) => b.status_since.localeCompare(a.status_since) || a.name.localeCompare(b.name));
        const meta = (p: WorkProject) => (
          <span className="muted small meta-stack">
            <span>Last update {p.last_update ? keepDates(localDate(p.last_update)) : "never"}</span>
            <span>
              {p.sources} source{p.sources === 1 ? "" : "s"}
              {p.stale ? ` · ${p.stale} stale` : ""}
              {p.prep ? ` · prep ready ${p.prep.done}/${p.prep.total}` : ""}
            </span>
          </span>
        );
        return (
          <>
            <Section title={`Active (${active.length})`} block="projects-active" action={<a className="small" href="#/work">Work overview</a>}>
              <ActStatus act={act} label="Updating…" />
              {cliError && !pausing && <p className="error" role="alert">{withCode(cliError)}</p>}
              {active.length ? (
                <Paged id="projects-active" rows={active} size={PAGE_SIZE["projects-active"]} noun="active projects">
                  {(rows) => (
                    <ul className="rows">
                      {rows.map((p) => (
                        <li key={p.name} data-project={p.name} data-status={p.status}>
                          <div className="row-head">
                            <span>
                              <strong>{p.name}</strong>
                              {p.title && <> · {p.title}</>}
                              {p.group && <> <span className="tag">{p.group}</span></>}
                            </span>
                            {meta(p)}
                          </div>
                          {p.parent && <div className="muted small">part of {p.parent}</div>}
                          <div className="buttons">
                            <button type="button" aria-label={`Deactivate ${p.name}`} aria-expanded={pausing === p.name} disabled={act.busy} onClick={() => (pausing === p.name ? cancelPause() : startPause(p.name))}>
                              Deactivate
                            </button>
                          </div>
                          {pausing === p.name && (
                            <form className="quick-add" aria-label={`Reason to deactivate ${p.name}`} onSubmit={(e) => { e.preventDefault(); void confirmPause(p); }}>
                              <label className="field-block" htmlFor={`deactivate-reason-${p.name}`}>
                                Reason for pausing {p.name}
                                <input id={`deactivate-reason-${p.name}`} value={reason} maxLength={500} disabled={act.busy} placeholder="Why this project is paused" onChange={(e) => setReason(e.target.value)} />
                              </label>
                              <div className="buttons">
                                <button type="submit" className="primary" disabled={act.busy || !reason.trim()}>Pause project</button>
                                <button type="button" disabled={act.busy} onClick={cancelPause}>Cancel</button>
                              </div>
                              {cliError && <p className="error" role="alert">{withCode(cliError)}</p>}
                            </form>
                          )}
                        </li>
                      ))}
                    </ul>
                  )}
                </Paged>
              ) : (
                <Empty>No active projects: <code>careerbrew work project add &lt;name&gt;</code>.</Empty>
              )}
            </Section>
            <Section title={`Inactive (${inactive.length})`} block="projects-inactive">
              {inactive.length ? (
                <Paged id="projects-inactive" rows={inactive} size={PAGE_SIZE["projects-inactive"]} noun="inactive projects">
                  {(rows) => (
                    <ul className="rows">
                      {rows.map((p) => (
                        <li key={p.name} data-project={p.name} data-status={p.status}>
                          <div className="row-head">
                            <span>
                              <strong>{p.name}</strong>
                              {p.title && <> · {p.title}</>}
                              {p.group && <> <span className="tag">{p.group}</span></>}
                            </span>
                            {meta(p)}
                          </div>
                          <div className="muted small">
                            Inactive since {p.status_since ? keepDates(p.status_since) : "an earlier date"}
                            {p.parent ? ` · part of ${p.parent}` : ""}
                          </div>
                          <div className="small wrap-anywhere">Reason: {p.status_reason || "No reason recorded."}</div>
                          <div className="buttons">
                            <button type="button" aria-label={`Activate ${p.name}`} disabled={act.busy} onClick={() => void activate(p)}>Activate</button>
                          </div>
                        </li>
                      ))}
                    </ul>
                  )}
                </Paged>
              ) : (
                <Empty>No inactive projects. Deactivate a project here, or run <code>careerbrew work project archive &lt;name&gt;</code>, to pause it.</Empty>
              )}
            </Section>
          </>
        );
      }}
    </State>
  );
}
