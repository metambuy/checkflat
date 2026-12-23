#!/usr/bin/env bash
# Sprint 6b (D-029): samples the PSS of com.checkflat.app (the app process only, not the WebView
# renderer) as fast as dumpsys allows. The loop runs on the device, so no adb round trip is paid
# per sample (≈ 8 samples/s on the P30, D-027). This catches the 1–2 s spike at the end of a report
# that spikes/pss.sh's ≈ 2 s sampling can miss; run it next to pss.sh, which gives the renderer.
# Output (until Ctrl-C): time_utc  uptime_s  app_MB
# Usage: spikes/pss-app-fast.sh [-s <serial>]  > spikes/out/pss-fast-<run>.tsv
set -u
ADB=(adb)
if [ "${1:-}" = "-s" ]; then ADB=(adb -s "$2"); shift 2; fi
PKG=com.checkflat.app

printf 'time\tuptime_s\tapp_MB\n'
# The loop runs on the device and used to outlive this script (D-033: five leftover loops loaded the
# phone). It now writes its own pid to a file and stops when that file is gone; leaving this script, by
# any signal but KILL, removes the file and kills the pid. A loop whose cable was pulled ends within 30 min.
FLAG=/data/local/tmp/checkflat-pss.$$
cleanup() {
  trap - EXIT INT TERM HUP
  "${ADB[@]}" shell "p=\$(cat $FLAG 2>/dev/null); rm -f $FLAG; [ -n \"\$p\" ] && kill \$p 2>/dev/null; true" < /dev/null > /dev/null 2>&1
}
trap cleanup EXIT
trap 'cleanup; exit 130' INT TERM HUP

# Android 10 prints "TOTAL <pss> …", newer versions "TOTAL PSS: <pss> …": the first number is the PSS.
# In the background with `wait`, so a signal is handled at once and not after the pipeline ends.
{
  "${ADB[@]}" shell "echo \$\$ > $FLAG; end=\$((\$(date +%s) + 1800)); while [ -f $FLAG ] && [ \$(date +%s) -lt \$end ]; do p=\$(pidof $PKG); if [ -n \"\$p\" ]; then echo \"\$(date -u +%H:%M:%S) \$(cut -d' ' -f1 /proc/uptime) \$(dumpsys meminfo \$p | grep -m1 TOTAL)\"; else sleep 0.2; fi; done" < /dev/null |
    tr -d '\r' |
    awk '{ for (i = 3; i <= NF; i++) if ($i ~ /^[0-9]+$/) { printf "%s\t%s\t%.1f\n", $1, $2, $i / 1024; fflush(); break } }'
} &
wait $!
