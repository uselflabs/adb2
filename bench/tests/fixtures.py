"""Builders for small fake bench/results trees (hyperfine 2.x JSON shape, env.txt as bench/run.sh writes it)."""
import json, pathlib

PLAN = """## 2. x100 per workload class

| Class | Baseline [M] | Target [E] | Ratio [E] | x100? | Ceiling and why |
|---|---:|---:|---:|---|---|
| A. Host query via CLI (`adb2 devices`) | 14.9 | ~2.5 | ~6× | **No** | Process spawn floor 2.0 ms [M] |
| B. Single device cmd, cold CLI | 20.6 | ~7 | ~3× | **No** | spawn 2.0 + raw shell 5.4 [M] |
| C. Agent loop, 50 small ops | 1140.7 | ≤11 (one round trip) | ~100× | **Target** | Needs a fork-free agent |
"""


def run_dir(root, label, ts, *, bins="adb", serial="emulator-5580", transport="emulator TCP",
            date="2026-12-20T10:00:00Z", load="1.00", medians=None, notes=None, invalid=None,
            missed=None, extra_env=""):
    d = pathlib.Path(root) / label / ts
    d.mkdir(parents=True)
    env = f"date: {date}\nbin: {bins} label: {label}\nserial: {serial}\ntransport: {transport}\n"
    env += f"host: Apple M2 Pro, loadavg {{ {load} 1.0 1.0 }}\n" + extra_env
    (d / "env.txt").write_text(env)
    for name, ms in (medians or {}).items():
        s = {"time_wall_clock": {"count": 10, "mean": ms / 1000, "stddev": ms / 1000 * 0.02,
                                 "median": ms / 1000, "min": ms / 1000 * .9, "max": ms / 1000 * 1.1}}
        (d / f"{name}.json").write_text(json.dumps({"results": [{"command": "x", "summary": s}]}))
    if notes: (d / "NOTES.md").write_text(notes)
    if invalid: (d / "INVALID.md").write_text(invalid)
    if missed: (d / "MISSED.md").write_text(missed)
    return d
