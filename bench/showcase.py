"""Generate the README "adb vs adb2" table and bench/showcase.json from saved bench/results runs only.

Usage: python3 -I bench/showcase.py [--results DIR] [--plan FILE] [--readme FILE] [--json FILE] [--check]

Rules (CLAUDE.md evidence rule, adb-bench skill):
- A ratio exists only for an adb2 run paired with a stock run from the same session: same serial, same transport,
  env.txt dates within WINDOW_S (2 h), stock run not marked INVALID.md. No pair -> "not measured".
- Passthrough runs (label contains "passthrough", or env.txt has `via: stock...`) are shown as ~1x, never as a speedup.
- Every number is [M] and carries its result dir. Targets from docs/PLAN.md section 2 are [E].
- Stock baseline per transport (rows with no adb2 run): the valid stock run with the most workloads, ties -> earliest.
- Optional per-run files: NOTES.md (keywords -> caveats; full text kept in JSON), INVALID.md (run excluded, first line is
  the reason), MISSED.md (lines `workload: cause`, or free text applying to every workload of that run).

JSON schema (schema_version 1) is documented in docs/showcase-schema.md.
"""
import argparse, datetime as dt, json, pathlib, re, sys

START, END = "<!-- showcase:start -->", "<!-- showcase:end -->"
WINDOW_S = 2 * 3600
NOISY = "noisy (stddev > 25% of mean)"
PASS_TEXT = "~1× (passthrough via stock adb)"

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
TRANSPORT_ORDER = ["emulator", "usb", "other"]


def parse_env(text):
    env = {}
    for line in text.splitlines():
        m = re.match(r"^([A-Za-z_]+): ?(.*)$", line)
        if m and m.group(1) not in env:
            env[m.group(1)] = m.group(2).strip()
    m = re.search(r"^bin: (\S+)", text, re.M)
    env["bin"] = m.group(1) if m else ""
    m = re.search(r"loadavg \{ ([\d.]+)", text)
    env["load1"] = float(m.group(1)) if m else None
    return env


def parse_date(s):
    try:
        return dt.datetime.fromisoformat(s.replace("Z", "+00:00"))
    except (ValueError, AttributeError):
        return None


def transport_id(env):
    t = env.get("transport", "").lower()
    if t.startswith("usb"):
        return "usb"
    if t.startswith("emulator") or env.get("serial", "").startswith("emulator-"):
        return "emulator"
    return "other"


def stats(path):
    r = json.loads(path.read_text())["results"][-1]  # 2.x with -S prepends a calibration entry
    if "summary" in r:
        s = r["summary"]["time_wall_clock"]
        mean, sd, med, n = s["mean"], s.get("stddev") or 0, s["median"], s["count"]
    else:
        mean, sd, med, n = r["mean"], r.get("stddev") or 0, r["median"], len(r["times"])
    return {"median_ms": round(med * 1000, 3), "mean_ms": round(mean * 1000, 3),
            "stddev_ms": round(sd * 1000, 3), "n": n, "label": "M", "noisy": mean > 0 and sd > 0.25 * mean}


def notes_caveats(text, load1):
    out = []
    low = text.lower()
    if "provisional" in low:
        out.append("provisional")
    m = re.search(r"USB (\d(?:\.\d)?)", text)
    if m:
        out.append(f"USB {m.group(1)} link")
    if re.search(r"host was loaded|loaded host", low):
        out.append("host loaded" + (f" (loadavg {load1})" if load1 else ""))
    return out


def transport_label(tid, notes):
    if tid == "usb":
        m = re.search(r"USB (\d(?:\.\d)?)", notes or "")
        return f"USB {m.group(1)}" if m else "USB"
    return {"emulator": "emulator TCP"}.get(tid, "other")


