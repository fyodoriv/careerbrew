#!/usr/bin/env bash
# rust-tooling: Build only the selected component drivers and their parity test.
set -euo pipefail
pin=f4a32505a46f3b1a1fc359944996f9b5dc238c23
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
# Run the real teacher component. Only the first case of the planted
# wrapper appends the local offset if the host is outside UTC.
phase_controls() {
    local teacher="$bins/teacher-component" zone status out plant
    local -a replay21=("$bins/careerbrew-xtask" replay --step rust-21)
    ln -s "$teacher" "$scratch/clock.bin"
    cat > "$scratch/clock" <<'SH'
#!/bin/sh
set -eu
"$0.bin" "$@"
if [ "$2" = goals-queue ]; then
    offset=$(/bin/date +%z)
    if [ "$offset" != +0000 ]; then printf '%s\n' "$offset"; fi
fi
SH
    chmod 700 "$scratch/clock"
    for zone in UTC Asia/Tokyo; do
        out="$scratch/clock-${zone##*/}.json"
        status=0
        env -i "PATH=$scratch/tools" "HOME=$scratch" "TZ=$zone" "${replay21[@]}" --candidate "$scratch/clock" --out "$out" || status=$?
        if [[ $zone == UTC ]]; then
            [[ $status == 0 ]]
            jq -e '.passed and .case_count == 7' "$out" >/dev/null
        else
            [[ $status == 1 ]]
            jq -e '.passed == false and .violations.contract == 1 and
                .failed_cases == ["component:goals-queue"]' "$out" >/dev/null
        fi
    done
    for plant in utc-day extra; do
        out="$scratch/$plant.json"
        status=0
        env -i "PATH=$scratch/tools" "HOME=$scratch" TZ=UTC "${replay21[@]}" --candidate "$teacher" --plant "$plant" --out "$out" || status=$?
        [[ $status == 1 ]]
        jq -e --arg plant "$plant" '.passed == false and .oracle_revision and
            (if $plant == "utc-day" then .violations.contract > 0 and (.failed_cases | index("component:teacher-local-day") != null)
             else .violations.side_effect > 0 and (.failed_cases | index("component:goals-queue") != null) end)' "$out" >/dev/null
    done
    local setup
    setup="$bins/$(jq -er '.rust07.bin' "$spec")"
    out="$scratch/rust07-extra.json"
    status=0
    env -i "PATH=$scratch/tools" "HOME=$scratch" TZ=UTC "$bins/careerbrew-xtask" replay --step rust-07 \
        --candidate "$setup" --plant extra --out "$out" || status=$?
    [[ $status == 1 ]]
    jq -e '.passed == false and .violations.side_effect > 0 and
        (.failed_cases | index("component:manifest-policy") != null)' "$out" >/dev/null
}

mode=${1:-}
verify=xtask/tests/fixtures/oracle/verify.json
case "$mode" in
    record)
        git archive "$pin" -- . ':!private/**' ':!data/**' \
            ':!**/private/**' ':!**/data/**' | tar -x -C "$scratch"
        uv sync --locked --group dev --directory "$scratch" --quiet
        mkdir "$scratch/answers"
        ;;
    replay|replay-verify)
        [[ ! -e .venv ]] || { echo "Replay before environment setup." >&2; exit 1; }
        ;;
    *) echo "usage: $0 record|replay|replay-verify" >&2; exit 2 ;;
esac
steps=(05 06 07 08 09 10 11 12 13 14 15 16 17 18 20 21 22 23 24)
spec=xtask/tests/fixtures/component-parity.json
phases=(07 08 09 10 14 15 16 17 18 21)
if [[ $mode == replay-verify ]]; then steps=("${phases[@]}"); fi
filters=(recorded_component)
targets=()
if [[ $mode != replay-verify ]]; then targets+=(--bin exercise-fixture-runner); fi
if [[ $mode != record ]]; then targets+=(-p careerbrew-xtask --bin careerbrew-xtask); fi
for n in "${steps[@]}"; do
    filters+=("rust_${n}_")
    targets+=(-p "$(jq -er --arg k "rust$n" '.[$k].package' "$spec")" --bin "$(jq -er --arg k "rust$n" '.[$k].bin' "$spec")")
