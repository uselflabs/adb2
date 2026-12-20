"""Builders for small fake bench/results trees (hyperfine 2.x JSON shape, env.txt as bench/run.sh writes it)."""
import json, pathlib

STOCK_SHA, ADB2_SHA = "5759ea07" * 8, "2a7c2406" * 8

PLAN = """## 2. x100 per workload class

| Class | Baseline [M] | Target [E] | Ratio [E] | x100? | Ceiling and why |
|---|---:|---:|---:|---|---|
| A. Host query via CLI (`adb2 devices`) | 14.9 | ~2.5 | ~6× | **No** | Process spawn floor 2.0 ms [M] |
| B. Single device cmd, cold CLI | 20.6 | ~7 | ~3× | **No** | spawn 2.0 + raw shell 5.4 [M] |
| C. Agent loop, 50 small ops | 1140.7 | ≤11 (one round trip) | ~100× | **Target** | Needs a fork-free agent |
| D. `pm`/`cmd` | 30.1 | ~3.5 | ~9× | **No** | abb_exec 3.4 [M] |
| E. Bulk push/pull, new data | 200 / 428 per 100 MiB | ~same | 1–2× | **No** | Link/flash bound |
| F. 1000 × 4 KiB files | 215.3 | ≤40 | ~5× | **No** | single stream |
| G. Screenshot | 595.1 | ~100–150 single | ~4–6× | **No** | 63–69 ms raw |
| H. UI tree dump | 2104–2723 | ~50–150 | ~18–50× | **No (likely)** | unknown |
"""


def run_dir(root, label, ts, *, bins="adb", serial="emulator-5580", transport="emulator TCP",
            date="2026-12-20T10:00:00Z", load="1.00", medians=None, notes=None, invalid=None,
            missed=None, extra_env="", session="S1", boot_id="boot-1", shas=True, bin_sha=None,
            stock_sha=STOCK_SHA, via=None, verify=True, usb_link=None, sd=0.02, mean_factor=1.05):
    """medians: workload -> median ms. mean = median * mean_factor (differs from median on purpose), stddev = median * sd.
    via: None (no .via file), a str for every workload, or {workload: str}. command: bin path + workload name."""
    d = pathlib.Path(root) / label / ts
    d.mkdir(parents=True)
    env = f"date: {date}\nbin: {bins} label: {label}\nserial: {serial}\ntransport: {transport}\n"
    env += f"host: Apple M2 Pro, loadavg {{ {load} 1.0 1.0 }}\n" if load else "host: Apple M2 Pro\n"
    if shas:
        env += f"bin-sha256: {bin_sha or (STOCK_SHA if bins == 'adb' else ADB2_SHA)}\nstock-sha256: {stock_sha}\n"
    if session:
        env += f"session: {session}\n"
    if boot_id:
        env += f"boot_id: {boot_id}\n"
    if usb_link:
        env += f"usb-link: {usb_link}\n"
    (d / "env.txt").write_text(env + extra_env)
    rel = f"bench/results/{label}/{ts}"
    for name, ms in (medians or {}).items():
        s = {"time_wall_clock": {"count": 10, "mean": ms * mean_factor / 1000, "stddev": ms * sd / 1000,
                                 "median": ms / 1000, "min": ms * .9 / 1000, "max": ms * 1.1 / 1000}}
        cmd = f"{bins} -s {serial} {name} > {rel}/out"
        meas = [{"time_wall_clock": {"value": ms / 1000}, "exit_code": 0}] * 10
        (d / f"{name}.json").write_text(json.dumps({"results": [{"command": cmd, "summary": s, "measurements": meas}]}))
        v = via.get(name) if isinstance(via, dict) else via
        if v:
            (d / f"{name}.via").write_text(v + "\n")
    if verify:
        (d / "verify.log").write_text("".join(f"PASS {n}\n" for n in (medians or {})))
    if notes: (d / "NOTES.md").write_text(notes)
    if invalid: (d / "INVALID.md").write_text(invalid)
    if missed: (d / "MISSED.md").write_text(missed)
    return d
