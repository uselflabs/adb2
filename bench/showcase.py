"""Generate the README "adb vs adb2" table and bench/showcase.json from saved bench/results runs only.

Usage: python3 -I bench/showcase.py [--results DIR] [--plan FILE] [--readme FILE] [--json FILE] [--check]

Principle: unknown -> no ratio. A ratio is shown only when all of this is positively proven (docs/showcase-schema.md):
- Pairing: adb2 run and stock run have equal `session:` and `boot_id:` env lines, the adb2 run's `stock-sha256:` equals the
  stock run's `bin-sha256:`, same serial, same `transport:` and `usb-link:` lines, a parseable UTC date within WINDOW_S,
  and the same hyperfine command once the binary path (and the run's own result dir) is normalised.
  Runs without `session:` (legacy baselines) stay stock-only baselines.
- Role comes from binary identity: stock iff `bin-sha256` == `stock-sha256`. A label that disagrees refuses the run (excluded).
  Legacy runs without sha lines: stock only if label starts with "stock" and bin is `adb`.
- Per workload, `<w>.via` in the adb2 run dir must be exactly `native` for a speedup ratio. `stock-adb` shows the measured
  ratio tagged passthrough (flagged outside 0.9-1.1). Missing or anything else: "no ratio (path unknown)".
- A workload is n/a (with reason) if `<w>.na` exists, verify.log lacks `PASS <w>` or has `FAIL <w>`, or any hyperfine
  exit_code != 0. Legacy stock runs without verify.log are kept with a caveat; adb2 runs without verify.log are n/a.
- Drift gate (related to, not the same as, the adb-bench `compare.py --max-drift 15` rule): per workload, the ratio of a non-bimodal
  workload is shown only if the session's valid stock runs agree (max/min - 1 <= DRIFT_MAX, 15%, order-independent). compare.py instead
  checks every median of the whole run as (stock2 - stock1) / stock1, which depends on the order of the dirs, and rejects the run if any
  workload drifts. So the two can disagree on the same dirs. Else "no ratio (stock drift X%)". With two or more valid stock runs the ratio is a RANGE against every one
  of them (e.g. "1.07–1.16×"), never only the nearest run; `ratio` holds the conservative end. One stock run: no drift is knowable,
  a single ratio is shown as before.
- BIMODAL workloads: stock min-max across the session's stock runs; ratio is a range, or refused with a single stock run.
Every number is [M] with its result dir; PLAN section 2 targets are [E].
Optional files: NOTES.md (keywords -> caveats; full text kept in JSON), INVALID.md (run excluded, first line is the reason),
MISSED.md (lines `workload: cause`, or free text for the whole run).
"""
import argparse, datetime as dt, hashlib, json, pathlib, re, sys

START, END = "<!-- showcase:start -->", "<!-- showcase:end -->"
WINDOW_S = 2 * 3600
DRIFT_MAX = 15.0  # percent: same-session stock runs must agree within this, else no ratio (adb-bench skill)
LOAD_MAX = 4.0  # 1-min loadavg above this is "loaded" on the 12-core M2 Pro host
PASS_BAND = (0.9, 1.1)
BIMODAL = {"d_uidump"}
NOISY = "noisy (stddev > 25% of mean)"

# workload (bench/run.sh name) -> (PLAN class, title). Order = row order.
WORKLOADS = {
    "h_version": ("A", "`adb version` (host only)"),
    "h_devices": ("A", "`adb devices`"),
    "d_shell_true": ("B", "`shell true`"),
    "d_getprop": ("B", "`shell getprop`"),
    "d_exec_out_true": ("B", "`exec-out true`"),
    "d_shell_x50": ("C", "50× `shell getprop`, sequential"),
    "d_shell_batch50": ("C", "50× getprop in one shell"),
    "d_pm_list": ("D", "`shell pm list packages`"),
    "d_push_100m": ("E", "push 100 MiB"),
    "d_pull_100m": ("E", "pull 100 MiB"),
    "d_push_1000x4k": ("F", "push 1000 × 4 KiB"),
    "d_screencap": ("G", "`exec-out screencap -p`"),
    "d_uidump": ("H", "`exec-out uiautomator dump`"),
}
PRIMARY = {"A": "h_devices", "B": "d_shell_true", "C": "d_shell_x50", "D": "d_pm_list", "E": "d_push_100m",
           "F": "d_push_1000x4k", "G": "d_screencap", "H": "d_uidump"}  # the workload a class target is about
