# `experiments/hash/`

- **Package**: `careerbrew-hash-experiment`
- **What it is**: the pure `changes._h` hash for a supported synthetic JSON subset. It refuses values outside that subset.
- **Production use**: none: component parity only

## Native serialization controls (#303)

- **Hypothesis**: Native process tests can verify the same serialized bytes and IDs without running the Python test harness.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-hash-experiment`. Compare recorded input and output pairs, invalid cases, altered spacing and the output limit including its newline. Count `git ls-files '*.py' | wc -l`.
- **Success**: 40 matching pairs, 7 silent refusals on stdout, 0 missed spacing or boundary errors and 491 to 490 tracked Python files from `00a3c0297`.
- **Pivot**: Keep the Python test for 1 mismatch, timeout or missed refusal.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998).
