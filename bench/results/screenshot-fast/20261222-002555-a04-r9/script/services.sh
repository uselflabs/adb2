#!/usr/bin/env bash
# Untimed: which adb services a cold, a back-to-back and a warm adb2 screenshot open. A logging relay
# (svcproxy.py from r5) listens on RELAY and forwards to the shared server 5146; adb2, the stock adb it runs and the
# detached helper all reach the server through it (ANDROID_ADB_SERVER_PORT=RELAY). ADB_USB=0 so that nothing could
# ever start a USB-grabbing server on the relay port.
set -euo pipefail
: "${OUT:?}" "${SC:?}" "${W:?}"
RELAY=5177; SERIAL=R92W70014CH; ADB=/Users/tronglb/Library/Android/sdk/platform-tools/adb; A2=$W/target/release/adb2
LOG=$OUT/services.txt; : > "$LOG"
python3 -I "$(dirname "$0")/svcproxy.py" $RELAY 5146 "$LOG" & RP=$!
sleep 0.5
export ADB_USB=0 ADB2_AGENT_DIR=$SC/agentdir ADB2_STOCK_ADB=$ADB
ANDROID_ADB_SERVER_PORT=5146 "$ADB" -s $SERIAL shell 'rm -f /data/local/tmp/adb2-agent-474c1c172b9e'
SD=$(mktemp -d "$SC/state/svc-XXXX")
mark() { echo "=== $1" >> "$LOG"; }
mark "cold call 1 (fresh state dir, agent removed)"; ANDROID_ADB_SERVER_PORT=$RELAY ADB2_STATE_DIR=$SD "$A2" -s $SERIAL --json screenshot -o "$SC/svc1.png" | cut -c1-200 >> "$LOG"
mark "call 2 back to back (helper connections interleave from here)"; ANDROID_ADB_SERVER_PORT=$RELAY ADB2_STATE_DIR=$SD "$A2" -s $SERIAL --json screenshot -o "$SC/svc2.png" | cut -c1-200 >> "$LOG"
while pgrep -f "$A2 -s $SERIAL screenshot --install-agent-background" >/dev/null; do sleep 0.05; done
mark "helper gone; warm call"; ANDROID_ADB_SERVER_PORT=$RELAY ADB2_STATE_DIR=$SD "$A2" -s $SERIAL --json screenshot -o "$SC/svc3.png" | cut -c1-200 >> "$LOG"
sleep 0.3; kill $RP
ANDROID_ADB_SERVER_PORT=5146 "$ADB" -s $SERIAL shell 'rm -f /data/local/tmp/adb2-agent-474c1c172b9e'
cp "$(dirname "$0")/svcproxy.py" "$OUT/script/" 2>/dev/null || true
cat "$LOG"
