# Indicative only (host overloaded)

Host load1 was 17.6 at the start (10 cores; six emulators and other agents' jobs), and the emulator's own
loadavg was ~30. Absolute times are inflated 3–10× (e.g. `shell,v2:true` 74 ms vs the 5.4 ms floor in
`bench/results/stock-adb/20261220-170157`). Routes were interleaved per iteration, so ratios between
routes are the usable result. The CLI block lost `c_abb2` (abb: exits 1, see verify.txt) and the
summaries were regenerated after the run with the fixed `summarize.py` (hyperfine 2.x export format).