# One column per physical device. Transport ids: "emulator", "usb" (the original USB phone), "usb-<device>" for others
# (the device is the suffix of the result label, e.g. stock-adb-usb-a04), "other". Order: emulator, USB devices, other.
DEVICE_NAMES = {"usb-a04": "Galaxy A04-class", "usb-a32": "Galaxy A32-class"}  # public class name only: no serials, no phone properties
UTC_MIN = dt.datetime.min.replace(tzinfo=dt.timezone.utc)


def parse_env(text):
    env = {}
    for line in text.splitlines():
        m = re.match(r"^([A-Za-z_][A-Za-z0-9_-]*): ?(.*)$", line)
        if m and m.group(1) not in env:
            env[m.group(1)] = m.group(2).strip()
    m = re.search(r"^bin: (\S+)", text, re.M)
    env["bin"] = m.group(1) if m else ""
    m = re.search(r"loadavg \{ ([\d.]+)", text)
    env["load1"] = float(m.group(1)) if m else None
    return env


def parse_date(s):
    try:
        d = dt.datetime.fromisoformat(s.replace("Z", "+00:00"))
    except (ValueError, AttributeError):
        return None
    return d if d.tzinfo else None  # a date without a timezone is unparseable, never guessed


def transport_id(env, label=""):
    t = env.get("transport", "").lower()
    if t.startswith("usb"):
        m = re.search(r"(?:^|-)(usb-[a-z0-9][a-z0-9-]*)$", label)
        return m.group(1) if m else "usb"
    if t.startswith("emulator") or env.get("serial", "").startswith("emulator-"):
        return "emulator"
    return "other"


def transport_order(tids):
    grp = lambda t: 0 if t == "emulator" else 1 if t.startswith("usb") else 2
    return sorted(set(tids), key=lambda t: (grp(t), t != "usb", t))


def transport_label(tid, notes="", link=""):
    if tid.startswith("usb"):
        if re.search(r"\b480\b", link):
            speed = "USB 2.0"
        elif re.search(r"\b(5000|10000|20000)\b|\d+ Gb/s", link):
            speed = "USB 3"
        else:
            m = re.search(r"USB (\d(?:\.\d)?)", notes or "")
            speed = f"USB {m.group(1)}" if m else "USB"
        if tid in DEVICE_NAMES:
            return f"USB ({DEVICE_NAMES[tid]}, {speed})"
        return speed if tid == "usb" else f"{speed} ({tid[4:]})"
    return {"emulator": "emulator TCP"}.get(tid, "other")


def read_stats(path):
    """Raw stats in ms (rounded once, at number()) and the hyperfine exit codes."""
    r = json.loads(path.read_text())["results"][-1]  # 2.x with -S prepends a calibration entry
    if "summary" in r:
        s = r["summary"]["time_wall_clock"]
        mean, sd, med, n = s["mean"], s.get("stddev") or 0, s["median"], s["count"]
    else:
        mean, sd, med, n = r["mean"], r.get("stddev") or 0, r["median"], len(r["times"])
    codes = [m.get("exit_code") for m in r.get("measurements", [])] + list(r.get("exit_codes", []))
    return {"median_ms": med * 1000, "mean_ms": mean * 1000, "stddev_ms": sd * 1000, "n": n, "label": "M",
            "noisy": mean > 0 and sd > 0.25 * mean, "bad_exit": any(c not in (None, 0) for c in codes),
            "command": r.get("command")}


def run_caveats(notes, load1, has_verify):
    out = []
    if "provisional" in notes.lower():
        out.append("provisional")
    m = re.search(r"USB (\d(?:\.\d)?)", notes)
    if m:
        out.append(f"USB {m.group(1)} link")
    if load1 is None:
        out.append("loadavg unknown")
    elif load1 > LOAD_MAX:
        out.append(f"host loaded (loadavg {load1})")
    if not has_verify:
        out.append("verification not recorded")
    return out


def norm_command(cmd, binpath, rundir):
    if not cmd:
        return None
    if rundir:
        cmd = cmd.replace(rundir, "OUT")
    return cmd.replace(binpath + " ", "BIN ") if binpath else cmd


