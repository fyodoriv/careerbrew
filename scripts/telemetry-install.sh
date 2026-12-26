# Setup's install numbers for field telemetry (US-89; docs/observability.md, "Field telemetry").
# Source it, call telemetry_install_begin first and telemetry_install_ok after a passing doctor.
# It only saves numbers locally (`careerbrew telemetry record-install`); they leave the machine
# only after the person says yes. Only this checkout's native program may record an
# outcome. A missing or failed program leaves setup's exit code alone.

# This checkout's own careerbrew command (both scripts run from the repo root).
_telemetry_cb() {
  [ -x target/release/careerbrew-native ] || return 1
  CAREERBREW_NATIVE_REPO="$PWD" target/release/careerbrew-native "$@"
}

_telemetry_install_exit() {
  local rc=$?
  if [ "$rc" -ne 0 ]; then
    _telemetry_cb telemetry record-install --started "$TELEMETRY_INSTALL_STARTED_MS" --ok false >/dev/null 2>&1 || true
  fi
  exit "$rc"
}

telemetry_install_begin() {
  TELEMETRY_INSTALL_STARTED_MS="$(($(date +%s 2>/dev/null || echo 0) * 1000))"
  trap _telemetry_install_exit EXIT
}

telemetry_install_ok() {
  _telemetry_cb telemetry record-install --started "$TELEMETRY_INSTALL_STARTED_MS" --ok true >/dev/null 2>&1 || true
}
