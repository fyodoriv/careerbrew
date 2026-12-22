#!/usr/bin/env bash
# Shared by the step and release replay runners. A successful libtest exit
# can mean no tests ran. Step files nest their cases, release files do not.
complete_suite() {
    grep -Eq '^test result: ok\. [1-9][0-9]* passed;' "$1" &&
        jq -e --slurpfile used "$2" --arg format "$4" '
            (if $format == "step" then .cases else . end)
            | type == "object" and length > 0 and keys == ($used | unique)
        ' "$3" >/dev/null
}

check_controls() {
    local log="$2/log" keys="$2/keys" suite="$2/control" format=$1
    local one='{"one":{}}' extra='{"one":{},"unused":{}}' empty='{}'
    if [[ $format == step ]]; then
        one="{\"cases\":$one}"
        extra="{\"cases\":$extra}"
        empty="{\"cases\":$empty}"
    fi
    echo 'test result: ok. 1 passed; 0 failed' > "$log"
    echo '"one"' > "$keys"
    echo "$one" > "$suite"
    complete_suite "$log" "$keys" "$suite" "$format" || return 1
    echo "$extra" > "$suite"
    if complete_suite "$log" "$keys" "$suite" "$format"; then return 1; fi
    echo "$empty" > "$suite"
    : > "$keys"
    if complete_suite "$log" "$keys" "$suite" "$format"; then return 1; fi
    echo "$one" > "$suite"
    echo '"one"' > "$keys"
    echo 'test result: ok. 0 passed; 0 failed' > "$log"
    if complete_suite "$log" "$keys" "$suite" "$format"; then return 1; fi
}
