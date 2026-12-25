import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { TargetProblem } from "./search";

afterEach(cleanup);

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
