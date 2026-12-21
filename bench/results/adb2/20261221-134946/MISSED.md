d_shell_x50: 50 processes x device fork; needs one round trip to a fork-free agent (phase 2; serve does 1000 getprop in 3.44 ms)
d_pm_list: no abb_exec yet (raw abb_exec floor 2.52 ms)
d_screencap: device PNG encode (~550 ms); target needs the phase 4 frame path. Ratio vs both same-session stock runs 1.06-1.09x
d_uidump: device uiautomator JVM start + dump; phase 4
d_getprop: no ratio shown, same-session stock runs drift 15.1% (> 15% gate; compare.py also fails d_getprop at +15.1%)
d_push_1000x4k: no ratio shown, same-session stock runs drift 25.5% (compare.py: -20.3%); passthrough in this run, not a speedup either way
