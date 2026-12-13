import { TODAY, expect, open, region, shot, test } from "./helpers";

const REVIEW = new Date(Date.parse(`${TODAY}T00:00:00Z`) + 3 * 86_400_000).toISOString().slice(0, 10);  // the engine's next review, 3 days on

// US-57: hear the question, answer by voice or by typing, check the proposed grade, and record it.
test("US-57: a practice question, its proposed grade, and the recorded grade", async ({ page }) => {
  const proposal = {
    transcript: "I would ask whether the array can be empty, then use two pointers from both ends.", source: "typed", item: "arrays-two-pointers-1",
    met: ["clarify", "approach", "complexity"], missed: ["correct", "test"], recorded: false,
    feedback: ["Practice: Final code is correct on normal and edge cases", "Practice: Walked through at least one test case by hand"],
  };
  const recorded = {
    row: { met: ["clarify", "approach", "complexity"], missed: ["correct", "test"], score: 0.6, rating: "hard" },
    // the engine's own shape (tutor/engine.py feedback): the score line, then one "Practice:" line per missed criterion
    feedback: [`Score 60% -> hard; next review ${REVIEW}.`, "Practice: Final code is correct on normal and edge cases", "Practice: Walked through at least one test case by hand"],
  };
  // one URL, two answers: the proposal, then (with confirm: true) the recorded attempt (#770)
  await page.route("**/api/drill/voice", (route) => {
    if (route.request().method() !== "POST") return route.fallback();
    return route.fulfill({ json: (route.request().postDataJSON() as { confirm?: boolean }).confirm ? recorded : proposal });
  });
  await open(page, "interviews");
  const voice = region(page, "Practice by voice");
  await shot(voice, "question");
  await voice.getByLabel("Typed answer").fill("I would ask whether the array can be empty, then use two pointers from both ends.");
  await voice.getByRole("button", { name: "Grade typed answer" }).click();
  await expect(voice.getByText(/^Proposed: /)).toBeVisible();
  await shot(voice, "proposed");
  await voice.getByRole("button", { name: "Record grade" }).click();
  await expect(voice.getByText(/^Met: /)).toBeVisible();
  await shot(voice, "graded");
});
