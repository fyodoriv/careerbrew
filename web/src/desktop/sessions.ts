// Host links supplement the existing list. The panel process owns this map.
// Closing a worker removes its link. Idle process exit drops the whole map.
export type Host = "claude" | "codex" | "orca";
export type Activity = "now" | "soon" | "working" | "done";
export type Link = {
  id: string;
  host: Host;
  target: string;
  // Once two registrations clash, a retry must never use the other ID.
  // This flag lives with the Orca link, including across daemon handovers.
  exactOnly?: true;
  parent?: string;
  // The spelling used before resolving or moving this child's parent.
  // Carry it with the link until the child detaches or changes parents.
  parentAlias?: string;
  label: string;
  attention: Activity;
};
export type Project = {
  id: string;
  state: string;
  project?: string;
  attention: Activity;
  ended?: string;
  activity?: { status?: string };
};
export type Place = {
  orcaSessionId: string;
  state: string;
  worktreeId: string;
  terminalHandle?: string;
  workspace: string;
  title: string;
};
export type Row = Pick<Link, "id" | "label" | "attention" | "parent"> & {
  host?: Host;
  target?: string;
};
const uuid = /^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/i;
export const validId = (s: string) => /^[a-zA-Z0-9][a-zA-Z0-9._:-]{0,63}$/.test(s);
export const priorities: Activity[] = ["now", "soon", "working", "done"];

export function targetId(host: Host, raw: string) {
  if (host === "claude" && raw.startsWith("local_") && uuid.test(raw.slice(6))) return raw;
  if (host === "codex" && uuid.test(raw)) return raw;
  const id = raw.replace(/^orca_session_id:/, "");
  if (host === "orca" && uuid.test(id)) return id;
  throw new Error("Use the original desktop session identifier.");
}

export function destination(host: Host, raw: string) {
  const id = targetId(host, raw);
  if (host === "claude") return "claude://claude.ai/epitaxy/" + id;
  if (host === "codex") return "codex://threads/" + id;
  return null;
}

// Only an Orca chat registered under its own session ID has a second spelling.
// A project can have a UUID of its own. A different app can use that UUID too.
function alternateChatId(row: Row) {
  if (row.host !== "orca" || typeof row.target !== "string" || !row.target) return;
  const full = "orca_session_id:" + row.target;
  if (row.id === row.target) return full;
  if (row.id === full) return row.target;
}

function orcaPeer(links: ReadonlyMap<string, Link>, id: string) {
  const raw = id.replace(/^orca_session_id:/, "");
  const other = links.get(raw === id ? "orca_session_id:" + id : raw);
  return other && alternateChatId(other) === id ? other : undefined;
}

// An older daemon sends unmarked links in insertion order. A later exact
// parent can disambiguate an earlier chain. Still validate each link in track.
export function replayLinks(links: (Link | null)[]) {
  const exact = new Set(links.flatMap(link => link && !alternateChatId(link) ? [link.id] : []));
  return links.map(link => {
    const other = link && alternateChatId(link);
    return other && exact.has(other) ? { ...link, exactOnly: true } : link;
  });
}

export function registeredId(links: ReadonlyMap<string, Link>, id: string) {
  if (links.has(id)) return id;
  const other = orcaPeer(links, id);
  return other && !other.exactOnly ? other.id : id;
}

export function track(links: Map<string, Link>, link: Link) {
  const { id, parent, host, label, attention } = link;
  if (!validId(id) || (parent && !validId(parent)) || !priorities.includes(attention)
      || !label || label.length > 80 || Array.from(label).some(c => c.charCodeAt(0) < 32)) {
    throw new Error("Invalid worker details.");
  }
  const next = { ...link, target: targetId(host, link.target) };
  const old = links.get(id);
  const alternate = alternateChatId(next);
  const changes = new Map<string, Link>();
  function moveChildren(from: string, to: string) {
    for (const child of links.values()) {
      if (child.parent === from) changes.set(child.id, { ...child, parent:to, parentAlias:from });
    }
  }
  if (alternate) {
    // Update the first registration, or use the free spelling if this ID
    // already belongs to an independent project or another app.
    if (orcaPeer(links, id)) next.id = alternate;
    else if (old && !alternateChatId(old)) {
      if (links.has(alternate)) throw new Error("Use a separate worker ID.");
      next.id = alternate;
    }
    const other = next.id === id ? alternate : id;
    if (links.has(other) || links.get(next.id)?.exactOnly) next.exactOnly = true;
    // A waiting child can name this parent before either spelling is known.
    // Bind it once so a later arrival cannot take the child by using that ID.
    if (!next.exactOnly && !links.has(next.id)) moveChildren(other, next.id);
  } else {
    // An exact registration can arrive after Orca has used both spellings.
    // Move the Orca link to the other key without losing its worker details.
    const free = old && alternateChatId(old);
    if (old && free) {
      if (old.exactOnly || links.has(free)) throw new Error("Use a separate worker ID.");
      changes.set(free, { ...old, id:free, exactOnly:true });
      moveChildren(id, free);
    } else {
      const peer = orcaPeer(links, id);
      if (peer) changes.set(peer.id, { ...peer, exactOnly:true });
    }
  }

  // Check the proposed chain before publishing either key. A moved worker
  // can be the new worker's parent.
  changes.set(next.id, next);
  const proposed = new Map(links);
  for (const [key, value] of changes) proposed.set(key, value);
  // A status refresh may repeat the original spelling after a collision.
  // Only the same worker can carry its previous binding across a refresh.
  if (parent) {
    const prior = links.get(next.id);
    if (prior?.host === host && prior.target === next.target && prior.parent &&
        (parent === prior.parent || parent === prior.parentAlias)) {
      next.parent = prior.parent;
      next.parentAlias = prior.parentAlias;
    } else {
      next.parent = registeredId(proposed, parent);
      if (next.parent !== parent) next.parentAlias = parent;
    }
  }
  const seen = new Set([next.id]);
  for (let p = next.parent; p;) {
    const key = registeredId(proposed, p);
    if (seen.has(key)) throw new Error("Circular worker relationship.");
    seen.add(key);
    p = proposed.get(key)?.parent;
  }
  for (const [key, value] of changes) links.set(key, value);
}

