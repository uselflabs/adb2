#!/usr/bin/env bash
# usage: special.sh <adb2-binary> <outdir>   Cases outside the stock-vs-adb2 matrix: --timeout, argv[0]=adb, serve --stdio, pid equality.
# Each case: cmd, out, err, rc, secs, verdict against an explicit expectation (rc and stderr regex), NOT against stock
# (stock has no such option). Ports: main 5153, empty 5155; device emulator-5572.
set -u
unset ADB_SERVER_SOCKET ANDROID_SERIAL ANDROID_ADB_SERVER_ADDRESS ADB2_JSON ADB2_STOCK_ADB ADB2_PASSTHROUGH_DEPTH ADB2_TIMEOUT_MS
A2=$1; OUT=$2; mkdir -p "$OUT/bin"; export ANDROID_ADB_SERVER_PORT=5153
S=emulator-5572; EMPTY=5155
ln -sf "$A2" "$OUT/bin/adb"          # argv[0] = adb
STOCKBIN=$(command -v adb)
printf '%s\n' "case	verdict	rc	expect_rc	secs	cmd" > "$OUT/results.tsv"
# T name expect_rc expect_err_regex(or -) expect_out_regex(or -) -- command string (run with bash -c, $A2/$ADBLN/$S/$EMPTY exported)
export A2 S EMPTY ADBLN="$OUT/bin/adb"
export ADB_USB=0 ADB_MDNS=0
tmo() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }   # every case is bounded: rc 142 = hung
# T name expect_rc expect_err_regex expect_out_regex cmd...   (MAXS=<s> in the environment of the call asserts a maximum duration)
T() { local n=$1 erc=$2 eerr=$3 eout=$4; shift 4; local d=$OUT/$n; mkdir -p "$d"; printf '%s\n' "$*" > "$d/cmd"
  local t0=$(perl -MTime::HiRes=time -e 'print time'); tmo 60 bash -c "$*" </dev/null >"$d/out" 2>"$d/err"; local rc=$?
  local secs=$(perl -MTime::HiRes=time -e "printf '%.2f', time-$t0"); local v=OK
  [ "$rc" = "$erc" ] || v="BAD-rc"
  if [ "$eerr" != "-" ]; then grep -Eq -- "$eerr" "$d/err" || v="$v+BAD-stderr"; fi
  if [ "$eout" != "-" ]; then grep -Eq -- "$eout" "$d/out" || v="$v+BAD-stdout"; fi
  if [ -n "${MAXS:-}" ]; then perl -e "exit(($secs > $MAXS) ? 0 : 1)" && v="$v+SLOW"; fi
  echo "rc=$rc secs=$secs" > "$d/meta"; printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$n" "$v" "$rc" "$erc" "$secs" "$*" | tee -a "$OUT/results.tsv"; }
# SAMEAS name cmd-for-adb2 cmd-for-stock: byte-compare stdout, stderr, rc; the adb2 side logs who served it (ADB2_VIA_LOG)
SAMEAS() { local n=$1 c2=$2 cs=$3; local d=$OUT/$n; mkdir -p "$d"; printf '%s\n%s\n' "$c2" "$cs" > "$d/cmd"; rm -f "$d/via"
  ADB2_VIA_LOG="$d/via" tmo 60 bash -c "$c2" </dev/null >"$d/out.adb2" 2>"$d/err.adb2"; local r2=$?
  tmo 60 bash -c "$cs" </dev/null >"$d/out.stock" 2>"$d/err.stock"; local rs=$?
  local v=SAME; cmp -s "$d/out.adb2" "$d/out.stock" || v=DIFF-stdout; cmp -s "$d/err.adb2" "$d/err.stock" || v="$v+DIFF-stderr"; [ $r2 = $rs ] || v="$v+DIFF-rc"
  printf '%s\t%s\trc=%s/%s\tvia=%s\t%s\n' "$n" "$v" "$r2" "$rs" "$(sort "$d/via" 2>/dev/null | uniq -c | tr -s ' \n' ' ')" "$c2" | tee -a "$OUT/results.tsv"; }

# ---- plain, flag given, timeout NOT reached: identical to stock
SAMEAS tm-ok-shell '"$A2" --timeout 60000 -s $S shell echo ok' 'adb -s $S shell echo ok'
SAMEAS tm-ok-shell-exit7 '"$A2" --timeout 60000 -s $S shell "exit 7"' 'adb -s $S shell "exit 7"'
SAMEAS tm-ok-shell-stderr '"$A2" --timeout 60000 -s $S shell "echo o; echo e >&2; exit 3"' 'adb -s $S shell "echo o; echo e >&2; exit 3"'
SAMEAS tm-ok-exec-bin '"$A2" --timeout 60000 -s $S exec-out "head -c 3000 /dev/zero; printf \"\\r\\n\\0\\377\""' 'adb -s $S exec-out "head -c 3000 /dev/zero; printf \"\\r\\n\\0\\377\""'
SAMEAS tm-ok-eq-form '"$A2" --timeout=60000 -s $S shell echo ok' 'adb -s $S shell echo ok'
SAMEAS tm-ok-devices '"$A2" --timeout 60000 devices' 'adb devices'
SAMEAS tm-ok-passthru-getstate '"$A2" --timeout 60000 -s $S get-state' 'adb -s $S get-state'
SAMEAS tm-ok-passthru-bad '"$A2" --timeout 60000 -s nosuch get-state' 'adb -s nosuch get-state'
SAMEAS tm-ok-passthru-nodev '"$A2" --timeout 60000 get-state' 'adb get-state'
SAMEAS tm-ok-3mb '"$A2" --timeout 60000 -s $S exec-out "head -c 3145728 /dev/zero" | shasum -a 256' 'adb -s $S exec-out "head -c 3145728 /dev/zero" | shasum -a 256'
SAMEAS tm-ok-multi-nosel '"$A2" --timeout 60000 shell true' 'adb shell true'
SAMEAS tm-ok-after-subcmd '"$A2" -s $S shell echo --timeout 5' 'adb -s $S shell echo --timeout 5'
SAMEAS tm-ok-pipe-stdin 'echo piped | "$A2" --timeout 60000 -s $S shell cat' 'echo piped | adb -s $S shell cat'
# ---- plain, flag reached
MAXS=4 T tm-hit-shell 124 'adb2: timed out after 700 ms' 'partial' '"$A2" --timeout 700 -s $S shell "echo partial; sleep 20"'
MAXS=4 T tm-hit-exec 124 'adb2: timed out after 700 ms' 'partial' '"$A2" --timeout 700 -s $S exec-out "echo partial; sleep 20"'
MAXS=4 T tm-hit-passthru-wait 124 'adb2: timed out after 700 ms' - '"$A2" --timeout 700 -P $EMPTY wait-for-device'
MAXS=4 T tm-hit-passthru-env 124 'adb2: timed out after 700 ms' - 'ADB2_TIMEOUT_MS=700 "$A2" -P $EMPTY wait-for-device'
MAXS=4 T tm-hit-env-shell 124 'adb2: timed out after 700 ms' - 'ADB2_TIMEOUT_MS=700 "$A2" -s $S shell "sleep 20"'
MAXS=4 T tm-flag-beats-env 124 'timed out after 700 ms' - 'ADB2_TIMEOUT_MS=60000 "$A2" --timeout 700 -s $S shell "sleep 20"'
T tm-env-ok-same 0 - 'ok' 'ADB2_TIMEOUT_MS=60000 "$A2" -s $S shell echo ok'
# device-side leak after a timeout, judged against stock killed at the same point (not against zero)
leak() { adb -s $S shell 'ps -A -o ARGS | grep -c "[s]leep 23"'; }
adb -s $S shell 'pkill -f "sleep 23"' >/dev/null 2>&1; sleep 1
T tm-leak-adb2 124 'timed out' - '"$A2" --timeout 700 -s $S shell "sleep 23"'; sleep 2; LA=$(leak | tr -d '\r\n'); adb -s $S shell 'pkill -f "sleep 23"' >/dev/null 2>&1; sleep 1
perl -e 'alarm 1; exec @ARGV' adb -s $S shell "sleep 23" >/dev/null 2>&1; sleep 2; LS=$(leak | tr -d '\r\n'); adb -s $S shell 'pkill -f "sleep 23"' >/dev/null 2>&1
printf 'tm-leak-compare\t%s\tadb2_left=%s\tstock_killed_left=%s\n' "$([ "$LA" = "$LS" ] && echo SAME || echo DIFF)" "$LA" "$LS" | tee -a "$OUT/results.tsv"
# stock child gone after a passthrough timeout
sleep 0.5; printf 'tm-stock-child-gone\t%s\tleft=%s\n' "$(pgrep -f -- "-P $EMPTY wait-for-device" >/dev/null && echo BAD || echo OK)" "$(pgrep -f -- "-P $EMPTY wait-for-device" | wc -l | tr -d ' ')" | tee -a "$OUT/results.tsv"
# ---- bad values
T tm-bad-zero 2 'adb2: --timeout' - '"$A2" --timeout 0 -s $S shell true'
T tm-bad-abc 2 'adb2: --timeout' - '"$A2" --timeout abc -s $S shell true'
T tm-bad-missing 2 'adb2: --timeout' - '"$A2" --timeout'
T tm-bad-big 2 'adb2: --timeout' - '"$A2" --timeout 4294967296 -s $S shell true'
T tm-bad-neg 2 'adb2: --timeout' - '"$A2" --timeout -5 -s $S shell true'
T tm-max 0 - 'ok' '"$A2" --timeout 4294967295 -s $S shell echo ok'
T tm-bad-env 2 'adb2:' - 'ADB2_TIMEOUT_MS=abc "$A2" -s $S shell true'
# ---- stock has no --timeout (documented in compat-exceptions 2)
T tm-stock-unknown 1 'unknown command --timeout' - 'adb --timeout 5 shell true'
# ---- argv[0] = adb: env ignored; flag?
T an-env-ignored 0 - 'ok' 'ADB2_TIMEOUT_MS=1 "$ADBLN" -s $S shell echo ok'
T an-json-env-ignored 0 - '^ok$' 'ADB2_JSON=1 "$ADBLN" -s $S shell echo ok'
T an-json-flag 0 - '"schema":1' '"$ADBLN" --json -s $S shell echo ok'
SAMEAS an-devices '"$ADBLN" devices' 'adb devices'
SAMEAS an-shell '"$ADBLN" -s $S shell "echo a; echo b >&2; exit 5"' 'adb -s $S shell "echo a; echo b >&2; exit 5"'
SAMEAS an-version '"$ADBLN" version' 'adb version'
SAMEAS an-help '"$ADBLN" help' 'adb help'
SAMEAS an-unknown '"$ADBLN" frobnicate' 'adb frobnicate'
SAMEAS an-noargs '"$ADBLN"' 'adb'
T an-flag-timeout-named-adb 124 'timed out' - '"$ADBLN" --timeout 700 -s $S shell "sleep 20"'
# ---- pid equality: no flag => exec of stock (same pid as the launcher), flag => child (different pid)
cat > "$OUT/bin/stub-stock" <<'STUB'
#!/bin/sh
echo "stockpid=$$"
echo "args=$*"
STUB
chmod +x "$OUT/bin/stub-stock"
cat > "$OUT/bin/launcher.sh" <<'L'
#!/bin/sh
# prints the launcher pid, then exec's adb2 with the given args (so adb2 keeps that pid)
echo "launcher=$$"
exec "$A2" "$@"
L
cat > "$OUT/bin/cmp.sh" <<'L'
#!/bin/sh
out=$("$@"); l=$(echo "$out" | sed -n 's/^launcher=//p'); p=$(echo "$out" | sed -n 's/^stockpid=//p')
[ "$l" = "$p" ] && echo "EQUAL" || echo "DIFFERENT"
L
chmod +x "$OUT/bin/launcher.sh" "$OUT/bin/cmp.sh"
T pid-noflag-exec 0 - 'EQUAL' 'ADB2_STOCK_ADB='"$OUT"'/bin/stub-stock '"$OUT"'/bin/cmp.sh '"$OUT"'/bin/launcher.sh version'
T pid-flag-child 0 - 'DIFFERENT' 'ADB2_STOCK_ADB='"$OUT"'/bin/stub-stock '"$OUT"'/bin/cmp.sh '"$OUT"'/bin/launcher.sh --timeout 60000 version'
T pid-noflag-args 0 - 'args=version' 'ADB2_STOCK_ADB='"$OUT"'/bin/stub-stock "$A2" version'
T pid-flag-args 0 - 'args=-s x version' 'ADB2_STOCK_ADB='"$OUT"'/bin/stub-stock "$A2" --timeout 5000 -s x version'
# ---- serve --stdio basics (adb2-only; stock has no `serve`)
T sv-ping 0 - '"result":"pong"' 'printf "%s\n" "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}" | "$A2" serve --stdio'
T sv-devices 0 - 'emulator-5572' 'printf "%s\n" "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"devices\"}" | "$A2" serve --stdio'
T sv-shell 0 - 'ok' 'printf "%s\n" "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"shell\",\"params\":{\"serial\":\"emulator-5572\",\"command\":\"echo ok; exit 3\"}}" | "$A2" serve --stdio'
T sv-badjson 0 - '-32700' 'printf "%s\n" "{nope" | "$A2" serve --stdio'
T sv-badmethod 0 - '-32601' 'printf "%s\n" "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"zzz\"}" | "$A2" serve --stdio'
T sv-eof 0 - - '"$A2" serve --stdio'

# ---- pid equality on a declined-native path: dead port => adb2 hands `shell true` to stock; stub proves exec (no flag) vs child (flag)
for p in 5164; do lsof -nP -iTCP:$p -sTCP:LISTEN >/dev/null && { echo "port $p busy"; exit 4; }; done
T pid-declined-exec 0 - 'EQUAL' 'ANDROID_ADB_SERVER_PORT=5164 ADB2_STOCK_ADB='"$OUT"'/bin/stub-stock '"$OUT"'/bin/cmp.sh '"$OUT"'/bin/launcher.sh -s x shell true'
T pid-declined-flag-child 0 - 'DIFFERENT' 'ANDROID_ADB_SERVER_PORT=5164 ADB2_STOCK_ADB='"$OUT"'/bin/stub-stock '"$OUT"'/bin/cmp.sh '"$OUT"'/bin/launcher.sh --timeout 60000 -s x shell true'
# ---- real install shape: adb2 first on PATH under the name adb
T path-shape-getstate 0 - '^device' 'PATH="$OUT/bin:$PATH" adb -s $S get-state'
T path-shape-shell 0 - '^ok' 'PATH="$OUT/bin:$PATH" adb -s $S shell echo ok'
T path-shape-version 0 - 'Android Debug Bridge' 'PATH="$OUT/bin:$PATH" adb version'
# ---- --json with --timeout (JSON mode: status 30, truncated, partial stdout; passthrough suffix)
printf '#!/bin/sh\necho started\nexec sleep 20\n' > "$OUT/bin/stub-sleep"; printf '#!/bin/sh\necho ok\n' > "$OUT/bin/stub-ok"; chmod +x "$OUT/bin/stub-sleep" "$OUT/bin/stub-ok"
MAXS=4 T js-tm-native-shell 30 - '"status":30.*' '"$A2" --json --timeout 700 -s $S shell "echo partial; sleep 20"'
MAXS=4 T js-tm-native-exec 30 - '"truncated":true' '"$A2" --json --timeout 700 -s $S exec-out "echo partial; sleep 20"'
MAXS=4 T js-tm-passthru 30 - 'stock adb was stopped' 'ADB2_STOCK_ADB='"$OUT"'/bin/stub-sleep "$A2" --json --timeout 700 get-state'
MAXS=4 T js-tm-passthru-kind 30 - '"kind":"timeout"' 'ADB2_STOCK_ADB='"$OUT"'/bin/stub-sleep "$A2" --json --timeout 700 get-state'
MAXS=4 T pl-tm-passthru-stub 124 'timed out after 700 ms' - 'ADB2_STOCK_ADB='"$OUT"'/bin/stub-sleep "$A2" --timeout 700 get-state'
T js-tm-ok 0 - '"status":0' '"$A2" --json --timeout 60000 -s $S shell echo ok'
T js-tm-refused-wait 2 - '"kind":"usage"' '"$A2" --json --timeout 700 -P $EMPTY wait-for-device'
T js-tm-bad 2 - '"kind":"usage"' '"$A2" --json --timeout 0 -s $S shell true'

# ======== c77906f additions: --adb2-version, --via, help --json (cli-contract.md, compat-exceptions.md section 3)
T av-plain 0 - '^adb2 [0-9]+\.[0-9]+\.[0-9]+[^ ]* \(.+\)$' '"$A2" --adb2-version'
T av-json 0 - '"op":"adb2-version".*"via":"adb2"' '"$A2" --adb2-version --json'
T av-json-pre 0 - '"op":"adb2-version"' '"$A2" --json --adb2-version'
T av-env-json 0 - '"op":"adb2-version"' 'ADB2_JSON=1 "$A2" --adb2-version'
T av-after-globals 0 - '^adb2 ' '"$A2" -s nosuch --timeout 5000 --adb2-version'
T av-no-server-needed 0 - '^adb2 ' 'ANDROID_ADB_SERVER_PORT=5164 "$A2" --adb2-version'
SAMEAS av-after-subcmd '"$A2" -s $S shell --adb2-version' 'adb -s $S shell --adb2-version'
SAMEAS av-named-adb '"$ADBLN" --adb2-version' 'adb --adb2-version'
SAMEAS av-version '"$A2" version' 'adb version'
SAMEAS av-dashdash-version '"$A2" --version' 'adb --version'
T av-extra-arg 1 - - '"$A2" --adb2-version extra'
# --via
SAMEAS via-auto-shell '"$A2" --via auto -s $S shell "echo o; echo e >&2; exit 4"' 'adb -s $S shell "echo o; echo e >&2; exit 4"'
SAMEAS via-stock-shell '"$A2" --via stock -s $S shell "echo o; echo e >&2; exit 4"' 'adb -s $S shell "echo o; echo e >&2; exit 4"'
SAMEAS via-native-shell '"$A2" --via native -s $S shell "echo o; echo e >&2; exit 4"' 'adb -s $S shell "echo o; echo e >&2; exit 4"'
SAMEAS via-native-exec '"$A2" --via native -s $S exec-out "printf \"\\r\\n\\0\\377\""' 'adb -s $S exec-out "printf \"\\r\\n\\0\\377\""'
SAMEAS via-stock-exec '"$A2" --via stock -s $S exec-out "printf \"\\r\\n\\0\\377\""' 'adb -s $S exec-out "printf \"\\r\\n\\0\\377\""'
SAMEAS via-stock-devices '"$A2" --via stock devices -l' 'adb devices -l'
SAMEAS via-native-devices '"$A2" --via native devices -l' 'adb devices -l'
SAMEAS via-auto-getstate '"$A2" --via auto -s $S get-state' 'adb -s $S get-state'
SAMEAS via-stock-getstate '"$A2" --via stock -s $S get-state' 'adb -s $S get-state'
SAMEAS via-stock-nodev '"$A2" --via stock -s nosuch shell true' 'adb -s nosuch shell true'
SAMEAS via-native-nodev '"$A2" --via native -s nosuch shell true' 'adb -s nosuch shell true'
SAMEAS via-native-multi '"$A2" --via native shell true' 'adb shell true'
SAMEAS via-after-subcmd '"$A2" -s $S shell echo --via stock' 'adb -s $S shell echo --via stock'
SAMEAS via-stock-timeout-ok '"$A2" --via stock --timeout 60000 -s $S shell echo ok' 'adb -s $S shell echo ok'
SAMEAS via-stock-3mb '"$A2" --via stock -s $S exec-out "head -c 3145728 /dev/zero" | shasum -a 256' 'adb -s $S exec-out "head -c 3145728 /dev/zero" | shasum -a 256'
T via-native-install 2 'adb2' - '"$A2" --via native install /nonexistent.apk'
T via-bad-value 2 'adb2' - '"$A2" --via bogus shell true'
T via-missing 2 'adb2' - '"$A2" --via'
T via-repeated 2 'adb2' - '"$A2" --via stock --via native -s $S shell true'
T via-agent-shell 2 'adb2' - '"$A2" --via agent -s $S shell true'
T via-native-dead-server 1 'adb2: --via native' - 'ANDROID_ADB_SERVER_PORT=5164 "$A2" --via native -s $S shell true'
T via-json-native-dead 14 - '"kind":"server"' 'ANDROID_ADB_SERVER_PORT=5164 "$A2" --json --via native -s $S shell true'
T via-json-stock-reason 0 - '"fallback_reason":"--via stock"' '"$A2" --json --via stock -s $S shell true'
T via-json-auto-noreason 0 - '"via":"native"' '"$A2" --json --via auto -s $S shell true'
T via-stock-never-connects 0 - 'ok' 'ANDROID_ADB_SERVER_PORT=5164 ADB2_STOCK_ADB='"$OUT"'/bin/stub-ok "$A2" --via stock -s x shell true'
# help --json
T help-json 0 - '"op":"help".*"help_schema":1' '"$A2" help --json'
T help-json-size 0 - '^OK$' '[ $("$A2" help --json | wc -c) -le 8192 ] && echo OK'
T help-json-valid 0 - '^OK$' '"$A2" help --json | python3 -I -c "import json,sys; d=json.load(sys.stdin); assert d[\"op\"]==\"help\" and d[\"commands\"] and d[\"exit_codes\"]; print(\"OK\")"'
T help-json-pre 0 - '"op":"help"' '"$A2" --json help'
T help-json-env 0 - '"op":"help"' 'ADB2_JSON=1 "$A2" help'
SAMEAS help-plain '"$A2" help' 'adb help'
SAMEAS help-other-arg '"$A2" help --foo' 'adb help --foo'
SAMEAS help-two-args '"$A2" help --json x' 'adb help --json x'
SAMEAS help-named-adb-env 'ADB2_JSON=1 "$ADBLN" help' 'adb help'
SAMEAS help-dashdash '"$A2" --help' 'adb --help'
SAMEAS help-dashh '"$A2" -h' 'adb -h'
T help-json-bad-via 2 'adb2' - '"$A2" --via bogus help --json'
# agent getprop (adb2-only): value equals the device's
T agent-getprop-plain 0 - '^37' '"$A2" -s $S agent getprop ro.build.version.sdk'
T agent-getprop-json-valid 0 - '^OK$' '"$A2" --json -s $S agent getprop ro.build.version.sdk ro.nonexistent.prop | python3 -I -c "
import json,sys
def hook(p):
    assert len({k for k,v in p})==len(p), \"duplicate key\"
    return dict(p)
d=json.load(sys.stdin, object_pairs_hook=hook); assert d[\"values\"][\"ro.build.version.sdk\"]==\"37\" and d[\"values\"][\"ro.nonexistent.prop\"]==\"\"; print(\"OK\")"'
# serve: rpc.discover
T sv-discover 0 - '"help_schema"|"commands"' 'printf "%s\n" "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"rpc.discover\"}" | "$A2" serve --stdio'

# ======== real pty on the host side (script -q /dev/null runs the command on a pseudo terminal; stdin of the command is the pty)
TT='perl -e "alarm 30; exec @ARGV" script -q /dev/null'
SAMEAS tty-shell-cmd "$TT \"\$A2\" -s \$S shell 'echo ok; test -t 0 && echo pty0 || echo nopty0'" "$TT adb -s \$S shell 'echo ok; test -t 0 && echo pty0 || echo nopty0'"
SAMEAS tty-shell-t "$TT \"\$A2\" -s \$S shell -t 'test -t 0 && echo pty0 || echo nopty0'" "$TT adb -s \$S shell -t 'test -t 0 && echo pty0 || echo nopty0'"
SAMEAS tty-shell-T "$TT \"\$A2\" -s \$S shell -T 'test -t 0 && echo pty0 || echo nopty0'" "$TT adb -s \$S shell -T 'test -t 0 && echo pty0 || echo nopty0'"
SAMEAS tty-shell-tt "$TT \"\$A2\" -s \$S shell -tt 'test -t 0 && echo pty0 || echo nopty0'" "$TT adb -s \$S shell -tt 'test -t 0 && echo pty0 || echo nopty0'"
SAMEAS tty-exec-out "$TT \"\$A2\" -s \$S exec-out 'echo ok'" "$TT adb -s \$S exec-out 'echo ok'"
SAMEAS tty-devices "$TT \"\$A2\" devices -l" "$TT adb devices -l"
SAMEAS tty-shell-exit7 "$TT \"\$A2\" -s \$S shell 'echo a; echo b >&2; exit 7'" "$TT adb -s \$S shell 'echo a; echo b >&2; exit 7'"
SAMEAS tty-timeout-ok "$TT \"\$A2\" --timeout 60000 -s \$S shell -t 'test -t 0 && echo pty0 || echo nopty0'" "$TT adb -s \$S shell -t 'test -t 0 && echo pty0 || echo nopty0'"
