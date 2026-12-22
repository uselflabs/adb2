# PARTLY VALID (perf-auditor, PR #181)
Dropped from all four arms: ui_dump_cold (load1 8.05 in stock1, builds sampled in stock2) and ui_find (builds sampled in stock2, 1 to 5 processes).
Passing every gate in all four arms: ui_dump, ui_dump_direct, ui_pass_tty, ui_dump_serve, ui_find_serve (adb2 arms only), ui_dump_cold_direct and ui_dump_first_call (adb2 arms only).
