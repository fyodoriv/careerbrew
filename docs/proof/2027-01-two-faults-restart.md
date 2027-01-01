# Restart and repair fault pairs (#3509)

Hypothesis: combined faults can hide a refusal or allow an unverified launch.
Measurement: count broken rows across the 120 pairs below and check `careerbrew work measure --step 6 --json` after rollout.
Success: 0 broken rows and 0 excess starts over 14 days.
Pivot: group 5 or more failures with the same cause into one repair.
Anchor: #3164 and the 2026 watcher limits in workday restart and fixer.

74 of 120 pairs failed before and 0 after. The watcher reached its next check in every run.
I ran the native watcher and claim list on fc3abcedae0d and the change in #3509.
The original 62 failures were 58 rows with ! plus four quota* rows that wrote a refusal despite a storage fault.
Following the data root removes five starts and one quota* from that count. Silent locks remove 12 failures.
Counting 30 false denials on unreadable journals gives 74 failures, including 71 marked ! and three quota*.
Each row has two independent runs, one eligible restart and one due repair.
The test name is the case suffix in the local replay, prefixed by `restarts-` or `fixers-`.
The replay uses encrypted synthetic records, isolated command doubles and one returned issue.
A deliberately incomplete day plan records whether the watcher reaches its next check.
Both runs gave the same outcome unless separated by a slash (restart first).
A start means one launch request. Every other result means zero. ! marks a failure.
An asterisk means the journal changed despite a storage fault.
Read means unreadable, link means linked path, mode means read-only. Unreadable histories now say unknown and direct people to check Orca.
Held means the durable attempt remained unknown. Wait means the list kept the prior reason.
Disk means a full volume. Before, the list still showed an old reason.
Quota means unreadable usage. Issue means an invalid issue reply.
The first refusal can prevent a later fault from taking effect. No pair was excluded.

Single controls, before → after, on both paths
- Damage appended x after padding. Start → read. After a kill neither sealed attempt had padding, so x made both unreadable even on main.
- A linked data folder is followed as before. A linked work folder gave start → link.
- Unreadable gave read! → read. File link gave read! → link. Read-only gave start → mode. Together the mode was 000.
- Full injected ENOSPC at journal rename. Bytes stayed intact. The list saw zero free blocks through a stand-in.
- Kill exited immediately after committing the attempt. The next turn kept it held both times.
- Midnight, the fall clock change and New Year each gave one start both times.
- Clock probes read the list before advancing the clock. Linked roots ignore the test clock, so the replay supplied process wall time for those runs.
- The watcher skips a busy journal and retries next turn. The list does not show the lock. Two watchers requested one launch.
- Slow delayed the issue reply 400 ms and allowed one launch. Empty usage gave quota both times.
- Wrong supplied a blank label. Start → issue. An undamaged control started once.
- In a separate two-claim replay, one silent launch left the first attempt pending and the second waiting.
- A temporary folder error after launch gave two starts on the prior draft and one now. A read-only restart file allowed a due repair.