function attention(state: string, fallback: Activity): Activity {
  if (fallback === "now" || state === "blocked" || state === "waiting") return "now";
  if (state === "working") return "working";
  if (state === "done") return "done";
  return fallback;
}

// A UUID alone never identifies the host. Use explicit links, Claude's
// desktop prefix, or an exact match against the local Orca session list.
export function rows(projects: Project[], links: Map<string, Link>, places: Pick<Place, "orcaSessionId" | "state">[]): Row[] {
  const local = new Map(places.map(p => [p.orcaSessionId, p]));
  const active = new Map<string, Row>();
  const closed = new Set<string>();
  for (const project of projects) {
    const { id, state } = project;
    if (active.has(id)) continue;
    const registered = registeredId(links, id);
    if (!validId(id) || project.ended || state === "ended" ||
        (state !== "live" && project.activity?.status !== "running")) {
      closed.add(registered);
      continue;
    }
    const link = links.get(registered);
    const raw = id.replace(/^orca_session_id:/, "");
    const separate = link ? link.host !== "orca" : orcaPeer(links, id)?.exactOnly;
    const place = separate ? undefined : local.get(link?.target ?? raw);
    const host = link?.host ?? (place ? "orca" :
      id.startsWith("local_") && uuid.test(id.slice(6)) ? "claude" : undefined);
    // A restricted listing replaces the project with an eight-digit digest.
    const name = project.project && !/^[a-f0-9]{8}$/.test(project.project) ? project.project : "";
    const label = link?.label || name || "Project session";
    active.set(id, {
      id, label, host, target: link?.target ?? (place ? raw : id),
      parent: link?.parent,
      attention: project.attention === "now" ? "now" :
        attention(place?.state ?? "", link?.attention ?? project.attention),
    });
  }
  for (const [id, link] of links) {
    if (active.has(id) || closed.has(id)) continue;
    const place = link.host === "orca" ? local.get(link.target) : undefined;
    active.set(id, { ...link, attention: attention(place?.state ?? "", link.attention) });
  }
  // A worker can be registered before its project row. Prefer the project
  // when two observations describe the same window. Keep child links intact.
  const ids = new Map<string, string>();
  const aliases = new Map<string, string>();
  for (const row of active.values()) {
    if (!row.host) continue;
    const key = row.host + "/" + row.target;
    const first = ids.get(key);
    if (!first) {
      ids.set(key, row.id);
      continue;
    }
    aliases.set(row.id, first);
    const original = active.get(first)!;
    original.parent ??= row.parent;
    if (!links.has(first) && links.has(row.id)) original.label = row.label;
    if (priorities.indexOf(row.attention) < priorities.indexOf(original.attention)) {
      original.attention = row.attention;
    }
  }
  // Resolve both parent spellings once. An exact row always wins.
  for (const r of active.values()) {
    const other = alternateChatId(r);
    if (!other || links.get(r.id)?.exactOnly || links.has(other) || active.has(other) || closed.has(other)) continue;
    aliases.set(other, aliases.get(r.id) ?? r.id);
  }
  const result: Row[] = [];
  const seen = new Set<string>();
  function visit(parent?: string) {
    for (const r of active.values()) {
      const p = r.parent && (aliases.get(r.parent) ?? r.parent);
      if (seen.has(r.id) || aliases.has(r.id) || parent !== (p && active.has(p) && p !== r.id ? p : undefined)) continue;
      seen.add(r.id);
      result.push({ ...r, parent });
      visit(r.id);
    }
  }
  visit();
  // Even if two parents alias each other, no distinct window is lost.
  for (const r of active.values()) {
    if (seen.has(r.id) || aliases.has(r.id)) continue;
    seen.add(r.id);
    result.push({ ...r, parent: undefined });
    visit(r.id);
  }
  return result;
}
