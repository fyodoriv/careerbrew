import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { StudyPlan, TargetProblem } from "./search";

afterEach(cleanup);

test("invalid saved weeks show their problems before the empty state", () => {
  const today = "2026-11-20";
  const plan = {
    date: today, days_old: 0, file: "synthetic-file", rule: "", ranked: [], ask: [], excluded: [],
    counts: { yes: 0, no: 0, region: 0, ask: 0 }, weeks: [], this_week: null, starts: null,
    phases: [], measures: [], before_start: "", problems: [],
  };
  const problem = "weeks[0]: week or date is missing or wrong";
  const page = render(<StudyPlan s={{ ...plan, plan_problems: [problem] }} today={today} />);
  expect(page.container).toHaveTextContent(problem);
  expect(page.container).toHaveTextContent("careerbrew-switch-strategy");
  expect(page.container).toHaveTextContent("synthetic-file");
  const borrowed = "the plan comes from job-switch-2026-12-02.json: copy that plan into this file";
  page.rerender(<StudyPlan s={{ ...plan, plan_problems: [borrowed] }} today={today} />);
  expect(page.container).toHaveTextContent(`${plan.file}: ${borrowed}`);
  expect(page.container).not.toHaveTextContent("No study plan yet");
  page.rerender(<StudyPlan s={plan} today={today} />);
  expect(page.container).toHaveTextContent("No study plan yet");
});

const line = (problem: string) => render(<TargetProblem problem={problem} />).container.textContent;

test("a target problem names the file to fix", () => {
  expect(line("loop_weeks must be a number of weeks from 1 to 12")).toBe(
    "jobs/target.yaml: loop_weeks must be a number of weeks from 1 to 12. Fix it with careerbrew data edit jobs/target.yaml.",
  );
  cleanup();
  expect(line("goals.yaml holds a second byte-order mark, so it is not read: delete the mark")).toBe(
    "goals.yaml holds a second byte-order mark, so it is not read: delete the mark. Fix it with careerbrew data edit goals.yaml.",
  );
});
