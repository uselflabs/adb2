import importlib.util, pathlib, sys, tempfile, unittest, json, copy

ROOT = pathlib.Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("site_build", ROOT / "site" / "build.py")
build = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(build)

TPL = "<html><body><!--BENCH_TABLE--></body></html>\n"


def stock(m, d="bench/results/stock-adb/S"):
    return {"median_ms": m, "mean_ms": m, "stddev_ms": 0.1, "n": 30, "label": "M", "dir": d}


def a2(m, via, d="bench/results/adb2/A"):
    return {"median_ms": m, "n": 30, "label": "M", "dir": d, "passthrough": via == "stock-adb", "via": via}


def row(workload, transport, st, ad, ratio, kind, title=None, caveats=None):
    return {"workload": workload, "title": title or workload, "transport": transport,
            "stock": st, "stock_range": None, "adb2": ad, "ratio": ratio, "ratio_range": None,
            "ratio_kind": kind, "ratio_text": "x", "caveats": caveats or [], "missed": None,
            "target_missed": None}


def data(rows, title="C"):
    return {"schema_version": 2, "classes": [
        {"id": "B", "title": title, "target": {"text": "~7", "tag": "E"}, "rows": rows},
        {"id": "A'", "title": "unmeasured", "target": {"text": "<=0.1", "tag": "E"}, "rows": []}],
        "excluded": [{"dir": "x", "reason": "r"}], "compat": [{"PASS": 3, "FAIL": 0, "INVALID": 0, "SKIP": 0}]}


class Devices(unittest.TestCase):
    def d3(self):
        d = data([row("w", "emulator", stock(20), a2(7, "native"), 2.857, "native"),
                  row("w", "usb", stock(50), a2(30, "native"), 1.667, "native"),
                  row("w", "usb-a04", stock(100), a2(70, "native", "bench/results/adb2-usb-a04/B"), 1.43, "native")])
        d["transports"] = [{"id": "emulator", "label": "emulator TCP"}, {"id": "usb", "label": "USB 2.0"},
                           {"id": "usb-a04", "label": "USB (Galaxy A04-class, USB 2.0)"}]
        return d

    def test_table_gets_a_column_group_per_device(self):
        h = build.render(self.d3(), TPL)
        self.assertEqual(h.count('scope="colgroup"'), 3)
        self.assertIn("USB (Galaxy A04-class, USB 2.0)", h)
        self.assertIn("bench/results/adb2-usb-a04/B", h)
        self.assertEqual(h.count('scope="col">ratio'), 3)

    def test_missing_device_cell_spans_its_group(self):
        d = self.d3()
        d["classes"][0]["rows"].append(row("only_emu", "emulator", stock(1), a2(1, "native"), 1.0, "native"))
        h = build.render(d, TPL)
        self.assertEqual(h.count('colspan="3">not measured'), 2)

    def test_native_bimodal_range_ratio_renders_as_a_range_not_a_crash(self):
        r = row("w", "usb-a04", stock(100), a2(100, "native"), None, "native")
        r["ratio_range"], r["ratio_range_text"] = [0.996, 1.005], "1.00"
        d = data([r])
        d["transports"] = [{"id": "usb-a04", "label": "A04"}]
        self.assertIn("1.00\u00d7 about the same", build.render(d, TPL))
        r["ratio_range"], r["ratio_range_text"] = [3.0, 4.2], "3.00\u20134.20"
        self.assertIn('class="win num">3.00\u20134.20\u00d7 faster', build.render(d, TPL))

    def test_two_device_data_without_transports_key_is_unchanged(self):
        d = data([row("w", "emulator", stock(20), a2(7, "native"), 2.857, "native")])
        self.assertEqual(build.render(d, TPL).count('scope="colgroup"'), 2)


