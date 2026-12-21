#!/usr/bin/env python3
"""Render site/index.html from site/index.template.html and bench/showcase.json.

Usage: python3 -I -B site/build.py [--data F] [--template F] [--out F] [--check]

The template holds all hand-written text; this script fills one marker, BENCH_TABLE, with the
adb-vs-adb2 table. Only [M] numbers from showcase.json are shown. A ratio is styled as a win only
when adb2 served the command natively; a passthrough ratio is never a speedup. Output is
deterministic (no timestamps), so --check can tell when the page is stale (CI, like showcase.py).
Stdlib only.
"""
import argparse
import html
import json
import math
import pathlib
import statistics
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
REPO = "https://github.com/uselflabs/adb2/tree/main/"
MARKER = "<!--BENCH_TABLE-->"
WIN_AT = 1.1  # same band the harness uses: inside 0.9-1.1 is noise, not a result
MISS_AT = 0.95
TRANSPORTS = ("emulator", "usb")


def e(s):
    return html.escape(str(s), quote=True)


def md(s):
    """Escape, then turn `x` pairs into <code>x</code> (titles come from PLAN with backticks)."""
    parts = e(s).split("`")
    return "".join(p if i % 2 == 0 else f"<code>{p}</code>" for i, p in enumerate(parts)) if len(parts) % 2 else e(s)


def num(ms):
    return f"{ms:.1f}" if ms >= 10 else f"{ms:.2f}"


def ratio_fmt(r):
    return f"{r:.1f}" if r >= 2 else f"{r:.2f}"


def row_range(r):
    """showcase.json's `ratio_range_text`, printed verbatim: showcase.py formats it once for the README and the site.
    A row with a ratio_range but no text is an error: re-rounding the stored 3-decimal range here would disagree with the README."""
    t = r.get("ratio_range_text")
    if not t:
        raise ValueError(f"row {r.get('workload')}/{r.get('transport')} has ratio_range but no ratio_range_text")
    return t


def link(d, text):
    return f'<a href="{e(REPO + d)}">{e(text)}</a>'


def stock_cell(r):
    s = r.get("stock")
    if not s:
        return '<td class="num na">not measured</td>'
    rng = r.get("stock_range")
    ss = r.get("session_stock")
    if not rng and ss and r.get("stock_drift_pct") is not None and ss["min_ms"] != ss["max_ms"]:
        rng = ss  # the session range the ratio is computed from, not only the nearest run
    text = f"{num(rng['min_ms'])}\u2013{num(rng['max_ms'])} ms" if rng else f"{num(s['median_ms'])} ms"
    return f'<td class="num">{link(s["dir"], text)}</td>'


def adb2_cell(r):
    a = r.get("adb2")
    if not a:
        return '<td class="num na">not measured</td>'
    via = "stock adb" if a.get("passthrough") else "native"
    return f'<td class="num">{link(a["dir"], num(a["median_ms"]) + " ms")}<span class="via"> {e(via)}</span></td>'


def ratio_cell(r):
    a = r.get("adb2")
    rng = r.get("ratio_range")
    x = r.get("ratio")
    if a and x is None and not rng and r.get("stock_drift_pct") is not None:  # stock runs of the session disagree
        return f'<td class="num na">no ratio <span class="via">(stock drift {r["stock_drift_pct"]:.1f}%)</span></td>'
    if not a or (x is None and not rng):
        return '<td class="num na">not measured</td>'
    if a.get("passthrough"):
        t = row_range(r) if rng else ratio_fmt(x)
        return f'<td class="pass num">{e(t)}\u00d7 <span class="via">passthrough, not a speedup</span></td>'
    if rng:  # a range against every valid stock run of the session (or a bimodal workload), judged by its whole span
        t = row_range(r) + "\u00d7"
        if rng[0] >= WIN_AT:
            return f'<td class="win num">{t} faster</td>'
        if rng[1] < MISS_AT:
            return f'<td class="miss num">{t} slower</td>'
        return f'<td class="same num">{t} about the same</td>'
    if x >= WIN_AT:
        return f'<td class="win num">{ratio_fmt(x)}\u00d7 faster</td>'
    if x < MISS_AT:
        return f'<td class="miss num">{ratio_fmt(x)}\u00d7 slower</td>'
    return f'<td class="same num">{ratio_fmt(x)}\u00d7 about the same</td>'


GROUP_HEAD = {"emulator": "Emulator (TCP)", "usb": "USB 2.0 phone"}


def table_transports(data):
    """[(id, heading)]: emulator, the primary USB phone, then any further device in showcase order."""
    ids = [t["id"] for t in data.get("transports", [])] or list(TRANSPORTS)
    labels = {t["id"]: t["label"] for t in data.get("transports", [])}
    return [(t, GROUP_HEAD.get(t) or labels.get(t, t)) for t in ids]


