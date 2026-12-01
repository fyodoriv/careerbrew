import { indieBoard } from "../e2e/indie-board";
import { open, region, shot, test, TODAY } from "./helpers";

// US-119: every personal project at once. The seed has no personal repos, so /api/indie answers a synthetic board:
// one project that needs me now (deadline passed, CI red), two to look at soon, and the totals footer.
test("US-119: the Indie view, the table with its totals and the project cards", async ({ page }) => {
  const board = indieBoard(TODAY);
  await page.route("**/api/indie", (route) => (route.request().method() === "GET" ? route.fulfill({ contentType: "application/json", body: JSON.stringify(board) }) : route.fallback()));
  await open(page, "indie");
  await shot(region(page, "All projects"), "indie-summary");
  await shot(region(page, "Projects"), "indie-projects");
});