def load_run(d, results_root):
    env = parse_env((d / "env.txt").read_text())
    label = d.parent.name
    rel = "bench/results/" + d.relative_to(results_root).as_posix()
    notes = (d / "NOTES.md").read_text().strip() if (d / "NOTES.md").exists() else ""
    tid = transport_id(env, label)
    bsha, ssha, bins = env.get("bin-sha256"), env.get("stock-sha256"), env.get("bin", "")
    refuse = None
    if label.startswith(("diff-", "verify-", "harness-")):
        role = None
    elif bsha and ssha:
        role = "stock" if bsha == ssha else "adb2"
        if label.startswith("stock") != (role == "stock"):
            refuse = f"label `{label}` disagrees with binary identity (bin-sha256 {'==' if role == 'stock' else '!='} stock-sha256)"
    elif label.startswith("stock"):
        role = "stock"
        if bins != "adb":
            refuse = f"label `{label}` says stock but bin is `{bins}`"
    elif label.startswith("adb2"):
        role = "adb2"
    else:
        role = None
    invalid = None
    if (d / "INVALID.md").exists():
        first = next((l for l in (d / "INVALID.md").read_text().splitlines() if l.strip()), "invalid")
        invalid = first.strip().lstrip("#").strip() or "invalid"
    missed = {}
    if (d / "MISSED.md").exists():
        for line in (d / "MISSED.md").read_text().splitlines():
            m = re.match(r"^(\w+): (.+)$", line.strip())
            if m:
                missed[m.group(1)] = m.group(2).strip()
            elif line.strip():
                missed.setdefault("*", line.strip())
    vlog = (d / "verify.log").read_text() if (d / "verify.log").exists() else None
    na, workloads, via = {}, {}, {}
    names = {f.stem for f in d.glob("*.json")} | {f.stem for f in d.glob("*.na")}
    for w in sorted(names & WORKLOADS.keys()):
        stats = read_stats(d / f"{w}.json") if (d / f"{w}.json").exists() else None
        if (d / f"{w}.na").exists():
            na[w] = ".na: " + ((d / f"{w}.na").read_text().strip().splitlines() or ["no reason"])[0]
        elif vlog is not None and re.search(rf"^FAIL {w}$", vlog, re.M):
            na[w] = "verify.log has FAIL"
        elif vlog is not None and not re.search(rf"^PASS {w}$", vlog, re.M):
            na[w] = "verify.log lacks PASS"
        elif vlog is None and role == "adb2":
            na[w] = "no verify.log"
        elif stats is None:
            na[w] = "no timing JSON"
        elif stats["bad_exit"]:
            na[w] = "hyperfine exit_code != 0"
        else:
            workloads[w] = stats
        if (d / f"{w}.via").exists():
            via[w] = (d / f"{w}.via").read_text().strip()
    return {
        "dir": rel, "label": label, "role": role, "refuse": refuse, "serial": env.get("serial", ""), "tid": tid,
        "transport": transport_label(tid, notes, env.get("usb-link", "")), "detail": (env.get("transport"), env.get("usb-link")),
        "session": env.get("session"), "boot_id": env.get("boot_id"), "bin_sha": bsha, "stock_sha": ssha,
        "date": parse_date(env.get("date", "")), "load1": env.get("load1"),
        "caveats": run_caveats(notes, env.get("load1"), vlog is not None), "notes": notes, "missed": missed,
        "invalid": invalid, "workloads": workloads, "na": na, "via": via,
        "verify_sha": hashlib.sha256(vlog.encode()).hexdigest() if vlog is not None else None,
        "cmd": {w: norm_command(s["command"], bins, rel) for w, s in workloads.items()},
    }


def parse_targets(plan_path):
    out = {}
    for line in pathlib.Path(plan_path).read_text().splitlines():
        cells = [c.strip().replace("**", "") for c in line.strip().strip("|").split("|")]
        m = re.match(r"^([A-H]'?)\. (.*)$", cells[0]) if len(cells) >= 6 else None
        if m:
            out[m.group(1)] = {"title": m.group(2), "plan_baseline_ms": cells[1],
                               "target": {"text": cells[2], "tag": "E"}, "ratio_e": cells[3],
                               "x100": cells[4], "ceiling": cells[5]}
    return out


