# INVALID for absolute numbers

Host load1 was 49 at the start and ~60 during the run (six emulators plus unrelated host processes),
and the emulator itself showed loadavg 34 (post-boot app activity: Play Store, Photos, system_server).
`shell,v2:true` took 183 ms median here against the 5.4 ms floor in `bench/results/stock-adb/20261220-170157`.
The script also stopped after `routes.tsv` (one `lf` call failed and `set -e` aborted it; fixed in run.sh).

Kept because the routes were interleaved per iteration, so their order and rough ratios are still
informative: l0 26.5 ms << lp 53.9 ms << ls 146.5 ≈ x1 156 ≈ s1 183 ms; abb 268 vs pmsh 716 ms.
The verification in `verify.txt` is valid (it checks bytes and exit status, not time).
