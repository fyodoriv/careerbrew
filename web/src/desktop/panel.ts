// Which desktop window this tab belongs to. `work.ts start` puts an opaque key
// in the link's query, which every route keeps, so the launcher finds this tab
// again. It names a window and grants nothing. Browser-tab scope.
const KEY = "careerbrew-panel";

export function capturePanel(address: string = window.location.search + window.location.hash): string {
  let key = /[?&]panel=([a-f0-9]{32})(?![a-f0-9])/.exec(address)?.[1] ?? "";
  try {
    if (key) sessionStorage.setItem(KEY, key);
    else key = sessionStorage.getItem(KEY) ?? "";
  } catch { /* Keep what the link gave. */ }
  // A link can drop the query. Put it back.
  const url = new URL(window.location.href);
  if (key && url.searchParams.get("panel") !== key) {
    url.searchParams.set("panel", key);
    window.history.replaceState(window.history.state, "", url);
  }
  return key;
}
