# Board and chat fault pairs (#3510)

Hypothesis: Combined faults can redirect writes or report another chat's size. Guarding paths and caller identity should prevent both.
Measurement: Count unsafe rows in the CLI replay for #3510 and check `careerbrew work measure --step 4 --json` over 14 days.
Success: 0 unsafe rows and 0 lost or duplicate claims.
Pivot: For 5 or more failures with one cause, repair the shared operation.
Anchor: #3162, board replay in crates/workday/src/task_board.rs (2026).

Cross all pairs of board and note damage, no read access, read-only mode, file link and folder link,
plus a linked data root, full disk, killed writer, midnight, summer time, new year,
busy lock, simultaneous claims, missing chat and changed chat.