def target_ms(text):
    m = re.match(r"^[~≤<]?\s*([\d.]+)(?:\s*[–-]\s*([\d.]+))?", text)
    return float(m.group(2) or m.group(1)) if m else None


def fmt_range(lo, hi):
    """The one ratio formatter: '1.07–1.16' (two decimals, from the unrounded ratios), one number if both ends print the same.
    Stored as `ratio_range_text`; the README and the site both print it, so they cannot round differently."""
    a, b = f"{lo:.2f}", f"{hi:.2f}"
    return a if a == b else f"{a}–{b}"


def pairable(a, s, w):
    """Delta seconds if stock run s is provably the same session as adb2 run a for workload w, else None."""
    if w not in s["workloads"] or w not in a["workloads"]:
        return None
    for k in ("session", "boot_id"):
        if not a[k] or a[k] != s[k]:
            return None
    if not a["stock_sha"] or a["stock_sha"] != s["bin_sha"]:
        return None
    if (a["serial"], a["tid"], a["detail"]) != (s["serial"], s["tid"], s["detail"]):
        return None
    if not a["cmd"].get(w) or a["cmd"][w] != s["cmd"].get(w):
        return None
    if not a["date"] or not s["date"]:
        return None
    delta = abs((a["date"] - s["date"]).total_seconds())
    return delta if delta <= WINDOW_S else None


def public_run(r):
    return {"dir": r["dir"], "label": r["label"], "role": r["role"], "serial": r["serial"], "transport": r["transport"],
            "session": r["session"], "boot_id": r["boot_id"], "date": r["date"].isoformat() if r["date"] else None,
            "caveats": r["caveats"], "notes": r["notes"], "verify_log_sha256": r["verify_sha"],
            "na": r["na"], "via": r["via"], "workloads": sorted(r["workloads"])}


def number(run, w):
    s = {k: round(v, 3) if isinstance(v, float) else v for k, v in run["workloads"][w].items()
         if k not in ("noisy", "bad_exit", "command")}
    return s | {"dir": run["dir"], "run_label": run["label"], "transport": run["transport"]}


