// Print the ten slowest cases of a Playwright JSON report: seconds and title only (#3056).
// scripts/e2e.sh shows these lines in the log of a passing story too.
const fs = require("node:fs");

const cases = [];
const walk = (suite) => {
  for (const spec of suite.specs ?? []) {
    const ms = spec.tests.flatMap((t) => t.results).reduce((sum, r) => sum + r.duration, 0);
    cases.push([ms, `${spec.file} › ${spec.title}`]);
  }
  (suite.suites ?? []).forEach(walk);
};
JSON.parse(fs.readFileSync(process.argv[2], "utf8")).suites.forEach(walk);
for (const [ms, title] of cases.sort((a, b) => b[0] - a[0]).slice(0, 10)) {
  console.log(`slowest: ${(ms / 1000).toFixed(1)} s ${title.replace(/\s+/g, " ")}`);
}