def render_table(data):
    tr = table_transports(data)
    groups = {}  # (class id, workload) -> {transport: row}; keeps showcase order
    meta = {}
    for c in data["classes"]:
        for r in c.get("rows", []):
            k = (c["id"], r["workload"])
            groups.setdefault(k, {})[r["transport"]] = r
            meta[k] = (c, r["title"])
    out = ['<table class="bench">',
           "<caption>Median wall time per call, stock adb vs adb2 [M]. Each number links to its saved run.</caption>",
           "<thead><tr><th rowspan=\"2\" scope=\"col\">Workload</th>"
           + "".join(f'<th colspan="3" scope="colgroup">{e(h)}</th>' for _, h in tr) + "</tr>"
           "<tr>" + "".join('<th scope="col">stock</th><th scope="col">adb2</th><th scope="col">ratio</th>' for _ in tr)
           + "</tr></thead><tbody>"]
    notes = []
    for k, by_t in groups.items():
        c, title = meta[k]
        cells = []
        for t, _ in tr:
            r = by_t.get(t)
            cells.append(stock_cell(r) + adb2_cell(r) + ratio_cell(r) if r else '<td class="num na" colspan="3">not measured</td>')
        out.append(f'<tr><th scope="row">{md(title)}<span class="cls"> class {e(c["id"])}</span></th>{"".join(cells)}</tr>')
        for t, _ in tr:
            r = by_t.get(t)
            for cv in (r or {}).get("caveats", []):
                notes.append(f"{title} ({t}): {cv}")
        tm = next((r["target_missed"] for r in by_t.values() if r.get("target_missed")), None)
        if tm:
            notes.append(f"{title}: misses the plan target of {tm['target_ms']:g} ms [E]; cause {tm['cause']}.")
    out.append("</tbody></table>")
    seen = []
    for n in notes:
        if n not in seen:
            seen.append(n)
    if seen:
        out.append('<ul class="notes">' + "".join(f"<li>{md(n)}</li>" for n in seen) + "</ul>")
    comp = data.get("compat", [])
    ok = sum(x.get("PASS", 0) for x in comp)
    bad = sum(x.get("FAIL", 0) for x in comp)
    out.append(
        f'<p class="foot">{len(data.get("excluded", []))} runs were excluded as invalid and are listed with their cause in the '
        f'<a href="{e(REPO)}README.md">README</a>. Differential suites against stock adb: {ok} cases pass, {bad} fail '
        "(the failures are the deliberate mutant run that proves the suite can fail). "
        f'Raw data: <a href="{e(REPO)}bench/showcase.json">bench/showcase.json</a>.</p>')
    return "\n".join(out)


# ---- charts: inline SVG, no script, every bar carries its value and links to its saved run -------

HERO = ("d_shell_true", "d_getprop", "d_shell_x50", "d_pm_list", "h_devices", "d_exec_out_true")
TRLABEL = {"emulator": "emu", "usb": "USB"}
SESSION_DIR = "bench/results/perf-audit-pr24/20261220-2130/"


def svg_open(w, h, tid, title, desc):
    return (f'<svg viewBox="0 0 {w} {h}" class="chart" role="img" aria-labelledby="{tid}-t {tid}-d">'
            f'<title id="{tid}-t">{e(title)}</title><desc id="{tid}-d">{e(desc)}</desc>')


def bar(x, y, w, h, cls, ms, href, tip, **data):
    d = "".join(f' data-{k}="{e(v)}"' for k, v in data.items())
    return (f'<a href="{e(href)}"><rect x="{x:.1f}" y="{y}" width="{max(w, 1.5):.1f}" height="{h}" rx="2" '
            f'class="{cls}" data-ms="{ms:.4f}"{d}><title>{e(tip)}</title></rect></a>')


def text(x, y, s, cls="", anchor="start"):
    c = f' class="{cls}"' if cls else ""
    return f'<text x="{x:.1f}" y="{y}"{c} text-anchor="{anchor}">{e(s)}</text>'


def verdict(ratio, passthrough):
    """(css class, words). Words carry the meaning; colour only reinforces it."""
    r = ratio_fmt(ratio)
    if passthrough:
        return "t-pass", f"via stock, {r}\u00d7"
    if ratio >= WIN_AT:
        return "t-win", f"{r}\u00d7 faster"
    if ratio < MISS_AT:
        return "t-miss", f"{r}\u00d7 slower"
    return "t-same", f"{r}\u00d7 about the same"


def verdict_range(rng, passthrough, text):
    """Like verdict, for a ratio range: a win only if the whole range is, a miss only if the whole range is."""
    t = text
    if passthrough:
        return "t-pass", f"via stock, {t}\u00d7"
    if rng[0] >= WIN_AT:
        return "t-win", f"{t}\u00d7 faster"
    if rng[1] < MISS_AT:
        return "t-miss", f"{t}\u00d7 slower"
    return "t-same", f"{t}\u00d7 about the same"


