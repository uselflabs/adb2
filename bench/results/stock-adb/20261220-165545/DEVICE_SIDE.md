## device-side timing (measured inside the device shell, 3 runs each)
```
630ms  screencap -p > /data/local/tmp/s.png
618ms  screencap -p > /data/local/tmp/s.png
617ms  screencap -p > /data/local/tmp/s.png
82ms  screencap > /data/local/tmp/s.raw
75ms  screencap > /data/local/tmp/s.raw
74ms  screencap > /data/local/tmp/s.raw
2124ms  uiautomator dump /data/local/tmp/u.xml
2064ms  uiautomator dump /data/local/tmp/u.xml
2105ms  uiautomator dump /data/local/tmp/u.xml
6ms  getprop ro.product.model
4ms  getprop ro.product.model
4ms  getprop ro.product.model
11ms  pm list packages
11ms  pm list packages
10ms  pm list packages
13ms  dumpsys window windows
10ms  dumpsys window windows
10ms  dumpsys window windows
-rw-rw-rw- 1 shell shell 0 2026-12-20 16:58 /data/local/tmp/s.png
-rw-rw-rw- 1 shell shell 0 2026-12-20 16:58 /data/local/tmp/s.raw
Physical size: 1080x2424
host: exec-out screencap (raw, no PNG) end-to-end ≈ 640 ms mean (hyperfine 5 runs)
```
_Note: s.png/s.raw show 0 bytes because the probe's trailing `>/dev/null` overrode the file redirect; timings still cover capture+encode._
