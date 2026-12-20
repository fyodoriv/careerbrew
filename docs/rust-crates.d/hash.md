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

### Workspace number handling

The first standalone run passed. With `serde_json/arbitrary_precision` enabled by the workspace, the visitor treated a fraction as an object. The new refusal test reproduced this with `1.5`.

- **Hypothesis**: Checking unquoted number tokens before the generic visitor runs will preserve integer-only input in both builds.
- **Measurement**: Replay the suite above and `heavy-run cargo test --locked -p careerbrew-hash-experiment --features serde_json/arbitrary_precision`.
- **Success**: Both builds agree on all 40 reference values. Reject 100% of unsupported inputs, including nested fractions, exponents and oversized integers, with 0 output bytes. Accept quoted numeric text in both builds.
- **Pivot**: Keep the Python test for 1 remaining difference or lost rejection.
- **Anchor**: [Bray, RFC 8259 section 6, Numbers](https://www.rfc-editor.org/rfc/rfc8259#section-6) (2017).

The tests replay input bytes, serialized strings and IDs from Python 3.12.16.
They verify the source revision before replay. Each call owns its input and
output files and reaps its child after a five-second timeout. Both builds now
reject all ten invalid inputs. The experiment remains disconnected.