def chart_hero(data):
    rows = {(r["workload"], r["transport"]): r for c in data["classes"] for r in c.get("rows", [])}
    lo, hi, x0, w = math.log10(5), math.log10(5000), 62, 205
    gx = lambda ms: x0 + (math.log10(max(ms, 5)) - lo) / (hi - lo) * w
    ghead, grow = 20, 15
    gh = ghead + 4 * grow + 10
    top = 34
    height = top + gh * len(HERO) + 14
    out = [svg_open(480, height, "c1", "Stock adb against adb2, median time per call",
                    "Horizontal bars on a log scale for six workloads, each on an emulator and a USB phone. "
                    "Each adb2 bar is labelled with its ratio to stock, or 'via stock' when stock adb served it.")]
    out.append(text(0, 12, "Median ms per call. Log scale: gridlines are 10\u00d7 apart", "ax"))
    for v in (10, 100, 1000):
        x = gx(v)
        out.append(f'<line x1="{x:.1f}" x2="{x:.1f}" y1="{top - 8}" y2="{height - 14}" class="grid"/>')
        out.append(text(x, 28, f"{v} ms", "ax", "middle"))
    for i, wl in enumerate(HERO):
        y0 = top + i * gh
        title = None
        for t in TRANSPORTS:
            r = rows.get((wl, t))
            if r:
                title = r["title"].replace("`", "")
        out.append(text(0, y0 + 13, title or wl, "gt"))
        for j, t in enumerate(TRANSPORTS):
            r = rows.get((wl, t))
            for k, side in enumerate(("stock", "adb2")):
                y = y0 + ghead + (j * 2 + k) * grow
                out.append(text(0, y + 10, f"{TRLABEL[t]} {side}", "rl"))
                v = (r or {}).get(side)
                if not v:
                    out.append(text(x0, y + 10, "not measured", "rl"))
                    continue
                pt = side == "adb2" and v.get("passthrough")
                cls = "bar-stock" if side == "stock" else ("bar-pass" if pt else "bar-native")
                ms = v["median_ms"]
                tip = f"{title}, {t}, {side}: {num(ms)} ms"
                out.append(bar(x0, y, gx(ms) - x0, 11, cls, ms, REPO + v["dir"], tip, wl=wl, t=t, side=side))
                label = f"{num(ms)} ms"
                vc = ""
                if side == "adb2" and r.get("ratio") is not None:
                    # the stock bar is the nearest run; the label is the range over every valid stock run of the session
                    vc, words = verdict_range(r["ratio_range"], pt, row_range(r)) if r.get("ratio_range") else verdict(r["ratio"], pt)
                    label += f" \u00b7 {words}"
                elif side == "adb2" and r.get("stock_drift_pct") is not None and r.get("ratio") is None and not r.get("ratio_range"):
                    label += f" \u00b7 no ratio (stock drift {r['stock_drift_pct']:.1f}%)"
                out.append(text(gx(ms) + 4, y + 10, label, vc or "vl"))
    out.append("</svg>")
    return "".join(out)


def chart_split(data):
    rows = {(r["workload"], r["transport"]): r for c in data["classes"] for r in c.get("rows", [])}
    x0, w, mx = 62, 330, 60.0
    sx = lambda ms: ms / mx * w
    out = [svg_open(480, 150, "c3", "Where the time goes in shell true",
                    "Stacked bars on a linear scale. The stock call is split into the part adb2 still pays and the part adb2 removes.")]
    out.append(text(0, 12, "ms per `shell true`, linear scale", "ax"))
    for i, t in enumerate(TRANSPORTS):
        r = rows[("d_shell_true", t)]
        y = 26 + i * 44
        kept, tot = r["adb2"]["median_ms"], r["stock"]["median_ms"]
        saved = tot - kept
        out.append(text(0, y + 15, TRLABEL[t], "rl"))
        out.append(bar(x0, y, sx(kept), 22, "bar-native", kept, REPO + r["adb2"]["dir"],
                       f"{t}: adb2 still pays {num(kept)} ms", t=t, key="kept"))
        out.append(bar(x0 + sx(kept), y, sx(saved), 22, "bar-saved", saved, REPO + r["stock"]["dir"],
                       f"{t}: removed vs stock {num(saved)} ms", t=t, key="saved"))
        out.append(text(x0 + sx(kept) / 2, y + 15, f"{num(kept)}", "bl", "middle"))
        out.append(text(x0 + sx(kept) + sx(saved) / 2, y + 15, f"{num(saved)}", "bl2", "middle"))
        out.append(text(x0 + sx(tot) + 6, y + 15, f"stock {num(tot)} ms", "vl"))
    out.append('<rect x="62" y="118" width="12" height="12" class="bar-native"/>')
    out.append(text(80, 128, "adb2 still pays (its own process, transport, device start)", "rl"))
    out.append('<rect x="62" y="134" width="12" height="12" class="bar-saved"/>')
    out.append(text(80, 144, "removed by adb2 (stock client overhead)", "rl"))
    out.append("</svg>")
    return "".join(out).replace("`", "")


