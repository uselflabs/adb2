# adb2 screenshot (png-fast route) vs stock `exec-out screencap -p`, emulator TCP (arm64, API 37) [M]

Probe: `bench/probes/screenshot-fast/run.sh`; interleaved rounds from `bench/probes/screen-ui/ab.py`, n=15, 2 warm-up rounds, load1 6.1-7.8.
`adb2` = release `adb2 screenshot -o f` with the agent already on the device (includes the features, ABI and file-check round trips).

| scene | stock median | adb2 median | ratio | same-session stock drift | pixels |
|---|---|---|---|---|---|
| home | 579.1 ms | 128.6 ms | 4.50x | 1.01x | identical (control valid, negative control differs in 1 pixel) |
| Settings | 156.3 ms | 101.1 ms | 1.51x | 1.01x | identical (same controls) |

Cold (agent deleted before each run, push included, n=10, home): median 191.2 ms, min 184.2, max 377.2 (`cold.tsv`).
Exactness files: `<scene>/exact-*.json` (stock vs stock, adb2 vs stock, adb2 vs stock-with-one-channel-of-one-pixel-changed).
Not measured here: USB phones (off limits for this session).
