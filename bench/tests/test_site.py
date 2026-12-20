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


class Repo(unittest.TestCase):
    def test_committed_page_is_up_to_date_and_small(self):
        self.assertEqual(build.main(["--check"]), 0)
        total = sum((ROOT / "site" / f).stat().st_size for f in ("index.html", "style.css"))
        self.assertLess(total, 50 * 1024)

    def test_no_third_party_or_private_strings(self):
        html = (ROOT / "site" / "index.html").read_text()
        for bad in ("http://", "cdn.", "googleapis", "/Users/", "SM-S"):
            self.assertNotIn(bad, html)
        import re
        for u in re.findall(r'(?:src|href)="(https?://[^"]+)"', html):
            self.assertTrue(u.startswith("https://github.com/uselflabs/adb2"), u)


if __name__ == "__main__":
    unittest.main()
