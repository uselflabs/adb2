# Committed copy of a perf-audit run (PR #181)

Left out, as `run.sh` removes them from the earlier result dirs: the verify dumps `v.cold.A`, `v.cold.B`, `v.cold.H`, `v.dump.A`, `v.dump.B`, `v.dump.H`, `v.find.A`, `v.find.H`, `v.pass.A`, `v.pass.B`, `v.pass.H` (screen dumps of the emulator's Settings app and the `find` outputs, about 265 KB). The `cmp` and bounds verdicts are in `verify.txt`.

Changed in the copy: the audit worktree path is `<repo>`, the home directory is `~`, host temp directories are `<tmp>`. No sample or timestamp is changed.
