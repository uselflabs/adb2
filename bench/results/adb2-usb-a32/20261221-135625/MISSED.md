h_devices: 2.7 ms against the ~2.5 ms emulator target; host-only call, within host-load noise [E] (loadavg 4.88 at leg start)
d_shell_true: emulator target; device floor on this phone is 16.28 ms (raw shell,v2:true, perf-audit-a32/20261221-095252-usb-a32-floor)
d_shell_x50: 50 processes x device fork; needs one round trip to a fork-free agent (phase 2)
d_pm_list: no abb_exec yet (raw abb_exec floor 20.55 ms)
d_screencap: device PNG encode (screencap -p >/dev/null 638 ms on device, raw capture 249 ms); phase 4 frame path, #74
d_uidump: device uiautomator JVM start + dump; phase 4
