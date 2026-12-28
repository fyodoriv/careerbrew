---
name: careerbrew-profession-switch
description: Answers "is it realistic for me to switch from profession A to profession B?" with public postings, posted pay and O*NET data against the owner's private education, pay floor, hours and past results. It names 2 to 5 meanings of the target job, checks a sample behind each count, and gives one likelihood range per meaning, the gaps, a first step and a line for when to change course. Use when the owner says "can I become a <job>", "is a switch to <job> realistic", "should I change profession", "what would it take to be a <job>", or "research a career change". Don't use to plan a search for a role that is already chosen (use careerbrew-switch-strategy), to scan or rate postings (use careerbrew-job-hunt), or on a corporate-role machine.
---

# Is this profession switch realistic?

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

This step comes before `careerbrew-switch-strategy`: first decide if the target is realistic, then plan the search.

## Steps

1. **Ask four things in one round**: the job now, the target job, the country, and remote, hybrid, office or any.
2. **Name 2 to 5 meanings of the target job.** One job name often covers different work ("AI engineer" can mean building products on models, training models, or research). First collect the title words from real postings. Propose them with the titles that employers write and an O*NET code, and let the owner change them.
3. **Save the private side.** Ask only for what is missing: `careerbrew jobs profession set --set education=bachelor --set current_base=<n> --set pay_floor=<n> --set currency=CAD`. Education is one of none, diploma, bachelor, master, phd. An empty value (`--set pay_floor=`) removes one. The values stay in `<data root>/jobs/profession.yaml`.
4. **Read the public sources.** Run `careerbrew jobs profession check --from "<job>" --to "<job>" --country CA --place remote --meaning "<name>=<title one>,<title two>@<O*NET code>"` (one `--meaning` per meaning). It takes about a minute. If it says career-ops is not installed, run `careerbrew ops install` first.
   - `--from`, `--to` and `--meaning` go to public sites. Write profession names only: never an employer, a person, a pay number or a private word.
5. **Check every sample.** `careerbrew jobs profession label` lists the rules. For each one run `careerbrew jobs profession label --rule <rule>`, open the posting when the row is not clear, then save one letter per row in order: `--labels rrwr-` (r right, w wrong, - not read).
   - Mark a row right only when the words in the posting support it. An agent's guess is not a label.
   - Education: read the heading above the degree. A degree under "Preferred" or "Nice to have" is not a requirement, so a row that says it is needed is wrong.
   - Who can apply: read that sentence in the posting, not only the label. A job labeled Canada can say "open to candidates residing in the US". The report lists the ones it finds as "ask first" with the sentence. The low end of the count leaves them out and the high end counts them. Check the `ask-first` sample too: mark a row wrong when the sentence does not close the job to the owner (a pay, notice or customer sentence), and it counts as open. Mark any other conflict wrong in the openings sample, and tell the owner to ask first.
   - Openings: a title search misses jobs with a plain title (such as Staff Software Engineer) whose duties are the target work. Search the boards for two or three duties of the meaning too. List those jobs apart from the count: they can be the best fits.
   - A count stays "not checked", with no likelihood, until its sample is complete.
   - 4 or 5 wrong of 30: say so next to the count. 6 or more wrong of 30: fix the titles of the meaning and check again. careerbrew withholds the count at 6 wrong rows. If it is still 6 or more, do not use that count.
6. **Give the answer.** Open the report page and say, for each meaning: the verdict in the report, its inputs, how many postings your education is enough for, pay against pay now (base and total apart), the gaps, the first step, and the number of silent applications after which to change course. Then read out what was not read or not checked.
   - When the verdict explains why the chance is uncertain, use that sentence and leave the range in the inputs table.
   - A middle pay with "without <company>" next to it rests on that one employer. Say both numbers.
   - Before you say that a job fits, read its hard must-haves (years with a language, a second required language). A right title and enough education do not make a fit.
7. **Hand over.** When the owner picks a meaning, go to `careerbrew-switch-strategy` with it.

Rules:
- Never state a likelihood without its inputs, and never add a condition that the inputs do not hold.
- "No opening found" is a limit of the sources. Never call it a 0% chance.
- A job that needs a licence (nurse, electrician, teacher, lawyer): the report does not check licences. Find the regulator for that country and give its link.
- Never apply to a job or message anyone.
- The report is private. Do not copy its numbers into a repo, an issue or a public page.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-profession-switch/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