def load_run(d, results_root):
    env = parse_env((d / "env.txt").read_text())
    label = d.parent.name
    notes = (d / "NOTES.md").read_text() if (d / "NOTES.md").exists() else ""
    tid = transport_id(env)
    via = env.get("via", "")
    bins = env.get("bin", "")
    if label.startswith(("diff-", "verify-", "harness-")):
        role = None
    elif label.startswith("stock") or bins == "adb":
        role = "stock"
    elif label.startswith("adb2") or "adb2" in bins:
        role = "adb2"
    else:
        role = None
    missed = {}
    if (d / "MISSED.md").exists():
        for line in (d / "MISSED.md").read_text().splitlines():
            m = re.match(r"^(\w+): (.+)$", line.strip())
            if m:
                missed[m.group(1)] = m.group(2).strip()
            elif line.strip():
                missed.setdefault("*", line.strip())
    invalid = None
    if (d / "INVALID.md").exists():
        invalid = next((l.strip() for l in (d / "INVALID.md").read_text().splitlines() if l.strip()), "invalid")
    return {
        "dir": "bench/results/" + d.relative_to(results_root).as_posix(), "label": label, "role": role,
        "serial": env.get("serial", ""), "tid": tid, "transport": transport_label(tid, notes),
        "date": parse_date(env.get("date", "")), "load1": env.get("load1"),
        "passthrough": "passthrough" in label or "stock" in via,
        "caveats": notes_caveats(notes, env.get("load1")), "notes": notes.strip(), "missed": missed,
        "invalid": invalid, "workloads": {f.stem: stats(f) for f in sorted(d.glob("*.json"))},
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


def find_pair(adb2, stocks, workload):
    best = None
    for s in stocks:
        if (s["serial"], s["tid"]) != (adb2["serial"], adb2["tid"]) or workload not in s["workloads"]:
            continue
        if not s["date"] or not adb2["date"]:
            continue
        delta = abs((adb2["date"] - s["date"]).total_seconds())
        if delta <= WINDOW_S and (best is None or delta < best[0]):
            best = (delta, s)
    return best


def public_run(r):
    return {"dir": r["dir"], "label": r["label"], "role": r["role"], "serial": r["serial"], "transport": r["transport"],
            "passthrough": r["passthrough"], "workloads": sorted(r["workloads"])}


def number(run, w):
    s = dict(run["workloads"][w])
    s.pop("noisy")
    s.update(dir=run["dir"], run_label=run["label"], transport=run["transport"])
    return s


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
        elif r["role"] and (r["workloads"] or r["role"] == "adb2"):
            runs.append(r)
    stocks = [r for r in runs if r["role"] == "stock" and r["workloads"]]
    adb2s = sorted((r for r in runs if r["role"] == "adb2"), key=lambda r: r["date"] or dt.datetime.min.replace(tzinfo=dt.timezone.utc), reverse=True)
    baseline = {}
    for t in TRANSPORT_ORDER:
        c = [s for s in stocks if s["tid"] == t]
        if c:
            baseline[t] = sorted(c, key=lambda s: (-len(s["workloads"]), s["date"] or dt.datetime.max.replace(tzinfo=dt.timezone.utc), s["dir"]))[0]
    present = [t for t in TRANSPORT_ORDER if any(r["tid"] == t and r["workloads"] for r in runs)]
    targets = parse_targets(plan_path)
    classes = []
    for cid, info in targets.items():
        rows = []
        for w, (wc, title) in WORKLOADS.items():
            if wc != cid:
                continue
            for t in present:
                cands = [a for a in adb2s if a["tid"] == t and w in a["workloads"]]
                if t not in baseline and not cands:
                    continue
                row = {"workload": w, "title": title, "transport": t, "stock": None, "adb2": None, "ratio": None,
                       "ratio_text": "not measured", "pair": None, "caveats": [], "missed": None, "unpaired_adb2_dirs": []}
                pair = None
                for a in cands:
                    p = find_pair(a, stocks, w)
                    if p:
                        pair = (a, p[1], p[0])
                        break
                    row["unpaired_adb2_dirs"].append(a["dir"])
                srun = baseline.get(t)
                caveats = []
                if pair:
                    a, srun, delta = pair
                    row["unpaired_adb2_dirs"] = []
                    row["adb2"] = number(a, w) | {"passthrough": a["passthrough"]}
                    row["pair"] = {"stock_dir": srun["dir"], "adb2_dir": a["dir"], "delta_s": int(delta)}
                    if a["passthrough"]:
                        row["ratio_text"] = PASS_TEXT
                    else:
                        row["ratio"] = round(srun["workloads"][w]["median_ms"] / a["workloads"][w]["median_ms"], 2)
                        row["ratio_text"] = f"{row['ratio']:.1f}×"
                    caveats += a["caveats"] + ([NOISY] if a["workloads"][w]["noisy"] else [])
                    cause = a["missed"].get(w) or a["missed"].get("*")
                    row["missed"] = cause
                    if a["load1"] is not None and srun["load1"] is not None and abs(a["load1"] - srun["load1"]) > 4:
                        caveats.append(f"host load differs (stock {srun['load1']}, adb2 {a['load1']})")
                if srun and w in srun["workloads"]:
                    row["stock"] = number(srun, w)
                    caveats += srun["caveats"] + ([NOISY] if srun["workloads"][w]["noisy"] else [])
                row["caveats"] = list(dict.fromkeys(caveats))
                rows.append(row)
        classes.append({"id": cid, **info, "rows": rows})
    return {
        "schema_version": 1, "source": "bench/results", "window_s": WINDOW_S, "targets_source": "docs/PLAN.md §2 [E]",
        "transports": [{"id": t, "label": (baseline[t]["transport"] if t in baseline else transport_label(t, "")),
                        "stock_baseline_dir": baseline[t]["dir"] if t in baseline else None,
                        "caveats": baseline[t]["caveats"] if t in baseline else []} for t in present],
        "classes": classes, "runs": [public_run(r) for r in runs], "excluded": excluded, "compat": compat,
    }


def fmt(n):
    return f"{n['median_ms']:.1f} ms ±{n['stddev_ms']:.1f}"


def render_markdown(data):
    ts = data["transports"]
    out = ["*Generated by `python3 -I bench/showcase.py` from `bench/results/`. Do not edit by hand.*", "",
           "Stock adb medians are [M] (measured, saved runs). Targets are [E] (estimates from [docs/PLAN.md](docs/PLAN.md) §2). "
           "adb2 shows a ratio only against a stock run from the same session (same device and transport, within 2 h); otherwise \"not measured\".", ""]
    head = ["Class", "Workload"] + [f"Stock, {t['label']} [M]" for t in ts] + ["adb2", "Target [E], ms"]
    out += ["| " + " | ".join(head) + " |", "|" + "|".join(["---"] * 2 + ["---:"] * len(ts) + ["---", "---"]) + "|"]
    notes = []
    for c in data["classes"]:
        by_w = {}
        for r in c["rows"]:
            by_w.setdefault(r["workload"], {})[r["transport"]] = r
        first = True
        for w, rs in by_w.items():
            cells = []
            for t in ts:
                r = rs.get(t["id"])
                if not r or not r["stock"]:
                    cells.append("not measured")
                    continue
                mark = "†" if "provisional" in r["caveats"] else ""
                cells.append(fmt(r["stock"]) + mark)
            adb2 = []
            for t in ts:
                r = rs.get(t["id"])
                if r and r["adb2"]:
                    adb2.append(f"{t['id']}: {r['adb2']['median_ms']:.1f} ms, {r['ratio_text']}")
                    if r["missed"]:
                        notes.append(f"Missed ({w}, {t['id']}): {r['missed']}")
            tgt = re.sub(r"\s*\(.*\)", "", c["target"]["text"]) if first else ""
            first = False
            any_r = next(iter(rs.values()))
            out.append("| " + " | ".join([c["id"], any_r["title"]] + cells + ["; ".join(adb2) or "not measured", tgt]) + " |")
    out.append("")
    for t in ts:
        cav = ", ".join(t["caveats"]) or "none recorded"
        out.append(f"- **{t['label']}** stock baseline: `{t['stock_baseline_dir']}` (caveats: {cav})." +
                   (" † = provisional." if "provisional" in t["caveats"] else ""))
    out += [f"- {n}" for n in notes]
    for e in data["excluded"]:
        out.append(f"- Excluded as invalid: `{e['dir']}` ({e['reason']}).")
    for c in data["compat"]:
        out.append(f"- Differential suite `{c['dir']}`: {c['PASS']} PASS, {c['FAIL']} FAIL.")
    return "\n".join(out)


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