def build(results_root, plan_path):
    results_root = pathlib.Path(results_root)
    runs, excluded, compat = [], [], []
    for d in sorted(results_root.glob("*/*")):
        if not (d / "env.txt").exists():
            continue
        if d.parent.name.startswith("diff-") and (d / "results.tsv").exists():
            rows = [l.split("\t")[0] for l in (d / "results.tsv").read_text().splitlines() if l.strip()]
            compat.append({"dir": "bench/results/" + d.relative_to(results_root).as_posix(), "label": d.parent.name,
                           **{k: rows.count(k) for k in ("PASS", "FAIL", "INVALID", "SKIP")}})
            continue
        r = load_run(d, results_root)
        if r["invalid"]:
            excluded.append({"dir": r["dir"], "reason": r["invalid"]})
        elif r["refuse"]:
            excluded.append({"dir": r["dir"], "reason": r["refuse"]})
        elif r["role"] and (r["workloads"] or r["na"] or r["role"] == "adb2"):
            runs.append(r)
    stocks = [r for r in runs if r["role"] == "stock" and r["workloads"]]
    adb2s = sorted((r for r in runs if r["role"] == "adb2"), key=lambda r: (r["date"] or UTC_MIN, r["dir"]), reverse=True)
    baseline = {}
    all_t = transport_order(r["tid"] for r in runs)
    for t in all_t:
        c = [s for s in stocks if s["tid"] == t]
        if c:
            baseline[t] = sorted(c, key=lambda s: (-len(s["workloads"]), s["date"] or dt.datetime.max.replace(tzinfo=dt.timezone.utc), s["dir"]))[0]
    present = [t for t in all_t if any(r["tid"] == t and (r["workloads"] or r["na"]) for r in runs)]
    targets = parse_targets(plan_path)
    classes = []
    for cid, info in targets.items():
        rows = []
        for w, (wc, title) in WORKLOADS.items():
            if wc != cid:
                continue
            for t in present:
                cands = [a for a in adb2s if a["tid"] == t and (w in a["workloads"] or w in a["na"])]
                if t not in baseline and not cands:
                    continue
                row = {"workload": w, "title": title, "transport": t, "stock": None, "stock_range": None, "adb2": None,
                       "ratio": None, "ratio_range": None, "ratio_range_text": None, "stock_drift_pct": None, "session_stock": None, "ratio_kind": None, "ratio_text": "not measured", "pair": None,
                       "caveats": [], "missed": None, "target_missed": None, "na": [], "unpaired_adb2_dirs": [],
                       "superseded_adb2_dirs": [c["dir"] for c in cands[1:]]}
                caveats = []
                srun = baseline.get(t)
                a = cands[0] if cands else None  # the newest adb2 run decides; older ones are only listed
                if a and w in a["na"]:
                    row["na"].append({"dir": a["dir"], "reason": a["na"][w]})
                    row["ratio_text"] = f"n/a ({a['na'][w]})"
                    caveats += a["caveats"]
                elif a:
                    pairs = sorted((p, s) for s in stocks if (p := pairable(a, s, w)) is not None)
                    if not pairs:
                        row["unpaired_adb2_dirs"] = [a["dir"]]
                    else:
                        delta, srun = pairs[0]
                        for _, ps in pairs[1:]:  # every stock run of the session that the range uses, not only the nearest
                            caveats += ps["caveats"] + ([NOISY] if ps["workloads"][w]["noisy"] else [])
                        row["adb2"] = number(a, w) | {"passthrough": a["via"].get(w) == "stock-adb", "via": a["via"].get(w, "unknown")}
                        row["pair"] = {"stock_dir": srun["dir"], "adb2_dir": a["dir"], "delta_s": int(delta)}
                        caveats += a["caveats"] + ([NOISY] if a["workloads"][w]["noisy"] else [])
                        row["missed"] = a["missed"].get(w) or a["missed"].get("*")
                        am, sm = a["workloads"][w]["median_ms"], srun["workloads"][w]["median_ms"]
                        via = a["via"].get(w)
                        if via not in ("native", "stock-adb"):
                            row["ratio_text"] = "no ratio (path unknown)"
                        elif w in BIMODAL:
                            meds = [s["workloads"][w]["median_ms"] for _, s in pairs]
                            row["stock_range"] = {"min_ms": round(min(meds), 3), "max_ms": round(max(meds), 3),
                                                  "dirs": [s["dir"] for _, s in pairs]}
                            if len(meds) < 2:
                                row["ratio_text"] = "no ratio (bimodal workload, one stock run in session)"
                            else:
                                lo, hi = min(meds) / am, max(meds) / am
                                row["ratio_range"] = [round(lo, 3), round(hi, 3)]
                                row["ratio_kind"] = "passthrough" if via == "stock-adb" else "native"
                                row["ratio_range_text"] = fmt_range(lo, hi)
                                row["ratio_text"] = f"{row['ratio_range_text']}×" + (" (passthrough via stock adb)" if via == "stock-adb" else "")
                        else:
                            meds = [x["workloads"][w]["median_ms"] for _, x in pairs]
                            drift = (max(meds) / min(meds) - 1) * 100 if len(meds) > 1 else None
                            row["stock_drift_pct"] = round(drift, 1) if drift is not None else None
                            row["session_stock"] = {"min_ms": round(min(meds), 3), "max_ms": round(max(meds), 3),
                                                    "dirs": [x["dir"] for _, x in pairs]}
                            kind = "native" if via == "native" else "passthrough"
                            tag = "" if via == "native" else " (passthrough via stock adb)"
                            if drift is not None and drift > DRIFT_MAX:
                                row["ratio_text"] = f"no ratio (stock drift {drift:.1f}%)"
                            elif drift is not None:
                                # every valid stock run of the session, not only the nearest: range, conservative end in `ratio`
                                lo, hi = min(meds) / am, max(meds) / am
                                row["ratio_range"], row["ratio"], row["ratio_kind"] = [round(lo, 3), round(hi, 3)], round(lo, 3), kind
                                row["ratio_range_text"] = fmt_range(lo, hi)
                                row["ratio_text"] = f"{row['ratio_range_text']}×" + tag
                            else:
                                raw = sm / am
                                row["ratio"], row["ratio_kind"] = round(raw, 3), kind
                                row["ratio_text"] = f"{raw:.1f}×" if via == "native" else f"{raw:.2f}× (passthrough via stock adb)"
                            if kind == "passthrough" and row["ratio"] is not None:
                                ends = row["ratio_range"] or [row["ratio"]]
                                if not all(PASS_BAND[0] <= e <= PASS_BAND[1] for e in ends):
                                    caveats.append(f"passthrough ratio outside {PASS_BAND[0]}–{PASS_BAND[1]}: investigate, not a speedup")
                        tgt = target_ms(info["target"]["text"])
                        if w == PRIMARY.get(cid) and tgt is not None and via == "native" and am > tgt:
                            row["target_missed"] = {"target_ms": tgt, "cause": row["missed"] or "not recorded"}
                if srun and w in srun["workloads"]:
                    row["stock"] = number(srun, w)
                    caveats += srun["caveats"] + ([NOISY] if srun["workloads"][w]["noisy"] else [])
                    if row["stock_range"] is None and w in BIMODAL:
                        near = [s for s in stocks if (s["serial"], s["tid"]) == (srun["serial"], srun["tid"]) and w in s["workloads"]
                                and s["date"] and srun["date"] and abs((s["date"] - srun["date"]).total_seconds()) <= WINDOW_S]
                        meds = [s["workloads"][w]["median_ms"] for s in near]
                        if len(meds) > 1:
                            row["stock_range"] = {"min_ms": round(min(meds), 3), "max_ms": round(max(meds), 3), "dirs": [s["dir"] for s in near]}
                if srun and w in srun["na"]:
                    row["na"].append({"dir": srun["dir"], "reason": srun["na"][w]})
                row["caveats"] = list(dict.fromkeys(caveats))
                rows.append(row)
        classes.append({"id": cid, **info, "rows": rows})
    return {
        "schema_version": 2, "source": "bench/results", "window_s": WINDOW_S, "load_max": LOAD_MAX,
        "targets_source": "docs/PLAN.md §2 [E]",
        "transports": [{"id": t, "label": (baseline[t]["transport"] if t in baseline else transport_label(t)),
                        "stock_baseline_dir": baseline[t]["dir"] if t in baseline else None,
                        "caveats": baseline[t]["caveats"] if t in baseline else []} for t in present],
        "classes": classes, "runs": [public_run(r) for r in runs], "excluded": excluded, "compat": compat,
    }


