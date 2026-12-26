#!/usr/bin/env bash
# The native web app's API for a story, with its sign-in token (#2246). Not a
# story file: a story sources it after lib.sh.

# web_api <method> <path> [json body]: start the server once, call it, print the answer.
web_api_start() {
  [ -z "${WEB_API_PID:-}" ] || return 0
  WEB_API_PORT="$(story_data port)"
  # A story's pinned past clock would date the sign-in token as expired: the server runs on the real one.
  HOME="$CAREERBREW_CLIENT_HOME" env -u CAREERBREW_NOW "$NATIVE" serve --port "$WEB_API_PORT" >"$SCRATCH/web-api.log" 2>&1 &
  WEB_API_PID=$!
  local _
  for _ in $(seq 1 200); do
    if curl --silent --output /dev/null "http://127.0.0.1:$WEB_API_PORT/"; then
      WEB_API_TOKEN="$(data_cat day/web-token.json | jq -er .token)"
      return 0
    fi
    sleep 0.1
  done
  cat "$SCRATCH/web-api.log" >&2
  fail "the web app did not start"
}
web_api_stop() {
  [ -z "${WEB_API_PID:-}" ] || kill "$WEB_API_PID" 2>/dev/null || true
  WEB_API_PID=""
}
# Call web_api_start first: in $(web_api ...) a started server would be lost.
web_api() { # web_api <method> <path> [json body]
  local body=()
  [ -z "${3:-}" ] || body=(--header "Content-Type: application/json" --data-binary "$3")
  curl --silent --show-error --request "$1" \
    --header "X-Careerbrew-Token: $WEB_API_TOKEN" ${body[@]+"${body[@]}"} \
    "http://127.0.0.1:$WEB_API_PORT$2"
}
