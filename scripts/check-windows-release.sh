#!/usr/bin/env bash
# Checks that the Windows installer ships no dev-seed code (D-026, D-034), on the finished file: the
# installer is compressed, so checkflat.exe is taken out of it with 7-Zip and searched. The Dev > Seed
# command exists only in debug builds and local `dev-seed` measurement builds.
#
# Usage: scripts/check-windows-release.sh <installer.exe>   (needs 7z on the PATH, as on windows-latest)
# Fails closed, like the APK's check: a failed unpack, a missing or second checkflat.exe, or a missing
# control string (`update_observation`, a neighbour in the same command-name table) is a failure.
set -euo pipefail

APP=checkflat.exe
FORBIDDEN=dev_seed_observations
CONTROL=update_observation

fail() { echo "::error::Windows release check: $*" >&2; exit 1; }

[ $# -eq 1 ] || fail "usage: $0 <installer.exe>"
[ -s "$1" ] || fail "installer not found or empty: $1"
command -v 7z > /dev/null || fail "7z not found"

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
7z x -y "-o$TMP/out" "$1" > "$TMP/7z.log" 2>&1 || { cat "$TMP/7z.log" >&2; fail "could not unpack $1"; }

FOUND=$(find "$TMP/out" -type f -name "$APP")
[ -n "$FOUND" ] || fail "no $APP in $1"
[ "$(printf '%s\n' "$FOUND" | wc -l)" -eq 1 ] || fail "more than one $APP in $1: $FOUND"
[ -s "$FOUND" ] || fail "$APP is empty"

# grep: 0 = found, 1 = not found, anything else = it could not read the file.
has() { local rc=0; grep -a -q -F "$1" "$FOUND" || rc=$?; [ "$rc" -le 1 ] || fail "could not search $APP"; return "$rc"; }

has "$CONTROL" || fail "control string $CONTROL not found in $APP; the check cannot see the command table"
if has "$FORBIDDEN"; then fail "$FORBIDDEN found in $APP"; fi
echo "Windows release check: $APP ($(wc -c < "$FOUND" | tr -d ' ') bytes) has $CONTROL and no $FORBIDDEN"
