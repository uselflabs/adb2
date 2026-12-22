#!/usr/bin/env bash
# #37 PR 1 benchmark: `ui tap` and `ui type` on the helper route against the stock recipe, same device,
# same session, blocks stock1 -> adb2a -> stock2 -> adb2b. Both pairs must agree within 15%
# (`bench/compare.py --max-drift 15`), and load1 and build/test processes are sampled every second:
# a sample with a build running or load1 >= 8 during a timed arm marks the run INVALID (#186). Both
# arms run through the same bash wrapper. Every iteration is preceded by the same untimed reset, so a
# timed tap always changes the screen and a timed type always fills an empty field.
#
#   PORT=51xx SERIAL=<serial> TAG=emulator|<phone-name> [ADB2=target/release/adb2] [RUNS=20] \
#     [TAP_TEXT=Automatic RESET_TEXT=Off TYPE_FIELD=<resource-id>] bench/probes/ui-tap/run.sh
#
# Emulator: with no TAP_TEXT the Private DNS dialog is opened (screen.py) and used; Save is never
# pressed. Phone: open any screen with two radio-like controls and a text field yourself, pass
# TAP_TEXT, RESET_TEXT and TYPE_FIELD (TYPE_FIELD= skips `ui type`); the screen text is then not
# recorded. Writes bench/results/ui-tap/<ts>-<TAG>/. Never port 5037.
# VERIFY_ONLY=1 checks every command's effect and times nothing (no load gate; writes under $TMPDIR).
set -uo pipefail
: "${PORT:?}" "${SERIAL:?}" "${TAG:?set TAG=emulator or a phone name}"
case $PORT in ''|*[!0-9]*) echo "PORT must be a number" >&2; exit 2 ;; esac
[ $((10#$PORT)) -eq 5037 ] && { echo "refusing port 5037" >&2; exit 2; }
ROOT=$(cd "$(dirname "$0")/../../.." && pwd); cd "$ROOT" || exit 2
ADB2=${ADB2:-target/release/adb2}; ADB=${ADB:-adb}; RUNS=${RUNS:-20}
[ "${ADB2#/}" != "$ADB2" ] || ADB2=$ROOT/$ADB2
export SERIAL ADB ANDROID_ADB_SERVER_PORT=$PORT ADB_USB=0 PYTHONDONTWRITEBYTECODE=1
unset ADB_SERVER_SOCKET ANDROID_ADB_SERVER_ADDRESS ANDROID_SERIAL ADB2_JSON
builds() { ps -axo command= | awk '$1 ~ /(^|\/)(cargo|rustc|clippy-driver|cargo-clippy|cargo-nextest|nextest)$/ || $1 ~ /\/target\/.*\/deps\//' | wc -l | tr -d ' '; }
load1() { sysctl -n vm.loadavg | awk '{print $2}'; }
quiet() { [ "$(builds)" = 0 ] && awk -v l="$(load1)" 'BEGIN{exit !(l<8)}'; }
[ -n "${VERIFY_ONLY:-}" ] || quiet || { echo "not quiet: load1 $(load1), $(builds) build/test processes; nothing was timed" >&2; exit 3; }
[ -x "$ADB2" ] || { echo "build first: cargo build --release -p adb2-cli" >&2; exit 2; }

OUT=$ROOT/bench/results/ui-tap/$(date +%Y%m%d-%H%M%S)-$TAG
[ -z "${VERIFY_ONLY:-}" ] || OUT=$(mktemp -d)/verify
mkdir -p "$OUT"/{stock1,adb2a,stock2,adb2b,cmds}
REL_OUT=${OUT#"$ROOT"/}
STATE=$(mktemp -d); export ADB2_STATE_DIR=$STATE
F=/data/local/tmp/adb2-ui-tap-bench-$$.xml
sampler() { while :; do echo "$(date +%s) $(load1) $(builds)"; sleep 1; done; }
sampler > "$OUT/load.samples" & SMP=$!
release() { "$ADB2" -s "$SERIAL" ui release >/dev/null 2>&1; }
cleanup() {
  kill "$SMP" 2>/dev/null
  release
  "$ADB" -s "$SERIAL" shell "rm -f $F" >/dev/null 2>&1
  if [ -s "$STATE/secret" ]; then
    "$ADB" -s "$SERIAL" shell "rm -rf /data/local/tmp/adb2-ui-$(shasum -a 256 "$STATE/secret" | cut -c1-8)" >/dev/null 2>&1
  fi
  rm -rf "$STATE"
  # hyperfine records command lines, and a failure log may name the device
  redact
}
# the result dir is committed to a public repo: no serial, home path or user name
redact() {
  grep -rlE -- "$SERIAL|$ROOT|$HOME" "$OUT" 2>/dev/null | while read -r f; do
    LC_ALL=C sed -i '' -e "s|$SERIAL|<serial>|g" -e "s|$ROOT|<repo>|g" -e "s|$HOME|<home>|g" "$f"
  done
  if grep -rqwF -- "$(id -un)" "$OUT" 2>/dev/null; then echo "PRIVACY: the user name is still in $OUT; do not commit it" >&2; fi
}
trap cleanup EXIT
fail() { echo "VERIFY FAILED: $*" | tee -a "$OUT/FAILED.txt" >&2; exit 6; }

# coordinates of the reset and target nodes (a stock dump); the dialog is opened first on an emulator
if [ -z "${TAP_TEXT:-}" ]; then
  case $SERIAL in emulator-*) ;; *) echo "set TAP_TEXT, RESET_TEXT, TYPE_FIELD for a phone" >&2; exit 2 ;; esac
  release; python3 -I -c "import sys; sys.path.insert(0, 'bench/probes/ui-tap'); import screen; screen.open_dialog()" || fail "open the dialog"
  TAP_TEXT=Automatic RESET_TEXT=Off
  TYPE_FIELD=${TYPE_FIELD-com.android.settings:id/private_dns_mode_provider_hostname}
fi
: "${RESET_TEXT:?}"; TYPE_FIELD=${TYPE_FIELD:-}
xy() { # text -> "x y"
  TEXT=$1 python3 -I -c "import os,sys; sys.path.insert(0, 'bench/probes/ui-tap'); import screen
m = screen.find(screen.dump(), text=os.environ['TEXT'])
assert len(m) == 1, 'need exactly one node with the text'
print(*screen.center(m[0]))"
}
checked() { python3 -I -c "import sys; sys.path.insert(0, 'bench/probes/ui-tap'); import screen; print(','.join(screen.checked()))"; }
field() { FIELD=$TYPE_FIELD python3 -I -c "import os,sys; sys.path.insert(0, 'bench/probes/ui-tap'); import screen
n = screen.find(screen.dump(), resource_id=os.environ['FIELD'])[0]
print('' if n.get('text') == n.get('hint') else n.get('text'))"; }
R=$(xy "$RESET_TEXT") || fail "no reset node"
export TAP_TEXT

mk() { printf '#!/bin/bash\n%s\n' "$2" > "$OUT/cmds/$1.sh"; chmod +x "$OUT/cmds/$1.sh"; }
A="$ADB -s \"\$SERIAL\""
DUMP="$A shell \"uiautomator dump $F >/dev/null\" && X=\$($A exec-out cat $F)"
# stock: dump, parse, tap the centre of the one node with that text
mk stock-tap "$DUMP && B=\$(printf %s \"\$X\" | xmllint --xpath \"string(//node[@text='\$TAP_TEXT']/@bounds)\" -) && IFS='[], ' read -r _ l t _ r b _ <<<\"\$B\" && exec $A shell input tap \$(((l+r)/2)) \$(((t+b)/2))"
mk adb2-tap "exec \"$ADB2\" -s \"\$SERIAL\" ui tap --via agent --text \"\$TAP_TEXT\""
mk reset-tap "exec $A shell input tap $R"
TEXT=adb2-bench-text
# stock: dump, check that a node has input focus, type
mk stock-type "$DUMP && printf %s \"\$X\" | grep -q 'focused=\"true\"' && exec $A shell \"input text '$TEXT'\""
mk adb2-type "exec \"$ADB2\" -s \"\$SERIAL\" ui type --via agent $TEXT"
mk reset-type "exec $A shell 'input keycombination 113 29; input keyevent 67'"

{ echo "date: $(date -u +%FT%TZ)"; echo "serial: <serial>"; echo "port: $PORT"
  case $SERIAL in emulator-*) echo "transport: emulator TCP" ;; *:*) echo "transport: TCP/wifi" ;; *) echo "transport: USB" ;; esac
  echo "adb-sha256: $(shasum -a 256 "$(command -v "$ADB")" | cut -d' ' -f1)"; echo "adb2-sha256: $(shasum -a 256 "$ADB2" | cut -d' ' -f1)"
  echo "git: $(git rev-parse HEAD), $(git status --porcelain -- . ':!bench/results' | wc -l | tr -d ' ') uncommitted paths"
  echo "android: $("$ADB" -s "$SERIAL" shell getprop ro.build.version.release)"; echo "model: $("$ADB" -s "$SERIAL" shell getprop ro.product.model)"
  echo "host: $(sysctl -n machdep.cpu.brand_string), loadavg $(sysctl -n vm.loadavg)"; echo "runs: $RUNS"; } > "$OUT/env.txt"