def stock_cell(r):
    if r["stock_range"]:
        return f"{r['stock_range']['min_ms']:.0f}–{r['stock_range']['max_ms']:.0f} ms (bimodal)"
    return f"{r['stock']['median_ms']:.1f} ms ±{r['stock']['stddev_ms']:.1f}"


def render_markdown(data):
    ts = data["transports"]
    tcav = {t["id"]: set(t["caveats"]) for t in ts}
    out = ["*Generated by `python3 -I bench/showcase.py` from `bench/results/`. Do not edit by hand.*", "",
           "Stock adb medians are [M] (measured, saved runs). Targets are [E] (estimates from [docs/PLAN.md](docs/PLAN.md) §2). "
           "A ratio appears only against a stock run proven to be from the same session (same boot, device, transport, binary and command); "
           "otherwise \"not measured\", \"n/a\" or \"no ratio\". With two or more stock runs in the session the ratio is a range against every one "
           "of them, and it is withheld (\"no ratio (stock drift X%)\") when they disagree by more than 15%.", ""]
    head = ["Class", "Workload"] + [f"Stock, {t['label']} [M]" for t in ts] + ["adb2 [M]", "Target [E], ms"]
    out += ["| " + " | ".join(head) + " |", "|" + "|".join(["---"] * 2 + ["---:"] * len(ts) + ["---", "---"]) + "|"]
    foot, cav, unpaired, superseded = [], [], [], []
    for c in data["classes"]:
        by_w = {}
        for r in c["rows"]:
            by_w.setdefault(r["workload"], {})[r["transport"]] = r
        first = True
        for w, rs in by_w.items():
            cells = []
            for t in ts:
                r = rs.get(t["id"])
                cells.append("not measured" if not r or not r["stock"] else stock_cell(r) + ("†" if "provisional" in r["caveats"] else ""))
            adb2 = []
            for t in ts:
                r = rs.get(t["id"])
                if not r:
                    continue
                unpaired += r["unpaired_adb2_dirs"]
                superseded += r["superseded_adb2_dirs"]
                extra = [x for x in r["caveats"] if x not in tcav[t["id"]]]
                if extra:
                    cav.append(f"{r['title']} ({t['id']}): " + "; ".join(extra))
                mark = "‡" if extra and r["adb2"] else ""
                if r["adb2"]:
                    sd = (r["session_stock"] or {}).get("dirs") or [r["pair"]["stock_dir"]]
                    stock_dirs = ", ".join(f"`{d}`" for d in sd)
                    foot.append(f"[{len(foot) + 1}] adb2 `{r['pair']['adb2_dir']}` vs stock {stock_dirs} ({r['title']}, {t['id']}, Δ {r['pair']['delta_s']} s)")
                    ss = r["session_stock"]
                    s_ms = (f"{ss['min_ms']:.1f}–{ss['max_ms']:.1f}" if ss and ss["min_ms"] != ss["max_ms"] and r["stock_drift_pct"] is not None
                            else f"{r['stock']['median_ms']:.1f}" if r["stock"] else "?")
                    eq = f"({r['ratio_text']})" if r["ratio_text"].startswith("no ratio") else f"= {r['ratio_text']}"
                    cell = f"{t['id']}: {r['adb2']['median_ms']:.1f} ms vs stock {s_ms} ms {eq} [M][{len(foot)}]{mark}"
                    if r["target_missed"]:
                        cell += f" target missed ({r['target_missed']['cause']})"
                    adb2.append(cell)
                elif r["na"] and r["ratio_text"].startswith("n/a"):
                    adb2.append(f"{t['id']}: {r['ratio_text']}")
            tgt = re.sub(r"\s*\(.*\)", "", c["target"]["text"]) if first else ""
            first = False
            any_r = next(iter(rs.values()))
            out.append("| " + " | ".join([c["id"], any_r["title"]] + cells + ["<br>".join(adb2) or "not measured", tgt]) + " |")
    out.append("")
    for t in ts:
        cv = ", ".join(t["caveats"]) or "none recorded"
        out.append(f"- **{t['label']}** stock baseline: `{t['stock_baseline_dir']}` (caveats: {cv})." +
                   (" † = provisional." if "provisional" in t["caveats"] else ""))
    out += [f"- Caveat, {x}" for x in cav]
    if unpaired:
        out.append("- adb2 runs without a same-session stock pair (no ratio shown): " + ", ".join(f"`{d}`" for d in dict.fromkeys(unpaired)))
    if superseded:
        out.append("- Older adb2 runs not in the table (superseded by a newer run): " + ", ".join(f"`{d}`" for d in dict.fromkeys(superseded)))
    for e in data["excluded"]:
        out.append(f"- Excluded: `{e['dir']}` ({e['reason']}).")
    for c in data["compat"]:
        out.append(f"- Differential suite `{c['dir']}`: {c['PASS']} PASS, {c['FAIL']} FAIL, {c['INVALID']} INVALID, {c['SKIP']} SKIP.")
    out += [""] + foot
    return "\n".join(out).rstrip("\n")


