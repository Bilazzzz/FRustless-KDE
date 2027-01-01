#!/usr/bin/env bash
# Private-bus Linux system service tests (logind and UPower).
#
# The private bus also stands in for the system bus, with `mock-system.cpp` as logind,
# UPower and power-profiles-daemon.
#
# Exits with 1 when any case fails.
set -uo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$HERE/../.." || exit
echo "private bus: ${DBUS_SESSION_BUS_ADDRESS:-<none>}"
case "${DBUS_SESSION_BUS_ADDRESS:-}" in
    unix:path=/tmp/dbus-*|unix:abstract=*) ;;
    *) echo "refusing: not a dbus-run-session bus" >&2; exit 2 ;;
esac
export DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"
work=$(mktemp -d) || exit 1
trap 'rm -rf "$work"' EXIT
mock=$work/mock
linux/qt/build-mock.sh "$mock" || exit 1
T=(cargo test -p frame-desktop-host --lib)
failed=0
# A case fails when cargo fails or when its filter matches no test.
run() {
    local out
    if out=$("${T[@]}" "$1" -- --ignored --nocapture 2>&1) && grep -q 'test result: ok\. [1-9]' <<<"$out"; then
        grep -E 'test |result|drop took|panicked' <<<"$out"
    else
        failed=1
        printf '%s\n' "$out"
    fi
}
stop() { kill "$MOCK" 2>/dev/null; wait "$MOCK" 2>/dev/null; }


echo "== no system services"; run absent_services_are_neutral
"$mock" & MOCK=$!; sleep 1
echo "== mock logind/UPower"; run follows_lock_and_power_changes_of_the_mock; stop
"$mock" & MOCK=$!; sleep 1
echo "== XDG_SESSION_ID names an SSH session"
XDG_SESSION_ID='tty' run follows_lock_and_power_changes_of_the_mock; stop
FRAME_MOCK_STUCK=1 "$mock" & MOCK=$!; sleep 1
echo "== UPower never answers"; run a_stuck_service_does_not_delay_the_lock; stop
exit "$failed"