# --- verify the effect of each command once, both arms (not timed) ---
verify_tap() { # arm
  release; "$OUT/cmds/reset-tap.sh" >/dev/null; before=$(checked)
  [ "$1" = stock ] || "$ADB2" -s "$SERIAL" ui dump >/dev/null
  "$OUT/cmds/$1-tap.sh" >/dev/null || fail "$1-tap failed"
  release; after=$(checked); [ "$before" != "$after" ] || fail "$1-tap changed nothing"
  echo "$1 tap: the checked control changed" >> "$OUT/verify.txt"
}
verify_type() { # arm
  release; "$OUT/cmds/reset-type.sh" >/dev/null; [ -z "$(field)" ] || fail "reset did not clear the field"
  "$OUT/cmds/$1-type.sh" >/dev/null || fail "$1-type failed"
  release; [ "$(field)" = "$TEXT" ] || fail "$1-type: the field does not hold the text"
  echo "$1 type: the field holds the text" >> "$OUT/verify.txt"
}
mark() { echo "$(date +%s) $1 $2 $3" >> "$OUT/marks.txt"; }
HF() { # dir name reset
  mark "$1" "$2" start
  local arm=${1%[12ab]}
  hyperfine -N -w 1 -r "$RUNS" --prepare "$OUT/cmds/$3.sh" --export-json "$REL_OUT/$1/$2.json" --output null -n "$2" "$OUT/cmds/$arm-$2.sh" >> "$OUT/hyperfine.log" 2>&1 \
    || fail "$1 $2: hyperfine (a timed command exited non-zero)"
  mark "$1" "$2" end; python3 -I bench/probes/ui-find/line.py "$REL_OUT/$1/$2.json" "$1 $2"
}
block() { # dir: the case is named tap/type in every block, so compare.py pairs them
  release
  [ "${1#adb2}" = "$1" ] || "$ADB2" -s "$SERIAL" ui dump >/dev/null   # a warm helper: the slot is held for the block
  if [ "$2" = tap ]; then HF "$1" tap reset-tap; else HF "$1" type reset-type; fi
  release
  # the last iteration's effect is still on screen
  if [ "$2" = tap ]; then case ",$(checked)," in *",$TAP_TEXT,"*) ;; *) fail "$1: the last tap did not select the target" ;; esac
  else [ "$(field)" = "$TEXT" ] || fail "$1: the last type did not fill the field"; fi
}
verify_tap stock; verify_tap adb2
[ -n "${VERIFY_ONLY:-}" ] || for d in stock1 adb2a stock2 adb2b; do block "$d" tap; done
if [ -n "$TYPE_FIELD" ]; then
  # focus the field once (on the emulator this needs the provider radio first)
  release
  case $SERIAL in emulator-*) "$ADB" -s "$SERIAL" shell "input tap $(xy 'Private DNS provider hostname')"; sleep 1 ;; esac
  "$ADB" -s "$SERIAL" shell "input tap $(FIELD=$TYPE_FIELD python3 -I -c "import os,sys; sys.path.insert(0, 'bench/probes/ui-tap'); import screen
