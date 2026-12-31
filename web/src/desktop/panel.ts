// Which desktop window this tab belongs to. `work.ts start` puts an opaque key
// in the link. It names a window and grants nothing. Browser-tab scope.
const KEY = "careerbrew-panel";

export function capturePanel(hash: string = window.location.hash): string {
  const found = /[?&]panel=([a-f0-9]{32})(?![a-f0-9])/.exec(hash)?.[1];
  try {
    if (found) sessionStorage.setItem(KEY, found);
    return sessionStorage.getItem(KEY) ?? "";
  } catch {
    return found ?? "";
  }
}
