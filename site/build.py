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
import pathlib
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


def link(d, text):
    return f'<a href="{e(REPO + d)}">{e(text)}</a>'


def stock_cell(r):
    s = r.get("stock")
    if not s:
        return '<td class="num na">not measured</td>'
    rng = r.get("stock_range")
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
    if not a or (x is None and not rng):
        return '<td class="num na">not measured</td>'
    if a.get("passthrough"):
        t = f"{ratio_fmt(rng[0])}\u2013{ratio_fmt(rng[1])}" if rng else ratio_fmt(x)
        return f'<td class="pass num">{e(t)}\u00d7 <span class="via">passthrough, not a speedup</span></td>'
    if x >= WIN_AT:
        return f'<td class="win num">{ratio_fmt(x)}\u00d7 faster</td>'
    if x < MISS_AT:
        return f'<td class="miss num">{ratio_fmt(x)}\u00d7 slower</td>'
    return f'<td class="same num">{ratio_fmt(x)}\u00d7 about the same</td>'


def render_table(data):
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
           '<th colspan="3" scope="colgroup">Emulator (TCP)</th><th colspan="3" scope="colgroup">USB 2.0 phone</th></tr>'
           "<tr>" + "".join('<th scope="col">stock</th><th scope="col">adb2</th><th scope="col">ratio</th>' for _ in TRANSPORTS)
           + "</tr></thead><tbody>"]
    notes = []
    for k, by_t in groups.items():
        c, title = meta[k]
        cells = []
        for t in TRANSPORTS:
            r = by_t.get(t)
            cells.append(stock_cell(r) + adb2_cell(r) + ratio_cell(r) if r else '<td class="num na" colspan="3">not measured</td>')
        out.append(f'<tr><th scope="row">{md(title)}<span class="cls"> class {e(c["id"])}</span></th>{"".join(cells)}</tr>')
        for t in TRANSPORTS:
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


def render(data, template):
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
    new = render(data, pathlib.Path(a.template).read_text())
    out = pathlib.Path(a.out)
    if a.check:
        stale = not out.exists() or out.read_text() != new
        print("stale" if stale else "up to date")
        return 1 if stale else 0
    out.write_text(new)
    return 0


if __name__ == "__main__":
    sys.exit(main())
