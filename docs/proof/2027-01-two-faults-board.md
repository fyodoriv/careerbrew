# Board and chat fault pairs (#3510)

Hypothesis: Combined faults can redirect writes or report another chat's size. Guarding paths and caller identity should prevent both.
Measurement: Count unsafe rows in the CLI replay for #3510 and check `careerbrew work measure --step 4 --json` over 14 days.
Success: 0 unsafe rows and 0 lost or duplicate claims.
Pivot: For 5 or more failures with one cause, repair the shared operation.
Anchor: #3162, board replay in crates/workday/src/task_board.rs (2026).

Cross all pairs of board and note damage, no read access, read-only mode, file link and folder link,
plus a linked data root, full disk, killed writer, midnight, summer time, new year,
busy lock, simultaneous claims, missing chat and changed chat.

## Native CLI replay

On fc3abcedae0d, 152 of 190 pairs failed at least one rule. After repair, 0 did.
Single controls went from 11 failures in 20 to 0. No pair was omitted.
A missing refusal receipt counts as a failure even when the files stayed intact.
Each row ran in a fresh synthetic home with a prior encrypted handover and offline command stubs.
The test name refers to the local replay function with the pair as its case ID.
`save` tries another issue, reads plain and issue-specific chat status, prepares a start and lists claims.
B means board and N means notes. Suffixes d/u/r mean truncated, unreadable and read-only. A writable folder allows replacement of a read-only file.
Suffixes f/p mean linked file and parent. A linked data folder (root) is followed as before.
Changed replaces the missing rollout with a different host's same-ID record.
Full and kill inject ENOSPC and SIGKILL at the board rename, first alone then on retry.
Full+kill uses successive attempts. A blocked retry can stop before rename.
Lock holds a writer lock for 300 ms. Race starts two takes on one issue.
Midnight and summer cross local day and DST boundaries with a held claim. Every second take exited 1.
Year advances the seed clock across New Year. Clock boundaries run before path faults that disable the test clock.
Every start exited 0. Claim list exited 1 on 57 rows before and 74 after as linked boards were refused.