def _median(names, root):
    vals = []
    for n in names:
        vals += [float(x) for x in (pathlib.Path(root) / SESSION_DIR / n).read_text().split()]
    return statistics.median(vals), len(vals)


def load_session(root):
    """Medians recomputed from the audit's raw sample files (USB phone), not copied from prose."""
    spec = {
        "stock": ("stock adb shell getprop, all properties", ["usb-probe/stock_shell_getprop_dumpall.ms", "usb-probe/after/stock_shell_getprop_dumpall.ms"], "usb-probe"),
        "warm_dump": ("warm shell dump, same serve process", ["usb-probe-warmall/warmall_serve_shell_v2_getprop_dumpall.ms"], "usb-probe-warmall"),
        "warm_agent": ("adb2 serve + agent, all 1674 names, warm", ["usb-probe-warmall/warmall_serve_getprop_1674_names_one_request.ms"], "usb-probe-warmall"),
        "cold": ("adb2 new process, agent already on device", ["usb-probe/cold_spawn_to_first_batch_total.ms"], "usb-probe"),
        "cold_deploy": ("adb2 new process, first use (deploys agent)", ["usb-probe/coldpush_spawn_to_first_batch_total.ms"], "usb-probe"),
    }
    out = {}
    for k, (label, files, d) in spec.items():
        ms, n = _median(files, root)
        out[k] = {"label": label, "ms": ms, "n": n, "dir": SESSION_DIR + d}
    return out


def chart_session(s):
    order = ["stock", "warm_dump", "warm_agent", "cold", "cold_deploy"]
    x0, w, mx = 8, 330, 700.0
    sx = lambda ms: ms / mx * w
    out = [svg_open(480, 34 + 40 * len(order), "c2", "Reading every property of a USB phone",
                    "Linear bars. A warm adb2 session reads all properties in about 14 ms against about 83 ms for a stock process, "
                    "but a new adb2 process is slower than stock, and the first use on a device is slower still.")]
    out.append(text(0, 12, "Median ms, USB 2.0 phone, linear scale; ratios vs stock bar", "ax"))
    stock = s["stock"]["ms"]
    for i, k in enumerate(order):
        v = s[k]
        y = 22 + i * 40
        cls = {"stock": "bar-stock", "warm_dump": "bar-stock"}.get(k, "bar-native" if k == "warm_agent" else "bar-cold")
        out.append(text(0, y + 11, v["label"], "rl"))
        out.append(bar(x0, y + 16, sx(v["ms"]), 12, cls, v["ms"], REPO + v["dir"], f'{v["label"]}: {num(v["ms"])} ms (n={v["n"]})', key=k))
        label = f"{num(v['ms'])} ms"
        vc = "vl"
        if k not in ("stock",):
            vc, words = verdict(stock / v["ms"], False)
            label += f" \u00b7 {words}"
        out.append(text(x0 + sx(v["ms"]) + 4, y + 26, label, vc))
    out.append("</svg>")
    return "".join(out)


def render(data, template, session=None):
    if "<!--CHART_HERO-->" in template:
        template = template.replace("<!--CHART_HERO-->", chart_hero(data))
    if "<!--CHART_SPLIT-->" in template:
        template = template.replace("<!--CHART_SPLIT-->", chart_split(data))
    if "<!--CHART_SESSION-->" in template:
        template = template.replace("<!--CHART_SESSION-->", chart_session(session) if session else "")
    if MARKER not in template:
        raise ValueError(f"template has no {MARKER} marker")
    return template.replace(MARKER, render_table(data))


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", default=ROOT / "bench" / "showcase.json")
    ap.add_argument("--template", default=ROOT / "site" / "index.template.html")
    ap.add_argument("--out", default=ROOT / "site" / "index.html")
    ap.add_argument("--check", action="store_true", help="exit 1 if the output is stale")
    a = ap.parse_args(argv)
    data = json.loads(pathlib.Path(a.data).read_text())
    new = render(data, pathlib.Path(a.template).read_text(), load_session(ROOT))
    out = pathlib.Path(a.out)
    if a.check:
        stale = not out.exists() or out.read_text() != new
        print("stale" if stale else "up to date")
        return 1 if stale else 0
    out.write_text(new)
    return 0


if __name__ == "__main__":
    sys.exit(main())
