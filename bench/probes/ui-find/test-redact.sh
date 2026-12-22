#!/bin/bash
# `redact()` from run.sh, run over a result dir with a numeric find text and an escaped one: every JSON
# file must stay parseable with its numbers byte-identical, and the serial must be gone.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
mkdir -p "$T/o/adb2"
printf '{"results":[{"command":"adb2 -s R92WXX ui find --via agent","mean":0.030177141466666668,"times":[0.017,0.0171]}]}\n' > "$T/o/adb2/a.json"
printf 'Benchmark 1: adb2 -s R92WXX ui find (17 runs)\n' > "$T/o/hyperfine.log"
cp "$T/o/adb2/a.json" "$T/before.json"
sed -n '/^redact() {/,/^}/p' "$here/run.sh" > "$T/fn.sh"
OUT=$T/o SERIAL=R92WXX FIND_TEXT=17 bash -c ". '$T/fn.sh'; redact"
python3 -I - "$T/o/adb2/a.json" "$T/before.json" <<'PY'
import json, sys
new, old = open(sys.argv[1]).read(), open(sys.argv[2]).read()
json.loads(new)
assert "R92WXX" not in new and "<serial>" in new, new
assert new == old.replace("R92WXX", "<serial>"), "only the serial may change"
PY
grep -q "R92WXX" "$T/o/hyperfine.log" && { echo "serial left in the log"; exit 1; }
grep -q "(17 runs)" "$T/o/hyperfine.log"
echo "redact ok"