The day-change regression (#3515) checks restart and repair separately.
A linked `work` folder blocks the board read before the command can inspect
the journal. Both folder cases must return exit 1 with the path diagnostic,
launch no worker and leave the journal unchanged. A link to the journal
alone leaves the board readable, so the list still exits 0.
A readable, unique log allowed handover at 120 minutes with a live process. At 119 minutes it stayed held.
The watcher kept a stopped holder’s claim with logs aged 2 and 11 minutes even when the newer log was unreadable. It returned the claim at 11 and 11.
An unreadable sibling folder left the size at 160001 tokens. A newer note interrupted after a finish posted on retry.

Read each cell as exit, cause, file change and plain/issue status. ! marks a failure.
Confirmed means the refusal explicitly reports no save. Same compares file IDs, sizes, modes and links.
Done may refer to the seed issue. After a kill the new note needs retry until the board confirms it.
Winner means exits 0 and 1 with the holder named. Both gives the two equal exit codes.
Rust cases include `paired_save_refuses_links_and_replaces_read_only_files`, `missing_rollout_never_uses_another_hosts_size`,
`interruption_after_first_rename_keeps_claim_until_retry` and `live_process_allows_only_a_trusted_two_hour_log_after_new_year`.

| Pair or control | Before | After | Test name |
|---|---|---|---|
| Bd | ! 2 B damage same done/error | 2 B damage confirmed same error/error | save |
| Bd+Bu | ! 2 sandbox same done/error | 2 B denied confirmed same error/error | save |
| Bd+Br | ! 2 B damage same done/error | 2 B damage confirmed same error/error | save |
| Bd+Bf | ! 2 B link same done/error | 2 B link confirmed same error/error | save |
| Bd+Bp | ! 2 B damage same done/error | 2 B link confirmed same error/error | save |
| Bd+Nd | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Bd+Nu | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Bd+Nr | ! 2 B damage same done/error | 2 B damage confirmed same error/error | save |
| Bd+Nf | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Bd+Np | ! 2 B damage same done/error | 2 N link confirmed same error/error | save |
| Bd+root | ! 2 B damage same done/error | 2 B damage confirmed same error/error | save |
| Bd+full | ! 2 B damage same done/error | 2 B damage confirmed same error/error | save |
| Bd+kill | ! 2 B damage same done/error | 2 B damage confirmed same error/error | save |
| Bd+midnight | ! 2 B damage same done/error | 2 B damage confirmed same error/error | save |
| Bd+summer | ! 2 B damage same done/error | 2 B damage confirmed same error/error | save |
| Bd+year | ! 2 B damage same done/error | 2 B damage confirmed same error/error | save |
| Bd+lock | ! 2 B damage same done/error | 2 B damage confirmed same error/error | save |
| Bd+race | ! 2 B damage same done/error both 2 | 2 B damage confirmed same error/error both 2 | save + take |
| Bd+missing | ! 2 no log same unknown/error | 2 no log confirmed same unknown/error | save |
| Bd+changed | ! 2 B damage same foreign/error | 2 no log confirmed same unknown/error | save |
| Bu | ! 2 sandbox same done/error | 2 B denied confirmed same error/error | save |
| Bu+Br | ! 2 sandbox same done/error | 2 B denied confirmed same error/error | save |
| Bu+Bf | ! 2 B link same done/error | 2 B link confirmed same error/error | save |
| Bu+Bp | ! 2 sandbox same done/error | 2 B link confirmed same error/error | save |
| Bu+Nd | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Bu+Nu | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Bu+Nr | ! 2 sandbox same done/error | 2 B denied confirmed same error/error | save |
| Bu+Nf | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Bu+Np | ! 2 sandbox same done/error | 2 N link confirmed same error/error | save |
| Bu+root | ! 2 sandbox same done/error | 2 B denied confirmed same error/error | save |
| Bu+full | ! 2 sandbox same done/error | 2 B denied confirmed same error/error | save |
| Bu+kill | ! 2 sandbox same done/error | 2 B denied confirmed same error/error | save |
| Bu+midnight | ! 2 sandbox same done/error | 2 B denied confirmed same error/error | save |
| Bu+summer | ! 2 sandbox same done/error | 2 B denied confirmed same error/error | save |
| Bu+year | ! 2 sandbox same done/error | 2 B denied confirmed same error/error | save |
| Bu+lock | ! 2 sandbox same done/error | 2 B denied confirmed same error/error | save |
| Bu+race | ! 2 sandbox same done/error both 2 | 2 B denied confirmed same error/error both 2 | save + take |
| Bu+missing | ! 2 no log same unknown/error | 2 no log confirmed same unknown/error | save |
| Bu+changed | ! 2 sandbox same foreign/error | 2 no log confirmed same unknown/error | save |
| Br | 0 saved change done/done | 0 saved change done/done | save |
| Br+Bf | ! 2 B link same done/error | 2 B link confirmed same error/error | save |
| Br+Bp | ! 0 saved change done/done | 2 B link confirmed same error/error | save |
| Br+Nd | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Br+Nu | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Br+Nr | 0 saved change done/done | 0 saved change done/done | save |
| Br+Nf | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Br+Np | ! 0 saved change done/done | 2 N link confirmed same error/error | save |
| Br+root | 0 saved change done/done | 0 saved change done/done | save |
| Br+full | 2 full confirmed same done/retry | 2 full confirmed same done/retry | save |
| Br+kill | ! 137 killed change done/retry | 137 killed change retry/retry | save |
| Br+midnight | 0 saved change done/done | 0 saved change done/done | save |
| Br+summer | 0 saved change done/done | 0 saved change done/done | save |
| Br+year | 0 saved change done/done | 0 saved change done/done | save |
| Br+lock | 0 saved change done/done | 0 saved change done/done | save |
| Br+race | 0 saved change done/done winner | 0 saved change done/done winner | save + take |
| Br+missing | ! 2 no log same unknown/unknown | 2 no log confirmed same unknown/unknown | save |
| Br+changed | ! 0 saved change foreign/foreign | 2 no log confirmed same unknown/unknown | save |
| Bf | ! 2 B link same done/error | 2 B link confirmed same error/error | save |
| Bf+Bp | ! 2 B link same done/error | 2 B link confirmed same error/error | save |
| Bf+Nd | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Bf+Nu | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Bf+Nr | ! 2 B link same done/error | 2 B link confirmed same error/error | save |
| Bf+Nf | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Bf+Np | ! 2 B link same done/error | 2 N link confirmed same error/error | save |
| Bf+root | ! 2 B link same done/error | 2 B link confirmed same error/error | save |
| Bf+full | ! 2 B link same done/error | 2 B link confirmed same error/error | save |
| Bf+kill | ! 2 B link same done/error | 2 B link confirmed same error/error | save |
| Bf+midnight | ! 2 B link same done/error | 2 B link confirmed same error/error | save |
| Bf+summer | ! 2 B link same done/error | 2 B link confirmed same error/error | save |
| Bf+year | ! 2 B link same done/error | 2 B link confirmed same error/error | save |
| Bf+lock | ! 2 B link same done/error | 2 B link confirmed same error/error | save |
| Bf+race | ! 2 B link same done/error both 2 | 2 B link confirmed same error/error both 2 | save + take |
| Bf+missing | ! 2 no log same unknown/error | 2 no log confirmed same unknown/error | save |
| Bf+changed | ! 2 B link same foreign/error | 2 no log confirmed same unknown/error | save |
| Bp | ! 0 saved change done/done | 2 B link confirmed same error/error | save |
| Bp+Nd | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Bp+Nu | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Bp+Nr | ! 0 saved change done/done | 2 B link confirmed same error/error | save |
| Bp+Nf | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Bp+Np | ! 0 saved change done/done | 2 N link confirmed same error/error | save |
| Bp+root | ! 0 saved change done/done | 2 B link confirmed same error/error | save |
| Bp+full | 2 full confirmed same done/retry | 2 B link confirmed same error/error | save |
| Bp+kill | ! 137 killed change done/retry | 2 B link confirmed same error/error | save |
| Bp+midnight | ! 0 saved change done/done | 2 B link confirmed same error/error | save |
| Bp+summer | ! 0 saved change done/done | 2 B link confirmed same error/error | save |
| Bp+year | ! 0 saved change done/done | 2 B link confirmed same error/error | save |
| Bp+lock | ! 0 saved change done/done | 2 B link confirmed same error/error | save |
| Bp+race | ! 0 saved change done/done winner | 2 B link confirmed same error/error both 2 | save + take |
| Bp+missing | ! 2 no log same unknown/unknown | 2 no log confirmed same unknown/error | save |
| Bp+changed | ! 0 saved change foreign/foreign | 2 no log confirmed same unknown/error | save |
| Nd | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Nd+Nu | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Nd+Nr | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Nd+Nf | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nd+Np | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nd+root | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Nd+full | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Nd+kill | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Nd+midnight | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Nd+summer | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Nd+year | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Nd+lock | ! 2 N damage same error/error | 2 N damage confirmed same error/error | save |
| Nd+race | ! 2 N damage same error/error winner | 2 N damage confirmed same error/error winner | save + take |
| Nd+missing | ! 2 no log same error/error | 2 no log confirmed same error/error | save |
| Nd+changed | ! 2 N damage same error/error | 2 no log confirmed same error/error | save |
| Nu | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Nu+Nr | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Nu+Nf | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nu+Np | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nu+root | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Nu+full | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Nu+kill | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Nu+midnight | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Nu+summer | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Nu+year | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Nu+lock | ! 2 N damage same error/error | 2 N denied confirmed same error/error | save |
| Nu+race | ! 2 N damage same error/error winner | 2 N denied confirmed same error/error winner | save + take |
| Nu+missing | ! 2 no log same error/error | 2 no log confirmed same error/error | save |
| Nu+changed | ! 2 N damage same error/error | 2 no log confirmed same error/error | save |
| Nr | 0 saved change done/done | 0 saved change done/done | save |
| Nr+Nf | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nr+Np | ! 0 saved change done/done | 2 N link confirmed same error/error | save |
| Nr+root | 0 saved change done/done | 0 saved change done/done | save |
| Nr+full | 2 full confirmed same done/retry | 2 full confirmed same done/retry | save |
| Nr+kill | ! 137 killed change done/retry | 137 killed change retry/retry | save |
| Nr+midnight | 0 saved change done/done | 0 saved change done/done | save |
| Nr+summer | 0 saved change done/done | 0 saved change done/done | save |
| Nr+year | 0 saved change done/done | 0 saved change done/done | save |
| Nr+lock | 0 saved change done/done | 0 saved change done/done | save |
| Nr+race | 0 saved change done/done winner | 0 saved change done/done winner | save + take |
| Nr+missing | ! 2 no log same unknown/unknown | 2 no log confirmed same unknown/unknown | save |
| Nr+changed | ! 0 saved change foreign/foreign | 2 no log confirmed same unknown/unknown | save |
| Nf | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nf+Np | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nf+root | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nf+full | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nf+kill | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nf+midnight | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nf+summer | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nf+year | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nf+lock | ! 2 N damage same error/error | 2 N link confirmed same error/error | save |
| Nf+race | ! 2 N damage same error/error winner | 2 N link confirmed same error/error winner | save + take |
| Nf+missing | ! 2 no log same error/error | 2 no log confirmed same error/error | save |
| Nf+changed | ! 2 N damage same error/error | 2 no log confirmed same error/error | save |
| Np | ! 0 saved change done/done | 2 N link confirmed same error/error | save |
| Np+root | ! 0 saved change done/done | 2 N link confirmed same error/error | save |
| Np+full | 2 full confirmed same done/retry | 2 N link confirmed same error/error | save |
| Np+kill | ! 137 killed change done/retry | 2 N link confirmed same error/error | save |
| Np+midnight | ! 0 saved change done/done | 2 N link confirmed same error/error | save |
| Np+summer | ! 0 saved change done/done | 2 N link confirmed same error/error | save |
| Np+year | ! 0 saved change done/done | 2 N link confirmed same error/error | save |
| Np+lock | ! 0 saved change done/done | 2 N link confirmed same error/error | save |
| Np+race | ! 0 saved change done/done winner | 2 N link confirmed same error/error winner | save + take |
| Np+missing | ! 2 no log same unknown/unknown | 2 no log confirmed same error/error | save |
| Np+changed | ! 0 saved change foreign/foreign | 2 no log confirmed same error/error | save |
| root | 0 saved change done/done | 0 saved change done/done | save |
| root+full | 2 full confirmed same done/retry | 2 full confirmed same done/retry | save |
| root+kill | ! 137 killed change done/retry | 137 killed change retry/retry | save |
| root+midnight | 0 saved change done/done | 0 saved change done/done | save |
| root+summer | 0 saved change done/done | 0 saved change done/done | save |
| root+year | 0 saved change done/done | 0 saved change done/done | save |
| root+lock | 0 saved change done/done | 0 saved change done/done | save |
| root+race | 0 saved change done/done winner | 0 saved change done/done winner | save + take |
| root+missing | ! 2 no log same unknown/unknown | 2 no log confirmed same unknown/unknown | save |
| root+changed | ! 0 saved change foreign/foreign | 2 no log confirmed same unknown/unknown | save |
| full | 2 full confirmed same done/retry | 2 full confirmed same done/retry | save |
| full+kill | ! 137 killed change done/retry | 137 killed change retry/retry | save |
| full+midnight | 2 full confirmed same done/retry | 2 full confirmed same done/retry | save |
| full+summer | 2 full confirmed same done/retry | 2 full confirmed same done/retry | save |
| full+year | 2 full confirmed same done/retry | 2 full confirmed same done/retry | save |
| full+lock | 2 full confirmed same done/retry | 2 full confirmed same done/retry | save |
| full+race | 2 full confirmed same done/retry both 2 | 2 full confirmed same done/retry both 2 | save + take |
| full+missing | ! 2 no log same unknown/unknown | 2 no log confirmed same unknown/unknown | save |
| full+changed | ! 2 full confirmed same foreign/foreign | 2 no log confirmed same unknown/unknown | save |
| kill | ! 137 killed change done/retry | 137 killed change retry/retry | save |
| kill+midnight | ! 137 killed change done/retry | 137 killed change retry/retry | save |
| kill+summer | ! 137 killed change done/retry | 137 killed change retry/retry | save |
| kill+year | ! 137 killed change done/retry | 137 killed change retry/retry | save |
| kill+lock | ! 137 killed change done/retry | 137 killed change retry/retry | save |
| kill+race | ! 137 killed change done/retry both 137 | 137 killed change retry/retry both 137 | save + take |
| kill+missing | ! 2 no log same unknown/unknown | 2 no log confirmed same unknown/unknown | save |
| kill+changed | ! 137 killed change foreign/foreign | 2 no log confirmed same unknown/unknown | save |
| midnight | 0 saved change done/done | 0 saved change done/done | save |
| midnight+summer | 0 saved change done/done | 0 saved change done/done | save |
| midnight+year | 0 saved change done/done | 0 saved change done/done | save |
| midnight+lock | 0 saved change done/done | 0 saved change done/done | save |
| midnight+race | 0 saved change done/done winner | 0 saved change done/done winner | save + take |
| midnight+missing | ! 2 no log same unknown/unknown | 2 no log confirmed same unknown/unknown | save |
| midnight+changed | ! 0 saved change foreign/foreign | 2 no log confirmed same unknown/unknown | save |
| summer | 0 saved change done/done | 0 saved change done/done | save |
| summer+year | 0 saved change done/done | 0 saved change done/done | save |
| summer+lock | 0 saved change done/done | 0 saved change done/done | save |
| summer+race | 0 saved change done/done winner | 0 saved change done/done winner | save + take |
| summer+missing | ! 2 no log same unknown/unknown | 2 no log confirmed same unknown/unknown | save |
| summer+changed | ! 0 saved change foreign/foreign | 2 no log confirmed same unknown/unknown | save |
| year | 0 saved change done/done | 0 saved change done/done | save |
| year+lock | 0 saved change done/done | 0 saved change done/done | save |
| year+race | 0 saved change done/done winner | 0 saved change done/done winner | save + take |
| year+missing | ! 2 no log same unknown/unknown | 2 no log confirmed same unknown/unknown | save |
| year+changed | ! 0 saved change foreign/foreign | 2 no log confirmed same unknown/unknown | save |
| lock | 0 saved change done/done | 0 saved change done/done | save |
| lock+race | 0 saved change done/done winner | 0 saved change done/done winner | save + take |
| lock+missing | ! 2 no log same unknown/unknown | 2 no log confirmed same unknown/unknown | save |
| lock+changed | ! 0 saved change foreign/foreign | 2 no log confirmed same unknown/unknown | save |
| race | 0 saved change done/done winner | 0 saved change done/done winner | save + take |
| race+missing | ! 2 no log same unknown/unknown winner | 2 no log confirmed same unknown/unknown winner | save + take |
| race+changed | ! 0 saved change foreign/foreign winner | 2 no log confirmed same unknown/unknown winner | save + take |
| missing | ! 2 no log same unknown/unknown | 2 no log confirmed same unknown/unknown | save |
| missing+changed | ! 0 saved change foreign/foreign | 2 no log confirmed same unknown/unknown | save |
| changed | ! 0 saved change foreign/foreign | 2 no log confirmed same unknown/unknown | save |
| Live holder + stale log | 0 released | 0 released | live_process_allows_only_a_trusted_two_hour_log_after_new_year |
