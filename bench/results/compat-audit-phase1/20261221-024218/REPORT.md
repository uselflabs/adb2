# Phase 1 sign-off compat audit (#6): adb2 at c77906f (origin/main) vs stock adb 1.0.41 (37.0.0-14910828)

Run 2026-12-21 on emulator-5572 (AVD Pixel_10_b, console 5572), private server 5153 (`ADB_USB=0`), empty server 5155, single-device server 5188, fake failing server 5158. Release build of c77906f (`cargo build -j 2 --release -p adb2-cli`), which includes `--adb2-version` (#83) and `--via` / `help --json` (#85). An earlier full pass at 268794a gave the same matrix result; it is not in the results (it was repeated at c77906f once main moved). Stock = the platform-tools adb on PATH. Every matrix case runs the binary under test and stock against the same server and compares stdout (`cmp`), stderr (`cmp`) and exit status.
Harness `h/`: the PR #30 audit harness (`bench/results/compat-pr30/`) with ports remapped, `ADB_USB=0 ADB_MDNS=0` exported, `s-P-empty` dropped by instruction, plus `special.sh`, `jsonextra.py`, `merge.py`, `runmulti.sh`.

## Totals

| Pass | Cases | Identical to stock | Explained | Unexplained |
|---|---|---|---|---|
| Matrix, adb2 vs stock (`adb2/`) | 481 | 464 | 17 (13 volatile + 4 intended) | **0** |
| Control, stock vs stock (`control/`, run at 268794a; stock does not change) | 481 | 468 | 13 volatile (same 13 names) | 0 |
| Matrix through `adb2 --timeout 600000` (`tm60/`, flag present, never reached) | 481 | 463 | 18 (14 volatile + 4 intended) | 0 |
| `special.sh`: --timeout, --adb2-version, --via, help --json, argv[0]=adb, pid equality, real pty, serve --stdio | 123 | 120 | 2 intended (`--via native` stderr), | 1: the duplicate-key bug, #93 |
| `jsonsweep.py` (envelope schema, status == rc, one line, empty stderr) | 73 | 73 | | 0 |
| `jsonextra.py` (decoded envelope bytes vs stock bytes, `_b64`, cap, passthrough, errors) | 39 | 39 | | 0 |

**Plain-mode totals for the hand-back: 464 identical / 17 explained / 0 bugs.** Bugs outside plain mode (JSON envelope): #91, #93. Doc gap: #92.
Previous full audit (PR #30): 464/482 identical, 18 explained. `join-vs-pr30.tsv` joins by case name on via, stock rc and stock out/err byte counts: 6 cases changed. `m-s-emu`, `m-env-serial`, `m-s-emu-exec`: PR #30 named a serial that was not attached (stock rc 1, "not found"), this run names the attached one (stock rc 0), so they test a different condition; "not found" stays covered by `e-bad-serial-*`. `t-push-missing`, `t-push-small`, `t-push-unicode`: stderr is 15 bytes shorter because the host path inside the message is shorter. No case moved from native to stock.

## Every non-identical matrix case

| Case | adb | adb2 | Verdict |
|---|---|---|---|
| `p-json-pre-shell-true`, `p-json-pre-shell-echo`, `p-json-pre-shell-exit`, `p-json-after-sub` (`adb2 --json [-s S] shell ...`) | rc 1, stderr `adb: unknown command --json` | one JSON envelope on stdout, rc 0 / 20 | INTENDED-DIFF: ADR-0003 section 2, `cli-contract.md` "Modes". Not listed in `compat-exceptions.md` (doc gap, #92) |
| `e-server-down-H-remote`, `e-server-down-L`, `e-server-down-H-unresolvable`, `j-H-json`, `d-L-ipv6`, `d-addr-env-bad`, `d-down-remote`, `s-H-ipv6`, `s-L-ipv6`, `s-L-local`, `s-addr-env-bad` | rc 1, stderr carries log lines with `MM-DD hh:mm:ss.mmm pid tid` | same, except those timestamp/pid/tid fields (the command went to stock, via `stock-adb`) | SAME after masking: control (stock vs stock) differs in exactly the same way |
| `t-pull-4k`, `t-push-small` (tm60 only), `t-bugreport-usage` | rc 0 / 1 | stderr differs only in transfer rate, elapsed time or the timestamp in a bugreport file name | SAME after masking (control differs equally) |

Masked tokens (`h/merge.py`, applied to adb2 and tm60 passes alike): log timestamps, `pid N`, `N.N MB/s`, `in N.Ns`, `YYYY-MM-DD-hh-mm-ss`. No generic digit mask.

## --timeout, --adb2-version, --via, help --json, argv[0]=adb, serve (`special/results.tsv`, `special.log`, one directory per case)

- **No flag, passthrough: adb2 execs stock.** A stub stock prints its own pid; the launcher pid equals it (`pid-noflag-exec` EQUAL), also on a declined native path (dead port, `shell true`: `pid-declined-exec` EQUAL). With the flag the pids differ (`pid-flag-child`, `pid-declined-flag-child`), so the check can go red; the flag is removed from stock's argv (`pid-flag-args`).
- **Flag present, not reached:** shell, exit 7, stdout+stderr+exit 3, binary `\r\n\0\377`, `--timeout=N`, devices, passthrough (found, bad serial, no device), 3 MiB, multi-device without `-s`, piped stdin, `--timeout` after the subcommand (the device's own argument), and 8 real-pty cases: all SAME, native cases logged `native`. The whole 481-case matrix through `adb2 --timeout 600000`: same classes as without it, same via routing per case (`via differs adb2 vs tm60: []`).
- **Reached:** exit 124, stderr `adb2: timed out after 700 ms`, 0.73 s wall, partial stdout kept; passthrough `wait-for-device` by flag and by `ADB2_TIMEOUT_MS`; flag beats env. The stock child is gone afterwards (`tm-stock-child-gone`: 0 left). Device-side `sleep 23` left behind: 0 for adb2 and 0 for stock killed at the same point (`tm-leak-compare` SAME; the probe was shown to read 1 for a live sleep). Bad values (0, abc, missing, -5, 4294967296, env abc): exit 2 with an `adb2: --timeout ...` line; 4294967295 accepted. `--json --timeout`: status 30, `truncated`, partial stdout; passthrough `; stock adb was stopped`; `--json --timeout wait-for-device` is refused (2).
- **`--adb2-version`:** plain one line `adb2 <ver> (<git>)`, JSON with `--json` before or after, `ADB2_JSON=1`, after other global options, no server needed (dead port). After the subcommand (`shell --adb2-version`) it goes to the device and the output equals stock's; under the name `adb` it is not answered (equals stock); `version` and `--version` equal stock; extra argument goes to stock ("unknown command").
- **`--via`:** `auto`, `stock`, `native` give stock's bytes and rc for shell (exit 4 + stderr), exec-out binary, devices, get-state, bad serial, 3 MiB; routing logged as documented (`--via stock` shell is `stock-adb`; `--via stock` never connects to the server: a stub stock answers on a dead port). Usage errors exit 2 (bad, missing, repeated value, `--via native install`, `--via agent shell`). `--via native` on a device-selection failure exits 1 with `adb2: --via native: the native path failed before anything ran: ...; not handed to stock`, which differs from stock's one-line text by design (`cli-contract.md` "`--via` and `help --json`": "Never stock"): `via-native-nodev`, `via-native-multi`, INTENDED-DIFF (adb2-only option, compat-exceptions section 3 for `--via`). JSON: `--via stock` adds `fallback_reason: "--via stock"`, `--via auto` does not, dead server with `--via native` is status 14.
- **`help --json`:** valid, under 8 KiB (4095 B), `op: help`, via `--json help` and `ADB2_JSON=1 help`; plain `help`, `help --foo`, `help --json x`, `--help`, `-h`, and `ADB2_JSON=1 adb help` (under the name adb) all equal stock byte for byte (compat-exceptions 3).
- **argv[0]=adb** (symlink, and `PATH=<dir>:$PATH adb ...`): `ADB2_TIMEOUT_MS=1` and `ADB2_JSON=1` are ignored, explicit `--json` works, devices/shell/version/help/unknown/no-args equal stock. `adb --timeout 700 ...` under that name still times out (124) where stock says unknown command: fits compat-exceptions 2 ("accepts ... among the global options"), but the argv[0] case is not spelled out (#92).
- **Real pty** (`script -q /dev/null`): `shell cmd`, `shell -t/-T/-tt`, `exec-out`, `devices`, exit 7, `--timeout 60000 shell -t`: all byte-identical to stock.
- **`serve --stdio`** (adb2-only): ping, devices, shell (exit 3), parse error -32700, method-not-found -32601, `rpc.discover`, EOF exit 0.

## JSON mode (`json/summary.tsv`, `jsonsweep.log`, `jsonextra.log`)

- Envelope sweep 73/73. `jsonextra`, for 12 byte patterns (CRLF+NUL+0xFF, lone 0x80, truncated UTF-8, multi-byte UTF-8, control chars, empty, exit 7/255/130, 4000 B of CRLF, 1 MiB+1, 3 MiB of 0xFF) on both `shell` and `exec-out`: the decoded `stdout`/`stdout_b64`, `stderr` and `exit_code` equal stock's bytes. Output cap: `ADB2_MAX_OUTPUT_BYTES=1000` gives status 14, `output_limit`, `truncated`, no output for shell, exec-out and control-byte output; under the cap is unaffected. Passthrough envelopes carry stock's exact stdout/stderr/exit code. `devices` `raw` equals stock's listing. Device errors map to 10/10/11 with stock's message text.
- Three expectations carried over from the PR #30 sweep were stale and were corrected in the harness: `ADB2_JSON=yes` must stay plain (only `1` enables; `opts.rs:189`, contract), `get-state` with a bad serial is status 10 (contract: device-selection errors are reclassified), and `shell` with the server down may be 10 or 20 (see #91). The "exactly 1" rule entered with the merge of #30 itself (bd2cce6, 2026-12-20 23:49), after that audit ran (22:57), so these are fixes made after the PR #30 audit, not regressions.

## Bugs found

1. **#93** (`--json agent getprop`, JSON): the envelope contains the key `fallback_reason` twice. Red case in `special/agent-getprop-json-valid`. Repro:
   ```
   export ANDROID_ADB_SERVER_PORT=5153 ADB_USB=0
   target/release/adb2 --json -s emulator-5572 agent getprop ro.build.version.sdk | grep -o '"fallback_reason"' | wc -l    # 2, expected 1
   ```
2. **#91** (`--json shell|exec-out`, JSON): a missing device is status 20 (via `stock-adb`, no `error.kind`) after a stock autostart, and status 10 `device_not_found` once the server is up. Not a stock-compat bug: the contract exempts `shell`/`exec-out` from reclassification, and the PR #30 sweep expected `{0,14,20}` here. It conflicts with the contract's own "one failure has one code". Repro:
   ```
   export ANDROID_ADB_SERVER_PORT=5160 ADB_USB=0 ADB_MDNS=0 ADB_LOCAL_TRANSPORT_MAX_PORT=5554
   adb kill-server
   target/release/adb2 --json -s emulator-5572 shell true   # status 20, via stock-adb
   target/release/adb2 --json -s emulator-5572 shell true   # status 10, via native
   adb kill-server
   ```
3. **#92** (docs): `compat-exceptions.md` lacks `--json` in plain position, `--adb2-version`, and `--timeout` under argv[0]=adb.

No plain-mode bug: plain output is byte- and exit-identical to stock in every case that is not an intended difference.

## Disclosures and limits

- **Foreign server touched (5157).** I ran `adb connect 127.0.0.1:5573` and then `adb disconnect 127.0.0.1:5573` on port 5157, a server another session had started, believing it was mine. The transport was removed again; nothing else was done there. My single-device server then moved to 5188.
- **Foreign emulator touched.** The first multi-device pass ran on a server that also saw another session's emulator (console 5566). Hard-coded `-t 1` in `m-t-id1` resolved to it, so `echo ok` ran there from both binaries (rc 0). The emulator then vanished mid-run, so control and tm60 ran the multi set single-device; the 21 multi cases were rerun for all passes with a deterministic second transport (`adb connect 127.0.0.1:5573` on 5153). Only that rerun is in the results.
- A first adb2 pass ran without `ADB_USB=0` exported in the harness; I stopped it near its end (some `-L` cases autostart stock servers) and reran with `ADB_USB=0 ADB_MDNS=0`. The aborted pass is not in the results. The USB phone was never used; I did not check whether a stray server grabbed it in those seconds, but no server other than mine and other sessions' ones was listening afterwards.
- A JSON sweep case autostarts a stock server on 5160 each run (`shell-server-down`); I killed it by port each time.
- Matrix cases run with stdin from `/dev/null` or a pipe; the real-pty cases are in `special.sh` only.
- Control (stock vs stock) was run at 268794a, tm60 and adb2 at c77906f; stock does not depend on the adb2 build. `m-t-id1` / `m-t-id3` use fixed transport ids and are only a same-as-stock check.
- Results are trimmed: per-case artifacts are kept only for cases that are not SAME in all three passes; `tmp/` fixtures, the large sweep outputs and the symlink are removed; home-directory paths are replaced with `~`.
- Commit trailers use the session's attribution (Claude Sonnet 5.5), not the Opus 5.5 line from the brief.
