# ADR-0003: Plain mode is stock-identical; `--json` mode is typed

Status: accepted (2026-12-20, decided by the user at the start of phase 1). Refines PLAN §4 and ADR-0002 §2.

## Context
PLAN §4 proposed typed exit codes (10 no device, 20 command failed on device, …). The phase 1 exit criterion
requires adb2 output to be byte-identical to stock adb. Both cannot hold in one mode: stock `adb shell 'exit 7'` exits 7,
and stock with no device exits 1. Scripts that do `adb shell …; echo $?` depend on the stock behaviour.

## Decision
1. **Plain mode** (no `--json`): stdout, stderr and exit status match the installed stock adb (the oracle, ADR-0002 §3).
   Nothing adb2-specific is printed. A passthrough run prints nothing extra either.
2. **JSON mode**: enabled by the global flag `--json` placed **before** the subcommand (`adb2 --json shell ls`,
   `adb2 --json devices`), or by the environment variable `ADB2_JSON=1`. The flag is never read from the subcommand's own
   arguments, so a device command's argv is passed through untouched.
3. In JSON mode the exit code is typed: 0 ok, 2 usage, 10 no device, 11 multiple devices / ambiguous serial,
   12 unauthorized, 13 offline, 20 command failed on device (the device exit code is in the JSON), 30 timeout,
   14 adb server / host-side error: the server answered something unexpected or stock adb is missing
   (added 2026-12-20 for host-side errors).
   Output is one versioned envelope (`"schema": 1`) on stdout; `via: "stock-adb"` marks a passthrough run.
4. The contract is documented in `docs/agents/cli-contract.md`.

## Note, 2026-12-20: when `ADB2_JSON` counts
`ADB2_JSON` enables JSON mode only when its value is exactly `1`; every other value (empty, `0`, `true`,
`false`, `yes`, `no`, `on`, `off`) leaves plain mode. It is ignored when adb2 runs under the name `adb` or
`adb.exe` (argv[0] basename), because adb2 installed as `adb` stands in for stock under Gradle, Flutter and IDEs,
and an inherited variable must not change the text those tools parse. An explicit `--json` is always honoured.

## Consequences
- Drop-in compatibility is testable with `cmp` on stdout, stderr and exit status against stock adb.
- Agents must opt in to JSON mode to get typed codes; the env var lets them do that once per session.
- A passthrough run in JSON mode must capture stock output to wrap it, so it cannot simply `exec`; it is still labelled
  `via: stock-adb` and benchmarks at ~1×.
The rule keys on argv[0]: a shell shim named `adb` that execs adb2 under another name is not covered (install a
symlink or hardlink instead, or unset the variable in the shim).

## Note, 2026-12-20: `output_limit` exits 14
Captured output past the cap (encoded size, default 32 MiB) is a host-side limit: kind `output_limit`, status 14.
Status 2 stays "usage, nothing ran".
