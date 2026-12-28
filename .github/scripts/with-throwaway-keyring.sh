#!/usr/bin/env bash
# Runs a command with an unlocked GNOME Keyring that ends with the session.
# Usage: dbus-run-session -- bash with-throwaway-keyring.sh <command> [argument...]
#
# The daemon can die right after its start. D-Bus then starts another one for the first client, and
# that one is locked, so every request is denied. So wait for the unlocked daemon to answer, and
# start it again when it does not.
set -euo pipefail

answers() {
  dbus-send --session --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus \
    org.freedesktop.DBus.NameHasOwner string:org.freedesktop.secrets | grep -q "boolean true"
}

for start in 1 2 3; do
  # An empty password makes no login keyring, so the store would find no default collection.
  printf throwaway | gnome-keyring-daemon --unlock --components=secrets > /dev/null || true
  for _ in {1..50}; do
    if answers; then exec "$@"; fi
    sleep 0.1
  done
  echo "start $start: no keyring on the session bus after 5 seconds" >&2
done
exit 1
