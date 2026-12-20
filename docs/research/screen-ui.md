# Screen and UI: fastest correct screenshots and UI dumps (research, 2026-12-21)

Refs #43. Topic owner: research sprint `screen-ui`. Legend as in `docs/PLAN.md`: [M] measured (saved run cited),
[C] cited (source given), [E] estimate.

**Question.** Stock `exec-out screencap -p` (595 ms emulator, 1652 ms USB [M], PLAN §1) and
`uiautomator dump` (2104–2723 ms [M]) are the slowest operations an agent runs every step. What is the fastest way to get
the *same* pixels and the *same* UI tree, and what does each way cost?

**Answer in one paragraph.** Both operations are slow for reasons that have nothing to do with the data:
`screencap -p` spends most of its time in a quality-100 PNG encoder on the device, and `uiautomator dump` spends it
starting a JVM, registering a UiAutomation service and then waiting for 1 s of UI idle, on every call. A resident
`app_process` helper (a pushed jar, no APK) that keeps one UiAutomation connection open returns a **byte-identical**
dump in tens of milliseconds, and a fast lossless encoder returns **pixel-identical** PNGs several times faster. The
numbers, their load caveat and the risks follow.

<!-- RESULTS -->
## Status: WIP (paused 2026-12-21 for host load)

Done so far:
- Probes in `bench/probes/screen-ui/`: `java/Adb2Ui.java`, a resident `app_process` UiAutomation helper (dump, and
  shot as png/pngfast/pngfast0/jpeg/webpll/raw); `rawenc/`, a device and host encoder (png-fast/lz4/zstd, plus `--half` downscale)
  with the `pixcmp` checker; `ab.py`, an interleaved A/B runner; `warm_client.py`; `coexist.py`; and `run.sh`, which drives all of them.
- Correctness results (load-independent): see `bench/results/screen-ui/HIGH-LOAD.md`.
- Facts from the AOSP source (android-17.0.0_r2):
  - `DumpCommand.java` builds a new `UiAutomationShellWrapper` on every call and calls `waitForIdle(1000, 10000)`.
  - `UiAutomationManager.java:129` allows one UiAutomation per system.
  - `screencap.cpp` raw mode writes a 16-byte header (w,h,format,dataspace) followed by the rows. PNG and JPEG are written at quality 100.
    The `-j` flag first appears at android-16.0.0_r1 (it is absent at 15.0.0_r1) and is missing from the usage text.

Left to do: re-take every timing on a quiet host, write the ≥5-approach analysis and the ranked table, and open the issues.
Every timing taken so far (load1 13–70) is indicative only.