class Render(unittest.TestCase):
    def test_native_win_miss_and_passthrough_are_distinct(self):
        d = data([
            row("fast", "emulator", stock(20), a2(7, "native"), 2.857, "native"),
            row("slow", "emulator", stock(70), a2(86, "native"), 0.81, "native"),
            row("pass", "usb", stock(1600), a2(1450, "stock-adb"), 1.108, "passthrough"),
        ])
        h = build.render(d, TPL)
        self.assertEqual(h.count('class="win '), 1)
        self.assertEqual(h.count('class="miss '), 1)
        self.assertIn('class="pass ', h)
        # a passthrough ratio above 1.1 is still not a speedup
        self.assertIn("slower", h)
        self.assertIn("stock adb", h)

    def test_html_is_escaped(self):
        d = data([row("w", "emulator", stock(1), a2(1, "native"), 1.0, "native",
                      title="<script>alert(1)</script>", caveats=["a&b <i>"])])
        h = build.render(d, TPL)
        self.assertNotIn("<script>", h)
        self.assertIn("&lt;script&gt;", h)
        self.assertIn("a&amp;b &lt;i&gt;", h)

    def test_links_are_absolute_github_and_output_is_deterministic(self):
        d = data([row("w", "emulator", stock(20), a2(7, "native"), 2.0, "native")])
        h = build.render(d, TPL)
        self.assertIn("https://github.com/uselflabs/adb2/tree/main/bench/results/adb2/A", h)
        self.assertIn("https://github.com/uselflabs/adb2/tree/main/bench/results/stock-adb/S", h)
        self.assertEqual(h, build.render(copy.deepcopy(d), TPL))

    def test_unmeasured_classes_have_no_rows_in_table(self):
        h = build.render(data([row("w", "emulator", stock(20), a2(7, "native"), 2.0, "native")]), TPL)
        self.assertNotIn("unmeasured", h)

    def test_backticked_titles_become_code(self):
        d = data([row("w", "emulator", stock(1), a2(1, "native"), 1.0, "native", title="`shell true` x")])
        self.assertIn("<code>shell true</code> x", build.render(d, TPL))

    def test_missing_pair_shows_no_ratio_not_a_number(self):
        d = data([row("w", "usb", stock(20), None, None, None)])
        h = build.render(d, TPL)
        self.assertIn("not measured", h)


class Check(unittest.TestCase):
    def setUp(self):
        self._t = tempfile.TemporaryDirectory()
        self.addCleanup(self._t.cleanup)
        t = pathlib.Path(self._t.name)
        (t / "d.json").write_text(json.dumps(data([row("w", "emulator", stock(20), a2(7, "native"), 2.0, "native")])))
        (t / "t.html").write_text(TPL)
        self.args = ["--data", str(t / "d.json"), "--template", str(t / "t.html"), "--out", str(t / "o.html")]
        self.out = t / "o.html"

    def test_check_fails_on_missing_or_stale_and_passes_after_write(self):
        self.assertEqual(build.main(self.args + ["--check"]), 1)
        self.assertEqual(build.main(self.args), 0)
        self.assertEqual(build.main(self.args + ["--check"]), 0)
        self.out.write_text(self.out.read_text() + "x")
        self.assertEqual(build.main(self.args + ["--check"]), 1)

    def test_template_without_marker_is_an_error(self):
        pathlib.Path(self.args[3]).write_text("<html></html>")
        with self.assertRaises(ValueError):
            build.main(self.args)


class Ranges(unittest.TestCase):
    def row(self, **kw):
        base = {"workload": "w", "title": "w", "transport": "emulator", "stock": stock(20.0), "adb2": dict(stock(10.0), passthrough=False, dir="bench/results/adb2/A"),
                "ratio": None, "ratio_range": None, "stock_range": None, "session_stock": None, "stock_drift_pct": None}
        return base | kw

    def test_the_cell_prints_the_stored_range_text_verbatim(self):
        for txt in ("2.26", "2.00\u20132.04"):
            cell = build.ratio_cell(self.row(ratio=2.0, ratio_range=[2.0, 2.04], ratio_range_text=txt))
            self.assertIn(f">{txt}\u00d7 faster", cell)

    def test_a_range_row_without_ratio_range_text_is_an_error_not_re_rounded(self):
        r = self.row(ratio=0.995, ratio_range=[0.995, 1.005])  # no ratio_range_text
        with self.assertRaises(ValueError):
            build.ratio_cell(r)

    def test_gated_row_says_no_ratio_with_the_drift(self):
        self.assertIn("no ratio", build.ratio_cell(self.row(stock_drift_pct=39.6)))

    def test_stock_cell_shows_the_session_range_the_ratio_uses(self):
        r = self.row(session_stock={"min_ms": 578.7, "max_ms": 627.7, "dirs": []}, stock_drift_pct=8.5)
        self.assertIn("578.7\u2013627.7 ms", build.stock_cell(r))

    def test_hero_label_is_the_range_not_one_end_of_it(self):
        # stock bar is the nearest run (55.689 ms); label must not claim 1.32x against bars that show 1.46x
        r = next(r for r in (x for c in SHOWCASE["classes"] for x in c["rows"]) if (r["workload"], r["transport"]) == ("d_shell_true", "usb"))
        self.assertEqual(len(r["ratio_range"]), 2)
        svg = build.chart_hero(SHOWCASE)
        self.assertIn(f"{r['ratio_range_text']}\u00d7 faster", svg)


