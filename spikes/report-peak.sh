#!/usr/bin/env bash
# Sprint 8a (D-034): the memory peak of one report run, against the app's estimate.
# Starts both samplers, waits for the new PDF in the app's Documents folder (`dev-seed` builds copy each
# report there), stops them and prints the peak by D-029's rule: the app's peak (fast sampler) plus the
# WebView renderer's PSS at that moment (spikes/pss.sh). The TSVs stay in spikes/out (gitignored).
# Usage: spikes/report-peak.sh <serial> <label> <estimate_MB> [timeout_s]   then tap Generate.
set -u
cd "$(dirname "$0")/.."
[ $# -ge 3 ] || { echo "usage: $0 <serial> <label> <estimate_MB> [timeout_s]" >&2; exit 2; }
SERIAL=$1; LABEL=$2; EST=$3; TIMEOUT=${4:-180}
DOCS=/storage/emulated/0/Android/data/com.checkflat.app/files/Documents
OUT=spikes/out/pss-8a-$LABEL
pdfs() { adb -s "$SERIAL" shell "ls -l $DOCS/*.pdf 2>/dev/null" < /dev/null | tr -d '\r'; }

before=$(pdfs)
spikes/pss.sh -s "$SERIAL" 1 > "$OUT.tsv" & SLOW=$!
spikes/pss-app-fast.sh -s "$SERIAL" > "$OUT-fast.tsv" & FAST=$!
stop() { kill "$SLOW" "$FAST" 2>/dev/null; wait "$SLOW" "$FAST" 2>/dev/null; }
trap stop EXIT
echo "sampling; tap Generate now"
start=$SECONDS; done_=
while [ $((SECONDS - start)) -lt "$TIMEOUT" ]; do
  now=$(pdfs)
  if [ -n "$now" ] && [ "$now" != "$before" ]; then done_=1; sleep 3; break; fi
  sleep 1
done
stop; trap - EXIT
[ -n "$done_" ] || { echo "no new PDF within $TIMEOUT s (did the app die?)" >&2; exit 1; }

awk -F'\t' -v est="$EST" '
  function sec(t, p) { split(t, p, ":"); return p[1] * 3600 + p[2] * 60 + p[3] }
  FNR == 1 { file++; next }
  file == 1 { if ($3 + 0 > app) { app = $3 + 0; at = sec($1); when = $1 } next }
  { d = sec($1) - at; if (d < 0) d = -d; if (best == "" || d < best) { best = d; rend = $3 + 0 } if ($3 + 0 > rmax) rmax = $3 + 0 }
  END {
    total = app + rend
    printf "app peak %.1f MB at %s, renderer then %.1f MB (sample %d s away)\n", app, when, rend, best
    printf "peak total %.1f MB (worst case %.1f), estimate %.1f, difference %+.1f MB: %s\n", total, app + rmax, est, total - est, (total - est <= 30 && est - total <= 30) ? "PASS (within 30)" : "OUTSIDE 30 MB"
  }' "$OUT-fast.tsv" "$OUT.tsv"