print(*screen.center(screen.find(screen.dump(), resource_id=os.environ['FIELD'])[0]))")"; sleep 1
  verify_type stock; verify_type adb2
  [ -n "${VERIFY_ONLY:-}" ] || for d in stock1 adb2a stock2 adb2b; do block "$d" type; done
  "$OUT/cmds/reset-type.sh" >/dev/null
fi

if [ -n "${VERIFY_ONLY:-}" ]; then cat "$OUT/verify.txt"; exit 0; fi
# --- gates ---
kill "$SMP" 2>/dev/null
bad=$(python3 -I - "$OUT/marks.txt" "$OUT/load.samples" <<'PY'
import sys
marks = [l.split() for l in open(sys.argv[1])]
samples = [l.split() for l in open(sys.argv[2])]
spans = {}
for t, d, c, edge in marks:
    spans.setdefault((d, c), {})[edge] = int(t)
for (d, c), s in spans.items():
    hit = [x for x in samples if len(x) == 3 and s["start"] <= int(x[0]) <= s["end"] and (float(x[1]) >= 8 or int(x[2]) > 0)]
    if hit:
        print(f"{d}/{c}: {len(hit)} samples with load1 >= 8 or a build (max load1 {max(float(x[1]) for x in hit)})")
PY
)
{
  echo "# ui-tap bench ($TAG)"; echo
  status=VALID
  for p in "stock1 stock2" "adb2a adb2b"; do
    set -- $p
    echo "drift gate $1 vs $2 (15%):"; echo '```'
    python3 -I bench/compare.py "$REL_OUT/$1" "$REL_OUT/$2" --max-drift 15 || status=INVALID
    echo '```'
  done
  if [ -n "$bad" ]; then status=INVALID; echo "load/build gate:"; echo "$bad"; else echo "load/build gate: no sample with load1 >= 8 or a build during any arm"; fi
  echo; echo "**run: $status**"
  for p in "stock1 adb2a" "stock2 adb2b"; do set -- $p; echo; echo "## $1 vs $2"; python3 -I bench/compare.py "$REL_OUT/$1" "$REL_OUT/$2"; done
} > "$OUT/SUMMARY.md"
grep -q '^\*\*run: VALID\*\*' "$OUT/SUMMARY.md" || { mv "$OUT/SUMMARY.md" "$OUT/INVALID.md"; echo "run INVALID: $REL_OUT/INVALID.md" >&2; exit 5; }
redact
if grep -rqE -- "$ROOT|$HOME|$SERIAL" "$OUT" || grep -rqwF -- "$(id -un)" "$OUT"; then echo "private text left in $REL_OUT" >&2; exit 7; fi
echo "results: $REL_OUT"
