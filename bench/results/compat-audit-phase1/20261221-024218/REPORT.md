# Phase 1 sign-off compat audit (#6): adb2 at 268794a vs stock adb 1.0.41 (37.0.0-14910828)

Run 2026-12-21 on emulator-5572 (AVD Pixel_10_b, console 5572), private server 5153 (`ADB_USB=0`), empty server 5155, single-device server 5188, fake failing server 5158. Release build of origin/main 268794a (`cargo build -j 2 --release -p adb2-cli`). Stock = the platform-tools adb on PATH. Every case runs the binary under test and stock against the same server and compares stdout (`cmp`), stderr (`cmp`) and exit status. Harness: `h/` (the PR #30 audit harness, `bench/results/compat-pr30/`, with ports remapped, `ADB_USB=0 ADB_MDNS=0` exported, `s-P-empty` dropped by instruction, plus `special.sh`, `jsonextra.py`, `merge.py`).

## Totals

| Pass | Cases | Identical to stock | Explained | Unexplained |
|---|---|---|---|---|
| Matrix, adb2 vs stock (`adb2/`) | 481 | 464 | 17 (13 volatile + 4 intended) | **0** |
| Control, stock vs stock (`control/`) | 481 | 468 | 13 volatile | 0 |
| Matrix through `adb2 --timeout 600000` (`tm60/`, flag present, never reached) | 481 | 463 | 18 (14 volatile + 4 intended) | 0 |
| `special.sh`: --timeout, argv[0]=adb, pid equality, serve --stdio, --json --timeout | 64 | 64 (44 expectation checks OK, 20 byte-compares SAME) | 0 | 0 |
| `jsonsweep.py` (envelope schema, status == rc, one line, empty stderr) | 73 | 73 | | 0 (2 stale expectations in the sweep itself fixed, see below) |
| `jsonextra.py` (decoded envelope bytes vs stock bytes, `_b64`, cap, passthrough, errors) | 39 | 39 | | 0 |

Previous full audit (PR #30, `bench/results/compat-pr30/`): 464/482 identical, 18 explained. Now 464/481 identical (`s-P-empty` skipped by instruction), the explained set is the same 17 names plus `t-pull-small`, which no longer differs. Native/stock routing versus PR #30 (via log, joined by case name): 2 cases moved stock-adb to native (`m-s-emu`, `m-env-serial`: PR #30 named a serial that was not attached, this run names the attached one), none moved native to stock. All still SAME.
`--adb2-version`: not on main (`grep -rn adb2-version crates docs` finds nothing), skipped.

## Every non-identical matrix case

| Case | adb | adb2 | Verdict |
|---|---|---|---|
| `p-json-pre-shell-true`, `p-json-pre-shell-echo`, `p-json-pre-shell-exit`, `p-json-after-sub` (`adb2 --json [-s S] shell ...`) | rc 1, stderr `adb: unknown command --json`, stdout empty | one JSON envelope, rc 0 / 20 | INTENDED-DIFF: ADR-0003 section 2, `docs/agents/cli-contract.md` "Modes". **Not listed in compat-exceptions.md** (doc gap, issue #92) |
| `e-server-down-H-remote`, `e-server-down-L`, `e-server-down-H-unresolvable`, `j-H-json`, `d-L-ipv6`, `d-addr-env-bad`, `d-down-remote`, `s-H-ipv6`, `s-L-ipv6`, `s-L-local`, `s-addr-env-bad` | rc 1, stderr carries `MM-DD hh:mm:ss.mmm pid tid W adb : ...` log lines | identical except the timestamp, pid and tid in those lines; handled by stock (via `stock-adb`) | SAME after masking: control (stock vs stock) differs in exactly the same way |
| `t-pull-4k`, `t-push-small` (tm60 only), `t-bugreport-usage` | rc 0 / 1 | stderr differs only in the transfer rate / elapsed time, or the timestamp in the bugreport file name | SAME after masking (control differs equally) |

Masked tokens: log timestamps, pids, `N.N MB/s`, `in N.Ns`, `YYYY-MM-DD-hh-mm-ss`, 4-6 digit numbers (`h/merge.py`).

## --timeout, argv[0]=adb, serve --stdio (`special/results.tsv`, one directory per case with cmd/out/err)

- No flag, passthrough: adb2 **execs** stock. A stub stock prints its own pid; the launcher pid equals it (`pid-noflag-exec` EQUAL), also on a declined native path (dead port, `shell true`, `pid-declined-exec` EQUAL). With the flag the pids differ (`pid-flag-child`, `pid-declined-flag-child` DIFFERENT, so the check can go red) and argv reaches stock without the flag (`pid-flag-args`).
- Flag present, not reached: shell, exit 7, stdout+stderr+exit 3, binary `\r\n\0\377`, `--timeout=N`, devices, passthrough (found, bad serial, no device), 3 MiB, multi-device without `-s`, piped stdin, `--timeout` after the subcommand (device's own argument): all SAME, native cases logged `native` (`tm-ok-*`). The whole matrix again through `adb2 --timeout 600000`: same results as without it (`tm60/`).
- Reached: exit 124, stderr `adb2: timed out after 700 ms`, 0.73 s wall, partial stdout kept (`tm-hit-shell`, `tm-hit-exec`), passthrough `wait-for-device` (flag and `ADB2_TIMEOUT_MS`), flag beats env. The stock child is gone afterwards (`tm-stock-child-gone`: 0 left). Device-side `sleep 23` left behind: 0 for adb2 and 0 for stock killed at the same point (`tm-leak-compare` SAME; the probe was shown to read 1 for a live sleep).
- Bad values (0, abc, missing, -5, 4294967296, env abc): exit 2 with `adb2: --timeout ...`; 4294967295 accepted.
- `--json --timeout`: native shell/exec-out give status 30, `truncated`, partial stdout; passthrough gives `; stock adb was stopped`; `--json --timeout` with `wait-for-device` is refused (2).
- argv[0]=adb (symlink, and `PATH=<dir>:$PATH adb ...`): `ADB2_TIMEOUT_MS=1` and `ADB2_JSON=1` ignored, explicit `--json` works, devices/shell/version/help/unknown/no-args byte-identical to stock. `adb --timeout 700 ...` under that name still times out (124) where stock says unknown command: consistent with compat-exceptions 2 ("accepts ... among the global options"), but the argv[0] case is not spelled out (issue #92).
- `serve --stdio` (adb2-only, stock has no such command): ping, devices, shell (exit 3), parse error -32700, method-not-found -32601, EOF exit 0.

## JSON mode (`json/summary.tsv`, `jsonextra.log`)

- Envelope sweep 73/73. `jsonextra`: for 12 byte patterns (CRLF+NUL+0xFF, lone 0x80, truncated UTF-8, multi-byte UTF-8, control chars, empty, exit 7/255/130, 4000 B of CRLF, 1 MiB+1, 3 MiB of 0xFF) on both `shell` and `exec-out`, the decoded `stdout`/`stdout_b64`, `stderr` and `exit_code` equal stock's bytes. Output cap: `ADB2_MAX_OUTPUT_BYTES=1000` gives status 14, `output_limit`, `truncated`, no output for shell, exec-out and control-byte output; under the cap is unaffected. Passthrough envelopes carry stock's exact stdout/stderr/exit code. `devices` `raw` equals stock's listing. Device errors map to 10/10/11 with stock's message text.
- Two sweep expectations were stale and were corrected (not adb2 bugs): `ADB2_JSON=yes` must stay plain (contract: exactly `1`), and `get-state` with a bad serial is status 10 (contract: device-selection errors are reclassified).

## Bugs found

1. **#91** `--json` shell/exec-out: the same missing-device failure is `status` 20 (`via` `stock-adb`, no `error.kind`) after a stock autostart, and status 10 `device_not_found` once the server is up. The contract exempts `shell`/`exec-out` from reclassification but promises one code per failure. Repro:

```
export ANDROID_ADB_SERVER_PORT=5160 ADB_USB=0 ADB_MDNS=0 ADB_LOCAL_TRANSPORT_MAX_PORT=5554
adb kill-server
target/release/adb2 --json -s emulator-5572 shell true   # status 20, via stock-adb
target/release/adb2 --json -s emulator-5572 shell true   # status 10, via native
adb kill-server
```

No plain-mode bug: plain output is byte- and exit-identical in every case. Doc gap: #92.

## Honest limits and incidents

- The first adb2 pass ran without `ADB_USB=0` in the harness; I stopped it near the end (a few `-L` cases autostart stock servers) and reran all three passes with `ADB_USB=0 ADB_MDNS=0` exported. The aborted pass is not in the results. No stray server was left (`pgrep -fl fork-server` accounted for).
- I ran `adb connect 127.0.0.1:5573` and then `adb disconnect` on port 5157 by mistake: a server I had not started (another session's), picked by me assuming it was mine. The transport was removed again; nothing else touched. I then moved my single-device server to 5188.
- The multi-device set first depended on another session's emulator (console 5566) that disappeared mid-run, so control and tm60 ran it single-device. I reran the 21 multi cases for all three passes with a deterministic second transport (`connect 127.0.0.1:5573` on 5153); only that rerun is in the results. `m-t-id1` / `m-t-id3` use hard-coded transport ids (1 unknown, 3 the connected transport) and are only a same-as-stock check. Three matrix cases (`p-e-flag`, `p-shell-s-after`, `s-serial-env-and-e`) were routed to stock in the adb2 pass (two emulators attached then) and native in tm60 (one); both SAME.
- Matrix cases run with stdin from `/dev/null` or a pipe; there is no tty case (a tty needs a person).
- A `--json` sweep run autostarted a stock server on 5160 (twice); I killed it by port.
- Results are trimmed: per-case artifacts are kept only for the cases that are not SAME in all three passes; `tmp/` fixtures, the 3 MiB sweep outputs and the symlink are removed; home-directory paths are replaced with `~`.
