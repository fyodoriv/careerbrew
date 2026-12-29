// The four comfort budget cases run in US-76 only, on its fuller data (#3056). This file holds what US-72
// leaves out and what US-76 runs, and checks that each case of the browser suite still runs in one of them:
//   node suite-cover.cjs us72-leaves-out | us76-runs | check   (run in web/)
const { execFileSync } = require("node:child_process");

const TITLE = "all pages meet the comfort budget (";
const LEAVES_OUT = "comfort\\.spec\\.ts all pages meet the comfort budget \\((phone-light|phone-dark|desktop-light|desktop-dark)\\)$";
const US76_FILES = ["e2e/app.spec.ts", "e2e/comfort.spec.ts"];
const US76_RUNS = "Practice: recall|Goals: only the owner|goal approval in the UI|comfort budget|Menu opens the views|tap budget|do not cover each other|sidebar shows every link";

// The cases that `playwright test <args> --list` finds, by id.
function list(args) {
  const env = { ...process.env };
  delete env.CAREERBREW_HOME;
  delete env.CAREERBREW_PUBLIC_CARDS;
  delete env.PLAYWRIGHT_JSON_OUTPUT_FILE;
  const out = execFileSync("npx", ["playwright", "test", ...args, "--list", "--reporter=json"], { env, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  const cases = new Map();
  const walk = (suite) => {
    for (const spec of suite.specs ?? []) cases.set(spec.id, { file: spec.file, title: spec.title });
    (suite.suites ?? []).forEach(walk);
  };
  JSON.parse(out).suites.forEach(walk);
  return cases;
}

// What is wrong when US-72 leaves out `leftOut`; an empty list means that each case runs in one story.
function problems(all, us76, leftOut) {
  const us72 = new Set([1, 2].flatMap((n) => [...list([`--shard=${n}/2`, "--grep-invert", leftOut]).keys()]));
  const four = [...us76].filter(([, c]) => c.file === "comfort.spec.ts" && c.title.startsWith(TITLE)).map(([id]) => id);
  const found = [];
  if (four.length !== 4) found.push(`US-76 runs ${four.length} comfort budget cases, not 4`);
  for (const [id, c] of all) if (!us72.has(id) && !four.includes(id)) found.push(`in neither story: ${c.file} › ${c.title}`);
  if (us72.size !== all.size - 4) found.push(`US-72 runs ${us72.size} of ${all.size} cases, so it does not leave out exactly 4`);
  return { found, us72: us72.size };
}

function check() {
  const all = list([]);
  const us76 = list([...US76_FILES, "-g", US76_RUNS]);
  const real = problems(all, us76, LEAVES_OUT);
  if (real.found.length) throw new Error(real.found.join("\n"));
  // The proof that the check can fail: with a fifth case left out, it must name that case.
  const fifth = "a desktop sidebar shows every link without a scroll";
  const red = problems(all, us76, `${LEAVES_OUT}|${fifth}$`);
  if (!red.found.includes(`in neither story: comfort.spec.ts › ${fifth}`)) throw new Error("the check did not fail for a fifth left-out case");
  console.log(`suite cover: ${all.size} cases = ${real.us72} in US-72 + 4 in US-76; a fifth left-out case fails: ${red.found[0]}`);
}

const command = process.argv[2];
if (command === "us72-leaves-out") process.stdout.write(LEAVES_OUT);
else if (command === "us76-runs") process.stdout.write(US76_RUNS);
else if (command === "check") check();
else {
  console.error("use: node suite-cover.cjs us72-leaves-out | us76-runs | check");
  process.exit(2);
}
