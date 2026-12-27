import type { ProfessionSwitch } from "../src/api";

// US-131: a synthetic profession report, before and after its last sample is marked. No real company, pay or person.
// The numbers themselves are computed and tested in crates/cbcli/tests/rows_2088_profession.rs.
const row = (n: number, claim: string, label: string) => ({ id: `row-${n}`, company: `Sample Co ${n}`, title: "AI Engineer", url: `https://jobs.example.com/${n}`, label, claim });

export function profession(checked: boolean): ProfessionSwitch {
  const label = checked ? "right" : "";
  return {
    report: {
      id: "synthetic-0a1b2c3d", at: checked ? "second" : "first",
      question: { from: "Software developer", to: "AI engineer", country: "CA", place: "remote", meanings: ["Product AI engineer=ai engineer,applied ai engineer@15-2051.00"] },
      verdicts: [{
        name: "Product AI engineer",
        text: checked
          ? "Estimate: 4% to 31% chance of at least one offer as Product AI engineer (Canada, remote; within 26 weeks; counting only jobs that accept the education you have now)."
          : "Product AI engineer: not checked. Label the samples first: openings:product-ai-engineer.",
        first_step: "Build one small project with Python and Docker, then show it in each application.", stop_after: 58,
        state: checked ? "estimate" : "not checked", estimate: checked ? "4% to 31%" : null,
      }],
      tables: [
        { title: "Posted yearly pay against yours", headers: ["Meaning", "Kind", "Currency", "Middle", "Change"], rows: [["Product AI engineer", "base", "CAD", "170,000 (without Sample Co 2: 158,000, -7.1%)", "+6.3%"], ["Product AI engineer", "total", "CAD", "-", "-"]], empty: "Nothing here." },
        { title: "Not read or not checked", headers: ["What"], rows: [["1 of 6 job sources could not be read: Broken Board."], ["A licence or registration that the job needs is not checked. Look at the regulator for this country."]], empty: "Nothing here." },
        { title: "Sources and their terms", headers: ["Source", "Terms"], rows: [[["O*NET 31.1", "https://www.onetcenter.org/license_db.html"], "CC BY 4.0"]], empty: "Nothing here." },
      ],
      samples: [
        { rule: "openings:product-ai-engineer", status: checked ? "checked" : "not checked", right: checked ? 2 : 0, labelled: checked ? 2 : 0, rows: [row(1, "an opening for product-ai-engineer here, remote | Toronto, Canada", label), row(2, "an opening for product-ai-engineer here, remote | Remote, Canada", label)] },
        { rule: "education", status: "checked", right: 1, labelled: 1, rows: [row(1, "needs: bachelor | \"Bachelor's degree\"", "right")] },
      ],
    },
    me: { education: "bachelor", pay_floor: 150000, current_base: 160000, currency: "CAD" },
    countries: [["CA", "Canada"], ["US", "United States"]], places: ["remote", "hybrid", "office", "any"], levels: ["none", "diploma", "bachelor", "master", "phd"],
  };
}
