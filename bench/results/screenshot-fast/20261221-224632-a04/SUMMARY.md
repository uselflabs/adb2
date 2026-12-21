# PR #171 perf audit: `adb2 screenshot` vs stock `exec-out screencap -p`, Samsung A04 over USB 2.0 [M]

Auditor: perf-auditor stage, PR head 861ac44, release build (lto=fat), agent 501,592 B (16 KB aligned).
Transport: USB 2.0 high speed, Samsung Galaxy A04 (SM-A045F), Android 14 / SDK 34, arm64-v8a, 720x1600, raw frame fmt 1 (RGBA_8888) dataspace 1 (sRGB).
Shared USB server (port 5146, not restarted). Interleaved rounds in rotated order (`script/runner.py`), every candidate writes its PNG to a host file.
Every adb2 run used `--json` and was checked for `via:"native"` and the expected `agent_pushed` (false warm, true cold): 0 fallback rows.
Cold = `rm -f /data/local/tmp/adb2-agent-*` before each adb2 run, outside the timed window. `pipe` = stock `adb shell -T "screencap | <agent> encode png-fast"` (the bare recipe, no adb2 round trips).
load1 was recorded before and after every timed command (`*.tsv`); every round started at load1 < 8. Phone gated Awake, keyguard off, expected focus, before and after each session (`env.txt`).
The phone was dozing and locked (swipe lock, no credential) at the start: woken with `KEYCODE_WAKEUP` + `wm dismiss-keyguard` + HOME (input only, no settings changed).

| scene, path | n | stock median ms | adb2 median ms | ratio (compare.py) | median of per-round ratios | stock drift | sd/mean max | load1 |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| home, warm | 12 | 1371.4 | 875.8 | 1.57x | 1.56x | -0.4% | 4.1% | 4.55-7.59 |
| home, cold | 10 | 1378.5 | 1142.5 | 1.21x | 1.20x | +0.1% | 2.7% | 3.99-4.87 |
| Settings, warm | 12 | 878.5 | 799.3 | 1.10x | 1.10x | +0.3% | 4.5% | 3.47-4.23 |
| Settings, cold | 10 | 872.2 | 1103.0 | **0.79x (slower)** | 0.79x | +0.2% | 3.2% | 4.29-6.67 |

Bare pipe, same session: home 775.5 ms (1.77x), Settings 686.9 ms (1.28x).

Where the time goes (same-session medians):
- warm adb2 - pipe = 100.2 ms (home), 112.4 ms (Settings): `capture_png` runs two shell round trips before the shot, `getprop ro.product.cpu.abi` and `verified` (`id`, `sha256sum` of the 501 KB agent, `stat`); `host-serial:features` is host-side.
- cold adb2 - warm adb2 = 266.7 ms (home), 303.7 ms (Settings): the sweep shell (`find ... adb2-agent-*.part.*`), the 501 KB push over USB 2, and a second `verified`.
- Even the bare pipe is below 2x on home (1.77x): device `screencap` raw capture on this phone is ~590 ms (`../../screen-ui/20261221-211822-a04-nopowersave`), so stock's 1371 ms is not 90% encode here.

Pixels (`*-pixcmp.json`, rawenc `pixcmp`, every round, adb2 vs the stock shot before and after it):
- home warm: 12/12 identical to adjacent stock; control stock/stock identical 11/12; pipe identical 11/12.
- home cold: 9/10 identical; round 5 differs from both stocks of round 5 in 186 px, bbox x110-124 y15-36 (status-bar clock), and is identical to both stocks of round 6: the clock ticked between shots, not an encoder fault.
- Settings warm 12/12, Settings cold 10/10 identical; controls 12/12 and 9/10.
- Negative control (stock round 0, one channel of pixel (0,0) +1, vs adb2): 1 diff pixel in all four sessions.
PNGs are not committed (public repo, personal home screen); sizes and sha256 prefixes are in `*-pixcmp.json`.

Verdict:
- PR emulator claim home 4.50x / Settings 1.51x: NOT REPRODUCED over USB (1.57x / 1.10x warm).
- adb2 >= stock on both scenes over USB: warm yes (1.57x, 1.10x); cold Settings no (0.79x, +231 ms).
- >= 2x on home: no (1.57x warm, 1.21x cold; the bare recipe itself is 1.77x).
