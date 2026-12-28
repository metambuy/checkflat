#!/usr/bin/env bash
# Sprint 6b (D-029): samples the PSS of com.checkflat.app (the app process only, not the WebView
# renderer) as fast as dumpsys allows. The loop runs on the device, so no adb round trip is paid
# per sample (≈ 8 samples/s on the P30, D-027). This catches the 1–2 s spike at the end of a report
# that spikes/pss.sh's ≈ 2 s sampling can miss; run it next to pss.sh, which gives the renderer.
# Output (until Ctrl-C): time_utc  uptime_s  app_MB  swap_MB  free_MB  swapfree_MB
# swap_MB is the app's swapped-out part (Android 10 already counts it in app_MB); the last two are the
# whole phone's MemAvailable and SwapFree, to see when it was short of memory.
# Usage: spikes/pss-app-fast.sh [-s <serial>]  > spikes/out/pss-fast-<run>.tsv
set -u
ADB=(adb)
if [ "${1:-}" = "-s" ]; then ADB=(adb -s "$2"); shift 2; fi
PKG=com.checkflat.app

printf 'time\tuptime_s\tapp_MB\tswap_MB\tfree_MB\tswapfree_MB\n'
# The loop runs on the device and used to outlive this script (D-033: five leftover loops loaded the
# phone). It now writes its own pid to a file and stops when that file is gone; leaving this script, by
# any signal but KILL, removes the file and kills the pid. A loop whose cable was pulled ends within 30 min.
FLAG=/data/local/tmp/checkflat-pss.$$
cleanup() {
  trap - EXIT INT TERM HUP
  "${ADB[@]}" shell "p=\$(cat $FLAG 2>/dev/null); rm -f $FLAG; [ -n \"\$p\" ] && kill \$p 2>/dev/null; true" < /dev/null > /dev/null 2>&1
}
trap cleanup EXIT
# The pipeline ends with the loop: wait for it, or the last block that `tr` holds is lost (D-034).
trap 'cleanup; wait; exit 130' INT TERM HUP

# Android 10 prints "TOTAL <pss> …", newer versions "TOTAL PSS: <pss> …": the first number is the PSS.
# In the background with `wait`, so a signal is handled at once and not after the pipeline ends.
{
  "${ADB[@]}" shell "echo \$\$ > $FLAG; end=\$((\$(date +%s) + 1800)); while [ -f $FLAG ] && [ \$(date +%s) -lt \$end ]; do p=\$(pidof $PKG); if [ -n \"\$p\" ]; then echo \"\$(date -u +%H:%M:%S) \$(cut -d' ' -f1 /proc/uptime) \$(dumpsys meminfo \$p | grep -m1 TOTAL) M \$(grep -E 'MemAvailable|SwapFree' /proc/meminfo | tr -dc '0-9 \\n' | tr '\\n' ' ')\"; else sleep 0.2; fi; done" < /dev/null |
    tr -d '\r' |
    awk '{ n = 0; m = 0; for (i = 3; i <= NF; i++) { if ($i == "M") { m = i; break } if ($i ~ /^[0-9]+$/) v[++n] = $i }
      if (n) { printf "%s\t%s\t%.1f\t%.1f\t%.0f\t%.0f\n", $1, $2, v[1] / 1024, v[4] / 1024, $(m + 1) / 1024, $(m + 2) / 1024; fflush() } }'
} &
wait $!