done
cargo build --locked "${targets[@]}"
bins="${CARGO_TARGET_DIR:-$PWD/target}/debug"
if [[ $mode == replay && ${GITHUB_ACTIONS:-} == true && ${RUNNER_OS:-} == Linux ]]; then
    # Keep the same targets and default features, including the offline check.
    cargo build --locked --offline "${targets[@]}" --message-format=json-render-diagnostics |
        "$bins/careerbrew-xtask" gate-steps save-components
fi
if [[ $mode != record ]]; then
    mkdir "$scratch/tools"
    ln -s "$(type -P git)" "$scratch/tools/git"
    jq -e --args '.steps | keys == $ARGS.positional' "${phases[@]/#/rust-}" < "$verify" >/dev/null
    zones=(UTC Asia/Tokyo)
    if [[ $mode == replay-verify && -n ${TZ:-} ]]; then zones=("$TZ"); fi
    red=()
    for zone in "${zones[@]}"; do
        echo "Verification replay TZ=$zone"
        total=0
        for n in "${phases[@]}"; do
            candidate=$(jq -er --arg k "rust$n" '.[$k].bin' "$spec")
            run=(env -i "PATH=$scratch/tools" "HOME=$scratch" "TZ=$zone" "$bins/careerbrew-xtask"
                 replay --step "rust-$n" --candidate "$bins/$candidate")
            # Run every step before the script fails, and say what differed.
            "${run[@]}" --out "$scratch/${zone##*/}-$n.json" || {
                red+=("$zone:rust-$n")
                jq -c '.cases[]? | select(.passed | not) | del(.extra_write_paths[20:]?, .missing_write_paths[20:]?)' "$scratch/${zone##*/}-$n.json" 2>/dev/null || true
                continue
            }
            count=$(jq -er 'select(.passed and .oracle_revision) | .case_count' "$scratch/${zone##*/}-$n.json")
            total=$((total + count))
        done
        [[ ${#red[@]} != 0 || $total == 68 ]] || { echo "expected 68 verification cases, got $total" >&2; exit 1; }
    done
    [[ ${#red[@]} == 0 ]] || { echo "replay failed: ${red[*]}" >&2; exit 1; }
    phase_controls
    if [[ $mode == replay-verify ]]; then exit 0; fi
fi
binary=$(cargo test --locked --no-run -p careerbrew-xtask --test component_parity --message-format=json-render-diagnostics |
    jq -er 'select(.reason == "compiler-artifact" and .target.name == "component_parity" and .profile.test) | .executable')
file=xtask/tests/fixtures/oracle/components.json
if [[ "$mode" == record ]]; then
    CB_COMPONENT_RECORD="$scratch" CB_COMPONENT_BINS="$bins" "$binary" "${filters[@]}" --test-threads=2
    for n in "${steps[@]}"; do
        jq --arg k "rust$n" '{($k): .}' "$scratch/answers/rust$n.json"
    done | jq -s --arg revision "$pin" '{revision: $revision, cases: add}' > "$scratch/answers.json"
    cp "$scratch/answers.json" "$file"
else
    mkdir "$scratch/bin" "$scratch/used"
    # rust15 rechecks run the real success, failure and signal commands.
    # Resolve files even when the shell also has builtins with these names.
    for tool in git true false sh shasum; do
        ln -s "$(type -P "$tool")" "$scratch/bin/$tool"
    done
    env -i CB_COMPONENT_USED="$scratch/used" PATH="$scratch/bin" HOME="$scratch" TZ="${TZ:-UTC}" CB_COMPONENT_BINS="$bins" \
        "$binary" "${filters[@]}" --test-threads=2
    jq -r '.cases | keys[]' "$file" > "$scratch/names"
    [[ -s "$scratch/names" ]] || { echo "no recorded components" >&2; exit 1; }
    while read -r name; do
        [[ -f "$scratch/used/$name" ]] || { echo "unused component: $name" >&2; exit 1; }
    done < "$scratch/names"
fi