class SiteMatchesReadme(unittest.TestCase):
    """The site and the README print the same ratio for a run pair: the expected text is cut from showcase.json's ratio_text."""
    NUM = r"\d+\.\d+(?:\u2013\d+\.\d+)?\u00d7"

    def rows(self):
        return [r for c in SHOWCASE["classes"] for r in c["rows"] if r.get("adb2") and r.get("ratio_range")]

    def test_every_ratio_cell_prints_the_readme_ratio(self):
        import re
        rows = self.rows()
        self.assertGreater(len(rows), 20)
        for r in rows:
            want = re.match(self.NUM, r["ratio_text"]).group(0)
            cell = re.sub(r"<[^>]+>", "", build.ratio_cell(r))
            got = re.match(self.NUM, cell).group(0)  # the ratio token only, so "0.99–1.00×" can never pass for "1.00×"
            self.assertEqual(got, want, (r["workload"], r["transport"], r["ratio_text"], cell))

    def test_every_hero_label_prints_the_readme_ratio(self):
        import re
        svg = build.chart_hero(SHOWCASE)
        labels = re.findall(r'class="t-[a-z]+"[^>]*>([^<]*)</text>', svg)
        hero = {(r["workload"], r["transport"]): r for r in self.rows()}
        seen = 0
        for (wl, t), r in hero.items():
            if wl not in build.HERO or t not in ("emulator", "usb"):
                continue
            want = re.match(self.NUM, r["ratio_text"]).group(0)
            tokens = [m.group(0) for l in labels for m in [re.search(self.NUM, l)] if m]
            self.assertIn(want, tokens, (wl, t, want, labels))
            seen += 1
        self.assertGreater(seen, 5)

    def test_gated_hero_pair_says_why_it_has_no_ratio(self):
        svg = build.chart_hero(SHOWCASE)
        self.assertIn("86.4 ms \u00b7 no ratio (stock drift 39.6%)", svg)


class Repo(unittest.TestCase):
    def test_committed_page_is_up_to_date_and_small(self):
        self.assertEqual(build.main(["--check"]), 0)
        total = sum((ROOT / "site" / f).stat().st_size for f in ("index.html", "style.css"))
        self.assertLess(total, 80 * 1024)

    def test_no_third_party_or_private_strings(self):
        html = (ROOT / "site" / "index.html").read_text()
        for bad in ("http://", "cdn.", "googleapis", "/Users/", "SM-S"):
            self.assertNotIn(bad, html)
        import re
        for u in re.findall(r'(?:src|href)="(https?://[^"]+)"', html):
            self.assertTrue(u.startswith("https://github.com/uselflabs/adb2"), u)


SHOWCASE = json.loads((ROOT / "bench" / "showcase.json").read_text())


def attrs(svg, tag="rect"):
    import re
    return [dict(re.findall(r'([\w-]+)="([^"]*)"', m)) for m in re.findall(rf"<{tag} ([^>]*data-ms[^>]*)>", svg)]


