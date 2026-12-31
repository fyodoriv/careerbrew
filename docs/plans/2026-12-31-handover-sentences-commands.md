# Command handovers (#3490)

- **Hypothesis**: comparing each documented sentence with the ledger and the program finds the valid inputs that nobody planned for, before the removal does.
- **Measurement**: the table in the pull request (native / decided / missing / old text) and the new test on hosted CI.
- **Success**: every sentence has a result, 0 "missing" inputs are left without a repair or an issue, and 0 sentences say that Python serves an input that the native program serves.
- **Pivot**: if more than 10 inputs are missing, stop repairing, file the issues in groups by command, and the removal waits for them.
- **Anchor**: #3488; `docs/rust-migration.md`, "Input handover ledger (#1828)"; #2767.
