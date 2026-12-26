#!/usr/bin/env bash
# Story helper (not a story file), #2246. mail_body reads the mail link line of `day send --via email`
# and prints its body, percent-decoded, without the white space around it.
mail_body() {
  local line body
  read -r line || true
  [[ $line == *"&body="* ]] || fail "not a mail link with a body: $line"
  body="${line#*&body=}"
  body="$(printf '%b' "${body//%/\\x}")"
  body="${body#"${body%%[![:space:]]*}"}"
  printf '%s\n' "${body%"${body##*[![:space:]]}"}"
}
