#!/bin/bash
# `redact()` from run.sh over a result dir whose serial collides with a number (`17`, as in the
# float 0.017 and the 17 runs) and whose command field holds an escaped quote and backslash.
# Checks: every JSON file still parses, its numbers are byte-identical to the input, the serial is
# gone from every string (JSON and log), and nothing else changed. A plain text replace (no JSON
# awareness) fails it on the numbers.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
mkdir -p "$T/o/adb2"
cat > "$T/o/adb2/a.json" <<'J'
{"results":[{"command":"adb2 -s 17 ui find --text \"a\\b 17\"","mean":0.017,"times":[0.017,0.0171,17]}]}
J
printf 'Benchmark 1: adb2 -s 17 ui find (17 runs)\n' > "$T/o/hyperfine.log"
cp "$T/o/adb2/a.json" "$T/before.json"
sed -n '/^redact() {/,/^}/p' "$here/run.sh" > "$T/fn.sh"
OUT=$T/o SERIAL=17 bash -c ". '$T/fn.sh'; redact"
python3 -I - "$T/o/adb2/a.json" "$T/before.json" <<'PY'
import json, re, sys
new_raw, old_raw = open(sys.argv[1]).read(), open(sys.argv[2]).read()
new, old = json.loads(new_raw), json.loads(old_raw)
r, o = new["results"][0], old["results"][0]
assert r["mean"] == o["mean"] and r["times"] == o["times"], new_raw
num = re.compile(r'(?<=[:\[,])-?[0-9][0-9.eE+-]*')
assert num.findall(new_raw) == num.findall(old_raw), "numbers changed"
assert new_raw == old_raw.replace("-s 17 ", "-s <serial> ").replace('b 17\\"', 'b <serial>\\"'), "only the serial may change"
assert r["command"] == 'adb2 -s <serial> ui find --text "a\\b <serial>"', r["command"]
PY
[ "$(cat "$T/o/hyperfine.log")" = "Benchmark 1: adb2 -s <serial> ui find (<serial> runs)" ]
echo "redact ok"