def rewrite_readme(text, md):
    i, j = text.find(START), text.find(END)
    if i < 0 or j < i:
        raise ValueError("README is missing the showcase markers")
    return text[:i] + START + "\n" + md + "\n" + text[j:]


def main(argv=None):
    here = pathlib.Path(__file__).resolve().parent
    ap = argparse.ArgumentParser()
    ap.add_argument("--results", default=here / "results")
    ap.add_argument("--plan", default=here.parent / "docs/PLAN.md")
    ap.add_argument("--readme", default=here.parent / "README.md")
    ap.add_argument("--json", default=here / "showcase.json")
    ap.add_argument("--check", action="store_true", help="exit 1 if outputs are stale")
    a = ap.parse_args(argv)
    data = build(a.results, a.plan)
    js = json.dumps(data, indent=2, ensure_ascii=False) + "\n"
    readme = pathlib.Path(a.readme)
    new = rewrite_readme(readme.read_text(), render_markdown(data))
    if a.check:
        stale = new != readme.read_text() or not pathlib.Path(a.json).exists() or pathlib.Path(a.json).read_text() != js
        print("stale" if stale else "up to date")
        return 1 if stale else 0
    readme.write_text(new)
    pathlib.Path(a.json).write_text(js)
    return 0


if __name__ == "__main__":
    sys.exit(main())