class Charts(unittest.TestCase):
    def rows(self):
        return {(r["workload"], r["transport"]): r for c in SHOWCASE["classes"] for r in c["rows"]}

    def test_hero_bars_equal_json_values_and_are_linked(self):
        svg = build.chart_hero(SHOWCASE)
        bars = attrs(svg)
        self.assertEqual(len(bars), 2 * 2 * len(build.HERO))
        rows = self.rows()
        for b in bars:
            r = rows[(b["data-wl"], b["data-t"])]
            side = r["stock"] if b["data-side"] == "stock" else r["adb2"]
            self.assertAlmostEqual(float(b["data-ms"]), side["median_ms"], places=2)
        for d in {r[k]["dir"] for r in rows.values() for k in ("stock", "adb2") if r.get(k)}:
            pass
        import re
        for u in re.findall(r'href="([^"]+)"', svg):
            self.assertTrue(u.startswith(build.REPO), u)
            self.assertTrue((ROOT / u[len(build.REPO):]).exists(), u)

    def test_hero_passthrough_is_neutral_and_labelled_via_stock(self):
        svg = build.chart_hero(SHOWCASE)
        rows = self.rows()
        for b in attrs(svg):
            r = rows[(b["data-wl"], b["data-t"])]
            if b["data-side"] == "adb2":
                self.assertEqual("bar-pass" in b["class"], bool(r["adb2"]["passthrough"]), b)
        self.assertIn("via stock", svg)
        self.assertIn("log scale", svg)
        # USB pm list: its two stock runs drift 39.6% (> 15%), so no ratio is drawn for it, only the bare numbers
        self.assertRegex(svg, r'usb, adb2: 86\.4 ms</title></rect></a><text [^>]*class="vl"[^>]*>86\.4 ms \u00b7 no ratio \(stock drift 39\.6%\)</text>')

    def test_every_svg_is_accessible_and_responsive(self):
        for svg in (build.chart_hero(SHOWCASE), build.chart_split(SHOWCASE), build.chart_session(build.load_session(ROOT))):
            self.assertIn("<title", svg)
            self.assertIn("<desc", svg)
            self.assertIn("viewBox=", svg)
            self.assertNotIn(' width="', svg.split(">")[0])

    def test_no_label_runs_past_the_viewbox(self):
        import re
        for svg in (build.chart_hero(SHOWCASE), build.chart_split(SHOWCASE), build.chart_session(build.load_session(ROOT))):
            vw = float(re.search(r'viewBox="0 0 ([\d.]+)', svg).group(1))
            for xs, body in re.findall(r'<text x="([\d.]+)"[^>]*text-anchor="start">([^<]*)</text>', svg):
                self.assertLessEqual(float(xs) + 6.8 * len(body), vw, body)  # ~6.8 px per char at 12.5px

    def test_session_bars_equal_medians_of_the_raw_sample_files(self):
        import statistics
        sess = build.load_session(ROOT)
        base = ROOT / "bench/results/perf-audit-pr24/20261220-2130"

        def med(*names):
            v = [float(s) for n in names for s in (base / n).read_text().split()]
            return statistics.median(v)

        want = {
            "stock": med("usb-probe/stock_shell_getprop_dumpall.ms", "usb-probe/after/stock_shell_getprop_dumpall.ms"),
            "warm_dump": med("usb-probe-warmall/warmall_serve_shell_v2_getprop_dumpall.ms"),
            "warm_agent": med("usb-probe-warmall/warmall_serve_getprop_1674_names_one_request.ms"),
            "cold": med("usb-probe/cold_spawn_to_first_batch_total.ms"),
            "cold_deploy": med("usb-probe/coldpush_spawn_to_first_batch_total.ms"),
        }
        svg = build.chart_session(sess)
        got = {b["data-key"]: float(b["data-ms"]) for b in attrs(svg)}
        self.assertEqual(set(got), set(want))
        for k in want:
            self.assertAlmostEqual(got[k], want[k], places=2, msg=k)
        self.assertIn("slower", svg)  # the cold trade-off is visible
        self.assertIn("linear", svg)

    def test_split_segments_add_up_to_stock(self):
        svg = build.chart_split(SHOWCASE)
        rows = self.rows()
        by = {}
        for b in attrs(svg):
            by.setdefault(b["data-t"], {})[b["data-key"]] = float(b["data-ms"])
        for t, seg in by.items():
            r = rows[("d_shell_true", t)]
            self.assertAlmostEqual(seg["kept"], r["adb2"]["median_ms"], places=2)
            self.assertAlmostEqual(seg["kept"] + seg["saved"], r["stock"]["median_ms"], places=2)

    def test_markers_are_filled_and_page_is_small(self):
        html = (ROOT / "site" / "index.html").read_text()
        self.assertNotIn("<!--CHART", html)
        self.assertEqual(html.count("<svg"), 4)  # three charts and the routing diagram
        total = sum((ROOT / "site" / f).stat().st_size for f in ("index.html", "style.css"))
        self.assertLess(total, 80 * 1024)


if __name__ == "__main__":
    unittest.main()
