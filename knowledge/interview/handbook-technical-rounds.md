# Rehearse a technical interview

## Diagnose the first missed step

Solve one unfamiliar problem under the conditions of the upcoming round. Record where progress first stopped. Recognizing a pattern, implementing it and explaining its cost are different skills. Repeating the whole problem can hide which skill needs work.

**Try it.** If your examples were right but the loop skipped its final item, trace a two-item input. Practise the boundary on a different problem tomorrow. Pass when you can predict each iteration before you run it.

[Handbook source](https://www.techinterviewhandbook.org/coding-interview-prep/)

## Choose a language with a short trial

Check which languages the round allows. In two familiar choices, group a list of words by length, keep their original order inside each group and test empty input. Time the complete explanation and implementation, including corrections.

**Try it.** Which version could you debug and explain without looking up a library call? A faster first draft loses its advantage if you cannot describe the cost of the operations you chose.

[Handbook source](https://www.techinterviewhandbook.org/programming-languages-for-coding-interviews/)

## Budget a week of practice

Set aside three blocks you can actually keep. In the first, trace an example and solve one problem on the same pattern. In the second, retrieve the idea from memory and try an unfamiliar variation. Use the third for a timed mixed problem and a review.

**Try it.** For a week on binary search, schedule one boundary trace, one first-match search and one mixed mock. Choose next week's first block from the mistake you can reproduce.

[Handbook source](https://www.techinterviewhandbook.org/coding-interview-study-plan/)

## Run a coding round from clarification to check

Before the round, check how you will write and run code. At the start, ask about input shape and expected output. Walk through one example, agree on the approach, implement it, then reserve time to trace a boundary case.

**Try it.** Try an input containing two equal maximum values. Does the caller want the first index, the last index or both? Decide that before writing a comparison. At the end, check the result against that agreement.

[Handbook source](https://www.techinterviewhandbook.org/coding-interview-cheatsheet/)

## Turn repeated work into a lookup

Start with a method you can verify. For a pair whose values add to a target, enumerate earlier values for every new value. Circle the repeated question. You keep asking whether a specific earlier value exists, so store earlier values in a set.

**Try it.** Try target 8 with a single 4, then with two 4s. Checking for the complement before inserting the current value prevents using one position twice. Explain the extra space and the expected change from quadratic to linear time.

[Handbook source](https://www.techinterviewhandbook.org/coding-interview-techniques/)

## Rehearse with an observer

Agree on a prompt, a time limit and one behavior to watch. Ask the observer to record what they heard or saw and to save coaching until the end. Have the candidate replay the difficult moment before reading the notes.

**Try it.** Replace “communicate more” with an observable cue such as “state the loop invariant before the first line of code.” In the next mock, have the observer mark when that happens.

[Handbook source](https://www.techinterviewhandbook.org/mock-interviews/)

## Translate a confirmed format into a rehearsal

For each target, check the sourced loop and confirm the format for this role with the recruiter. Two teams can use different rounds under the same job title. Record the time, allowed tools, expected deliverable and what the interviewer assesses.

**Try it.** Compare a take-home task with a live pairing session. Practise handing off runnable work and assumptions for the first. For the second, rehearse asking a clarifying question and narrating a trade-off. Leave unconfirmed rounds open.

[Handbook source](https://www.techinterviewhandbook.org/interview-formats-top-companies/)

## Prepare for three front-end formats

A language exercise tests reasoning about runtime behavior. A UI implementation round tests whether an interaction works. A discussion round asks why you chose a particular design. Practise the same small feature in all three forms.

**Try it.** For autocomplete, predict what happens if a slow response arrives last. Sketch how to ignore stale results. Then describe keyboard selection, an empty result and a loading state. Ask which of those the interviewer wants implemented first.

[Handbook source](https://www.techinterviewhandbook.org/blog/a-glimpse-into-front-end-interviews/)

## Draw the client and the service for the same feature

Start with one user action and a measurable goal. On the client, trace the view state, requests, rendering and failure recovery. On the service, trace the API contract, storage, load and consistency. Agree where the client and service share responsibility.

**Try it.** For a saved list, suppose a user removes an item while offline. Draw what the interface shows, how the queued change reaches storage and how a rejected write changes the view. Explain one trade-off on each side.

[Handbook source](https://www.techinterviewhandbook.org/blog/front-end-vs-back-end-system-design-interviews/)

## Steer a round by making choices visible

When a prompt permits several interpretations, give a tiny input on which they disagree. Ask the interviewer to choose an output. Deliver a simple working version, then offer a specific next improvement and its cost.

**Try it.** For a rule that groups intervals, ask whether [1,2] and [2,3] merge. Once the rule is clear, show a table of boundary examples. Ask whether the next minute is better spent testing those examples or improving runtime.

[Handbook source](https://www.techinterviewhandbook.org/blog/take-control-over-your-coding-interview/)
