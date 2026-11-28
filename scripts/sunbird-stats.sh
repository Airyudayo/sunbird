#!/usr/bin/env bash
# Displays real-time Go Live encoder telemetry from PhoenixMediaEngine.
set -euo pipefail

UNIT="${SUNBIRD_UNIT:-sunbird-phoenix-stream.service}"

echo "Waiting for Go Live stream telemetry (unit: $UNIT)... Press Ctrl+C to quit."
journalctl --user -u "$UNIT" -f -n 0 2>/dev/null | grep --line-buffered "golive-diag:" | while IFS= read -r line; do
  sent_size=$(printf '%s\n' "$line" | grep -oE 'sent_size=[^ ]+' | cut -d= -f2)
  enc_fps=$(printf '%s\n' "$line" | grep -oE 'encode_fps=[^ ]+' | cut -d= -f2)
  sent_bps=$(printf '%s\n' "$line" | grep -oE 'sent_bps=[0-9]+' | cut -d= -f2)
  target_bps=$(printf '%s\n' "$line" | grep -oE 'target_bps=[0-9]+' | cut -d= -f2)
  codec=$(printf '%s\n' "$line" | grep -oE 'codec=[^ ]+' | cut -d= -f2)
  qp=$(printf '%s\n' "$line" | grep -oE 'qp_avg=[^ ]+' | cut -d= -f2)
  dropped=$(printf '%s\n' "$line" | grep -oE 'dropped=[0-9]+' | head -n1 | cut -d= -f2)
  e2ee=$(printf '%s\n' "$line" | grep -oE 'mls_group_established=[^ ]+' | cut -d= -f2)

  sent_mbps=$(awk "BEGIN {printf \"%.2f\", ${sent_bps:-0}/1000000}")
  target_mbps=$(awk "BEGIN {printf \"%.2f\", ${target_bps:-0}/1000000}")
  ts=$(date +%H:%M:%S)
  printf "[%s] LIVE %s @ %s FPS | %s Mbps (target %s) | %s QP=%s | drop=%s | E2EE=%s\n" \
    "$ts" "${sent_size:-?}" "${enc_fps:-0}" "$sent_mbps" "$target_mbps" "${codec:-?}" "${qp:--}" "${dropped:-0}" "${e2ee:-?}"
done
