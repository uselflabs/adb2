# PARTLY VALID (perf-auditor, PR #181)
No build or test process was sampled in any arm. Host load rose to 7.03-7.78 in adb2b from the end of its cold cases; /usr/bin/true slowed there too (+26.3%).
Passing every gate in all four arms: ui_dump_cold, ui_dump_cold_direct, ui_dump_first_call. Every other case fails adb2 drift (15%) or sd (25%) and is dropped from all arms and repeated.
