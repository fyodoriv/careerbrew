# Plan: measured answer quality, to June 2027

The order of work is in [the vision](VISION.md#order-of-work): every blocking floor row first, then this track.
Reason: people can only trust AI output that is measured.

## Three milestones

| By | Number | What a visitor can see or run |
|---|---|---|
| 31 January 2027 | Judge agreement on 30 held-out answers: at least 85% | The frozen list `evals/frozen.yaml`, `evals/run.sh grade` and `evals/run.sh report` |
| 31 March 2027 | Held-out pass rate of the skills up 10 points after fixes made on the tune half | The same report before and after, with the changed skills |
| 30 June 2027 | At least 80% of answers over the AI course guides name the right source | A question command that prints the source lines, and its test set |

A result is published only after the owner says yes.
Until then each report stays in a local file.

## Owner time

About 4 hours, in January 2027: write what makes an answer wrong (30 minutes), label 60 answers (3 hours), read the disagreements (30 minutes).
Agents never write a person's labels.
Labelling is the owner's time, not agent work, so it does not wait for the floor.

## Rules of the track

- Tune the judge and the skills on the tune half only. The held-out half gives the published number.
- A judge that no person has checked is not proof.
- For the sources step, the right source comes from the lines that the course already cites. Stop it if fewer than 50% are right after one round of fixes.

## What stops

Work that serves neither the floor nor the track waits:

- new extras for the job-board reader, the profession report and the practice page;
- agent judge rounds used as proof of quality;
- tidy-up work that no user and no check needs.

The non-goals, privacy rules, kill criteria and income bets do not change.

## Open tasks, sorted on 22 December 2026

Unclaimed tasks from P0 to P2. Claimed tasks are not sorted or changed.

- **Floor** (the move off Python, data safety, green checks, daily use): #328, #330, #331, #332, #336, #345, #346, #347, #671, #699, #776, #1111, #1117, #1120, #1125, #1129, #1131, #1190, #1197, #1200, #1205, #1209, #1214, #1223, #1236, #1266, #1317, #1353, #1356, #1357, #1382, #1416, #1426, #1435, #1437, #1439, #1442, #1444, #1445, #1446, #1448, #1449, #1453, #1454, #1457, #1467, #1469, #1471, #1472, #1474, #1481, #1482, #1484, #1491, #1495, #1500, #1515, #1516, #1517, #1518, #1521, #1530, #1535, #1544, #1562, #1568, #1577, #1584, #1587, #1590, #1595.
- **Answer quality track**: #341, #1461.
- **Neither, moved to P3**: #310, #414, #539, #1221, #1225, #1229, #1267, #1289, #1292, #1293, #1309, #1497.
- **Neither, priority not changed**: #343, #1184.
- **Left as they are** (they wait on the owner or another session): #279, #280, #281, #282, #283, #307, #308, #319, #320, #321, #322, #339, #340, #342, #1331.
