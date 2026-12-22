import { expect, open, patch, region, shot, test } from "./helpers";

// US-133: the growth block on Goals: the offer on a corporate machine with no grow goal, and the report with one.
// Synthetic data only.
const BLOCK = "Growing into AI engineering";
const REPORT = {
  goal: { title: "Grow into AI engineering", minutes_per_day: 30 },
  share: { now: 12, now_why: null, open: 33, open_why: null, target: 20 },
  tasks: [{ id: "t003", title: "Add vector search to the docs", area: "retrieval" }],
  areas: [
    { id: "retrieval", title: "Retrieval and search", lesson: true, solved: 2, exercises: 4, done_tasks: 1 },
    { id: "evals", title: "Evaluation", lesson: false, solved: 0, exercises: 4, done_tasks: 0 },
  ],
  moves: [{ area: "evals", move: "Write a script that checks the answers of our AI feature", benefit: "The team sees a worse answer before users do.", first_step: "Collect ten real questions." }],
};

test("US-133: a corporate machine is offered the growth goal", async ({ page }) => {
  await patch(page, "**/api/overview", (o) => ({ ...o, role: "corporate" }));
  await patch(page, "**/api/growth", () => ({ goal: null, suggest: "" }));
  await open(page, "goals");
  await shot(region(page, BLOCK), "offer");
});

test("US-133: the growth report with a goal", async ({ page }) => {
  await patch(page, "**/api/growth", () => REPORT);
  await open(page, "goals");
  const block = region(page, BLOCK);
  await expect(block).toContainText("12% AI work");
  await shot(block, "report");
});
