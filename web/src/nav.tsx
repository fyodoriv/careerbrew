import { useEffect, useRef, useState } from "react";
import { detailsFor, followLink, menuFor, type Role, tabsFor, VIEWS, type ViewId } from "./router";

type View = (typeof VIEWS)[number];
const viewOf = (id: ViewId): View => VIEWS.find((v) => v.id === id)!;
// The tab a view sits under: its own page, or the one it is a detail of. A menu page has none.
const homeOf = (v: View): ViewId | undefined => ("tab" in v ? v.id : "home" in v ? v.home : undefined);

function ViewLink({ view, current, label = view.label }: { view: View; current: ViewId; label?: string }) {
  const hash = `#/${view.id}`;
  const here = view.id === current ? "page" : homeOf(viewOf(current)) === view.id ? "true" : undefined;
  return <a href={hash} aria-current={here} onClick={(e) => followLink(e, hash)}>{label}</a>;
}

// The panel's one navigation: three tabs, and a menu for history, tools and settings.
export function PanelNav({ current, param, role }: { current: ViewId; param?: string; role: Role }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLElement>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  useEffect(() => setOpen(false), [current, param]);
  useEffect(() => {
    if (!open) return;
    const away = (e: Event) => { if (!box.current?.contains(e.target as Node)) setOpen(false); };
    const escape = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      setOpen(false);
      toggle.current?.focus();
    };
    document.addEventListener("pointerdown", away);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", away);
      document.removeEventListener("keydown", escape);
    };
  }, [open]);
  const inMenu = "menu" in viewOf(current);
  return (
    <header className="side" data-menu={open ? "open" : "closed"}>
      <a className="brand" href="#/today"><span className="brand-mark" aria-hidden="true">cb</span>careerbrew</a>
      <nav aria-label="Views" ref={box} onClick={(e) => (e.target as HTMLElement).closest("a") && setOpen(false)}>
        <div className="tabs">
          {tabsFor(VIEWS, role).map((v) => <ViewLink key={v.id} view={v} current={current} label={"tab" in v ? v.tab : v.label} />)}
        </div>
        <button type="button" ref={toggle} className="menu-toggle" data-current={inMenu || undefined} aria-label="History, tools and settings" aria-expanded={open} aria-controls="views-menu" onClick={() => setOpen((o) => !o)}>
          <span aria-hidden="true">•••</span>
        </button>
        <div className="menu" id="views-menu" hidden={!open}>
          {menuFor(VIEWS, role).map(({ group, views }) => (
            <div key={group} className="nav-group">
              <div className="nav-label">{group}</div>
              {views.map((v) => <ViewLink key={v.id} view={v} current={current} />)}
            </div>
          ))}
          <p className="side-foot">Local only · 127.0.0.1</p>
        </div>
      </nav>
    </header>
  );
}

// The pages under one tab, linked from the tab's own page.
export function DetailNav({ home, role }: { home: ViewId; role: Role }) {
  const views = detailsFor(VIEWS, home, role);
  const name = viewOf(home);
  if (!views.length) return null;
  return (
    <nav className="details-nav" aria-label={`More in ${"tab" in name ? name.tab : name.label}`}>
      {views.map((v) => <ViewLink key={v.id} view={v} current={home} />)}
    </nav>
  );
}

// A detail or menu page leads back to its tab.
export function BackLink({ current }: { current: ViewId }) {
  const view = viewOf(current);
  if ("tab" in view) return null;
  const home = viewOf(homeOf(view) ?? "today");
  const hash = `#/${home.id}`;
  return <a className="back" href={hash} onClick={(e) => followLink(e, hash)}>← Back to {"tab" in home ? home.tab : home.label}</a>;
}