| Pair | Before | After | Test |
|---|---|---|---|
| damage file | `read!` | `link` | `damage-file` |
| damage folder | `start!*` | `link` | `damage-folder` |
| damage root | `start!*` | `read` | `damage-root` |
| damage unreadable | `read!` | `read` | `damage-unreadable` |
| damage readonly | `start!*` | `read` | `damage-readonly` |
| damage full | `disk!` | `read` | `damage-full` |
| damage kill | `read!` | `read` | `damage-kill` |
| damage midnight | `start!*` | `read` | `damage-midnight` |
| damage DST | `start!*` | `read` | `damage-DST` |
| damage year | `start!*` | `read` | `damage-year` |
| damage lock | `wait` | `read` | `damage-lock` |
| damage twins | `start!*` | `read` | `damage-twins` |
| damage slow | `start!*` | `read` | `damage-slow` |
| damage empty | `quota*` | `read` | `damage-empty` |
| damage wrong | `start!*` | `read` | `damage-wrong` |
| file folder | `read!` | `link` | `file-folder` |
| file root | `read!` | `link` | `file-root` |
| file unreadable | `read!` | `link` | `file-unreadable` |
| file readonly | `read!` | `link` | `file-readonly` |
| file full | `read!` | `link` | `file-full` |
| file kill | `read!` | `link` | `file-kill` |
| file midnight | `read!` | `link` | `file-midnight` |
| file DST | `read!` | `link` | `file-DST` |
| file year | `read!` | `link` | `file-year` |
| file lock | `read!` | `link` | `file-lock` |
| file twins | `read!` | `link` | `file-twins` |
| file slow | `read!` | `link` | `file-slow` |
| file empty | `read!` | `link` | `file-empty` |
| file wrong | `read!` | `link` | `file-wrong` |
| folder root | `start!*` | `link` | `folder-root` |
| folder unreadable | `read!` | `link` | `folder-unreadable` |
| folder readonly | `start!*` | `link` | `folder-readonly` |
| folder full | `disk!` | `link` | `folder-full` |
| folder kill | `held` | `link` | `folder-kill` |
| folder midnight | `start!*` | `link` | `folder-midnight` |
| folder DST | `start!*` | `link` | `folder-DST` |
| folder year | `start!*` | `link` | `folder-year` |
| folder lock | `wait` | `link` | `folder-lock` |
| folder twins | `start!*` | `link` | `folder-twins` |
| folder slow | `start!*` | `link` | `folder-slow` |
| folder empty | `quota*` | `link` | `folder-empty` |
| folder wrong | `start!*` | `link` | `folder-wrong` |
| root unreadable | `read!` | `read` | `root-unreadable` |
| root readonly | `start!*` | `mode` | `root-readonly` |
| root full | `disk!` | `disk` | `root-full` |
| root kill | `held` | `held` | `root-kill` |
| root midnight | `start` | `start` | `root-midnight` |
| root DST | `start` | `start` | `root-DST` |
| root year | `start` | `start` | `root-year` |
| root lock | `wait` | `wait` | `root-lock` |
| root twins | `start` | `start` | `root-twins` |
| root slow | `start` | `start` | `root-slow` |
| root empty | `quota` | `quota` | `root-empty` |
| root wrong | `start!` | `issue` | `root-wrong` |
| unreadable readonly | `read!` | `read` | `unreadable-readonly` |
| unreadable full | `read!` | `read` | `unreadable-full` |
| unreadable kill | `read!` | `read` | `unreadable-kill` |
| unreadable midnight | `read!` | `read` | `unreadable-midnight` |
| unreadable DST | `read!` | `read` | `unreadable-DST` |
| unreadable year | `read!` | `read` | `unreadable-year` |
| unreadable lock | `read!` | `read` | `unreadable-lock` |
| unreadable twins | `read!` | `read` | `unreadable-twins` |
| unreadable slow | `read!` | `read` | `unreadable-slow` |
| unreadable empty | `read!` | `read` | `unreadable-empty` |
| unreadable wrong | `read!` | `read` | `unreadable-wrong` |
| readonly full | `disk!` | `mode` | `readonly-full` |
| readonly kill | `held` | `held` | `readonly-kill` |
| readonly midnight | `start!*` | `mode` | `readonly-midnight` |
| readonly DST | `start!*` | `mode` | `readonly-DST` |
| readonly year | `start!*` | `mode` | `readonly-year` |
| readonly lock | `wait` | `mode` | `readonly-lock` |
| readonly twins | `start!*` | `mode` | `readonly-twins` |
| readonly slow | `start!*` | `mode` | `readonly-slow` |
| readonly empty | `quota*` | `mode` | `readonly-empty` |
| readonly wrong | `start!*` | `mode` | `readonly-wrong` |
| full kill | `held` | `held` | `full-kill` |
| full midnight | `disk!` | `disk` | `full-midnight` |
| full DST | `disk!` | `disk` | `full-DST` |
| full year | `disk!` | `disk` | `full-year` |
| full lock | `wait` | `disk` | `full-lock` |
| full twins | `disk!` | `disk` | `full-twins` |
| full slow | `disk!` | `disk` | `full-slow` |
| full empty | `disk!` | `disk` | `full-empty` |
| full wrong | `disk!` | `disk` | `full-wrong` |
| kill midnight | `held` | `held` | `kill-midnight` |
| kill DST | `held` | `held` | `kill-DST` |
| kill year | `held` | `held` | `kill-year` |
| kill lock | `held` | `held` | `kill-lock` |
| kill twins | `held` | `held` | `kill-twins` |
| kill slow | `held` | `held` | `kill-slow` |
| kill empty | `held` | `held` | `kill-empty` |
| kill wrong | `held` | `held` | `kill-wrong` |
| midnight DST | `start` | `start` | `midnight-DST` |
| midnight year | `start` | `start` | `midnight-year` |
| midnight lock | `wait` | `wait` | `midnight-lock` |
| midnight twins | `start` | `start` | `midnight-twins` |
| midnight slow | `start` | `start` | `midnight-slow` |
| midnight empty | `quota` | `quota` | `midnight-empty` |
| midnight wrong | `start!` | `issue` | `midnight-wrong` |
| DST year | `start` | `start` | `DST-year` |
| DST lock | `wait` | `wait` | `DST-lock` |
| DST twins | `start` | `start` | `DST-twins` |
| DST slow | `start` | `start` | `DST-slow` |
| DST empty | `quota` | `quota` | `DST-empty` |
| DST wrong | `start!` | `issue` | `DST-wrong` |
| year lock | `wait` | `wait` | `year-lock` |
| year twins | `start` | `start` | `year-twins` |
| year slow | `start` | `start` | `year-slow` |
| year empty | `quota` | `quota` | `year-empty` |
| year wrong | `start!` | `issue` | `year-wrong` |
| lock twins | `wait` | `wait` | `lock-twins` |
| lock slow | `wait` | `wait` | `lock-slow` |
| lock empty | `wait` | `wait` | `lock-empty` |
| lock wrong | `wait` | `wait` | `lock-wrong` |
| twins slow | `start` | `start` | `twins-slow` |
| twins empty | `quota` | `quota` | `twins-empty` |
| twins wrong | `start!` | `issue` | `twins-wrong` |
| slow empty | `quota` | `quota` | `slow-empty` |
| slow wrong | `start!` | `issue` | `slow-wrong` |
| empty wrong | `quota` | `issue` | `empty-wrong` |
