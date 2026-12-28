#!/usr/bin/env bash
# US-81: sign in to Outlook once with a device code; the token refreshes itself, and an ended sign-in asks to reconnect.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_HTTP_FIXTURES="$FIX/http" CAREERBREW_NOW="2026-10-19T09:00+00:00"
# A stand-in for macOS `security`, so the story never touches the real Keychain: one file per service.
kc="$SCRATCH/keychain" && mkdir -p "$kc" "$SCRATCH/bin"
cat > "$SCRATCH/bin/security" <<STUB
#!/usr/bin/env bash
if [ "\$1" = "-i" ]; then read -r -a w; svc="\${w[3]}"; printf '%s' "\${w[7]}" > "$kc/\$svc"; exit 0; fi
svc="\$3"; [ -f "$kc/\$svc" ] && cat "$kc/\$svc" && echo || exit 44
STUB
chmod +x "$SCRATCH/bin/security" && export PATH="$SCRATCH/bin:$PATH"
cb init >/dev/null
# Error case: with no app registration, connect names the setting and the manual token.
out="$(cb connect outlook 2>&1 || true)"
expect "$out" "careerbrew config set outlook_client_id" "no client ID: the fix names the setting"
expect "$out" "expires after about an hour" "the manual token path says it expires"
cb config set outlook_client_id synthetic-client >/dev/null
out="$(CAREERBREW_TEST_OWNER= cb connect outlook 2>&1 || true)"  # an agent path: no owner terminal
expect "$out" "in your own terminal" "the sign-in code is not written to a pipe"
# Start with the legacy mail setup and a Graph 401. Keep the same entry through sign-in.
printf '%s\n' 'synthetic-static-token' > "$kc/careerbrew.graph"
cat > "$CAREERBREW_HOME/mail.yaml" <<'YAML'
accounts:
  - {name: work, kind: graph, token: keychain:careerbrew.graph, machine: any}
YAML
cp -R "$CAREERBREW_HTTP_FIXTURES" "$SCRATCH/refused-http"
printf '%s\n' '{"__status":401}' > "$SCRATCH/refused-http/graph.microsoft.com/v1.0_me_mailFolders_inbox_messages.json"
out="$(CAREERBREW_HTTP_FIXTURES="$SCRATCH/refused-http" cb mail scan)"
expect "$out" 'run `careerbrew connect outlook`' "static Graph 401 prints the device sign-in command"
out="$(cb connect outlook)"
expect "$out" "enter the code SYNTH123" "the device code is shown"
expect "$out" "connector outlook saved with secret reference keychain" "the refresh token goes to the Keychain"
[ "$(cat "$kc/careerbrew.outlook.refresh")" = "synthetic-refresh-token-2" ] || fail "the refresh token was not stored"
if data_has "synthetic-refresh-token" || data_has "synthetic-access-token"; then fail "a token reached the data root"; fi
expect "$(cb day plan)" "1 meeting(s)" "the next read refreshes the token and reads the calendar"
out="$(cb mail scan)"
expect "$out" "from 1 of 1 account(s)" "the device sign-in replaces the legacy Outlook entry"
expect "$out" "interview=1" "the refreshed account reads the inbox"
refute "$out" "account error" "the legacy token is no longer read"
# Error case: Microsoft ends the sign-in; the read shows one plain step, not empty data.
data_cat work/connectors.yaml | awk '
  /^ *tenant:/ { next }
  { print }
  !done && /^ *- / { match($0, /^ */); print substr($0, 1, RLENGTH) "  tenant: synthetic-expired-tenant"; done = 1 }
' > "$SCRATCH/connectors.yaml"
grep -q 'tenant: synthetic-expired-tenant' "$SCRATCH/connectors.yaml" || fail "no connector to give the ended tenant"
data_write work/connectors.yaml < "$SCRATCH/connectors.yaml"
cb day plan >/dev/null 2>&1 || true
expect "$(cb report latest)" "Reconnect Outlook: run \`careerbrew connect outlook\` in your terminal" "an ended sign-in asks to reconnect"
echo "ok US-81 outlook sign-in"
