import json, pathlib, sys, tempfile, unittest
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import showcase
from fixtures import run_dir, PLAN, ADB2_SHA, STOCK_SHA

W = {"d_shell_true": 20.0, "d_shell_x50": 1000.0, "h_devices": 15.0}
A2 = dict(bins="target/release/adb2", date="2026-12-20T10:10:00Z", via="native")


class Base(unittest.TestCase):
    def setUp(self):
        self._t = tempfile.TemporaryDirectory()
        self.addCleanup(self._t.cleanup)
        self.tmp = pathlib.Path(self._t.name)
        self.root = self.tmp / "results"
        self.root.mkdir()
        (self.tmp / "PLAN.md").write_text(PLAN)

    def build(self):
        return showcase.build(self.root, self.tmp / "PLAN.md")

    def md(self):
        return showcase.render_markdown(self.build())

    def row(self, data, workload="d_shell_true", transport="emulator"):
        for c in data["classes"]:
            for r in c["rows"]:
                if r["workload"] == workload and r["transport"] == transport:
                    return r
        self.fail(f"no row {workload}/{transport}")

    def unpaired(self, **adb2_kw):
        """Stock a + adb2 b with the given overrides: the row must carry no ratio."""
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", **{**A2, **adb2_kw}, medians=adb2_kw.pop("medians", None) or {"d_shell_true": 5.0})
        r = self.row(self.build())
        self.assertIsNone(r["ratio"], r)
        return r


class Pairing(Base):
    def test_ratio_from_same_session_pair(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_true": 5.0, "d_shell_x50": 10.0})
        r = self.row(self.build(), "d_shell_x50")
        self.assertEqual(r["ratio"], 100.0)
        self.assertEqual((r["stock"]["median_ms"], r["adb2"]["median_ms"]), (1000.0, 10.0))  # medians, not means (mean is 1.05x)
        self.assertEqual(r["stock"]["label"], "M")
        self.assertTrue(r["adb2"]["dir"].endswith("adb2/b") and r["stock"]["dir"].endswith("stock-adb/a"))
        self.assertEqual(r["ratio_kind"], "native")

    def test_markdown_paired_row_has_both_dirs_and_M(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_true": 5.0})
        md = self.md()
        row = [l for l in md.splitlines() if l.startswith("| B |")][0]
        self.assertIn("5.0 ms vs stock 20.0 ms = 4.0× [M]", row)
        self.assertIn("adb2 `bench/results/adb2/b` vs stock `bench/results/stock-adb/a`", md)

    def test_stock_shown_is_the_paired_run(self):
        run_dir(self.root, "stock-adb", "base", date="2026-12-01T10:00:00Z", session="OLD", medians={**W, "h_version": 1.0})
        run_dir(self.root, "stock-adb", "b", medians={"d_shell_true": 40.0})
        run_dir(self.root, "adb2", "c", **A2, medians={"d_shell_true": 10.0})
        r = self.row(self.build())
        self.assertEqual((r["stock"]["median_ms"], r["stock"]["dir"], r["ratio"]), (40.0, "bench/results/stock-adb/b", 4.0))

    def test_refuses_ratio_without_stock_pair(self):
        run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_true": 5.0})
        r = self.row(self.build())
        self.assertEqual((r["ratio"], r["adb2"], r["ratio_text"]), (None, None, "not measured"))

    def test_window_is_an_extra_bound(self):
        run_dir(self.root, "stock-adb", "a", medians=W, date="2026-12-20T07:00:00Z")
        run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_true": 5.0})
        self.assertIsNone(self.row(self.build())["ratio"])

    def test_refuses_other_serial_and_other_transport(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", **{**A2, "serial": "emulator-5584"}, medians={"d_shell_true": 5.0})
        run_dir(self.root, "adb2-usb", "c", **{**A2, "transport": "USB (usb:0-1)", "serial": "R5"}, medians={"d_shell_true": 5.0})
        d = self.build()
        self.assertIsNone(self.row(d)["ratio"])
        usb = self.row(d, transport="usb")  # the usb row exists, with no stock and no ratio
        self.assertEqual((usb["ratio"], usb["stock"]), (None, None))

    def test_invalid_stock_never_a_pair_and_reason_is_clean(self):
        run_dir(self.root, "stock-adb", "a", medians=W, invalid="# INVALID as a baseline\nbusy host\n")
        run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_true": 5.0})
        d = self.build()
        self.assertIsNone(self.row(d)["ratio"])
        self.assertEqual(d["excluded"][0]["reason"], "INVALID as a baseline")

    def test_unparseable_or_naive_date_is_unpaired_not_a_crash(self):
        run_dir(self.root, "stock-adb", "a", medians=W, date="2026-12-20T10:00:00")
        run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_true": 5.0})
        self.assertIsNone(self.row(self.build())["ratio"])

    def test_every_session_proof_is_required(self):
        for name, kw in {"no session": dict(session=None), "other session": dict(session="S2"),
                         "no boot_id": dict(boot_id=None), "rebooted": dict(boot_id="boot-2"),
                         "other stock binary": dict(stock_sha="0" * 64)}.items():
            with self.subTest(name):
                self.tearDown_root()
                run_dir(self.root, "stock-adb", "a", medians=W)
                run_dir(self.root, "adb2", "b", **{**A2, **kw}, medians={"d_shell_true": 5.0})
                self.assertIsNone(self.row(self.build())["ratio"])

    def tearDown_root(self):
        import shutil
        shutil.rmtree(self.root)
        self.root.mkdir()

    def test_usb_port_or_link_change_is_unpaired(self):
        run_dir(self.root, "stock-adb-usb", "a", serial="R5", transport="USB (usb:0-1)", usb_link="480 Mb/s", medians=W)
        run_dir(self.root, "adb2-usb", "b", **{**A2, "serial": "R5", "transport": "USB (usb:0-1)"}, usb_link="5000 Mb/s", medians={"d_shell_true": 5.0})
        self.assertIsNone(self.row(self.build(), transport="usb")["ratio"])

    def test_different_hyperfine_command_is_unpaired(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        d = run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_true": 5.0})
        j = json.loads((d / "d_shell_true.json").read_text())
        j["results"][0]["command"] = "target/release/adb2 -s emulator-5580 shell"
        (d / "d_shell_true.json").write_text(json.dumps(j))
        self.assertIsNone(self.row(self.build())["ratio"])


class Devices(Base):
    """One column per physical device, keyed by the result label's device suffix (`-usb`, `-usb-a04`)."""

    def usb(self, device, serial, stock_ms, adb2_ms, link="480 Mb/s", session="S"):
        suf = "usb" + (f"-{device}" if device else "")
        kw = dict(serial=serial, transport="USB (usb:1-1)", usb_link=link, session=session)
        run_dir(self.root, f"stock-adb-{suf}", "a", medians={"d_shell_true": stock_ms}, **kw)
        run_dir(self.root, f"adb2-{suf}", "b", **{**A2, **kw}, medians={"d_shell_true": adb2_ms})

    def test_each_usb_device_keeps_its_own_column_and_ratio(self):
        run_dir(self.root, "stock-adb", "e", medians=W)
        run_dir(self.root, "adb2", "f", **A2, medians={"d_shell_true": 10.0})
        self.usb("a04", "usb-a04", 100.0, 50.0, session="S-a04")
        self.usb("", "R5", 40.0, 8.0, session="S-s24")
        data = self.build()
        self.assertEqual([t["id"] for t in data["transports"]], ["emulator", "usb", "usb-a04"])
        self.assertEqual(self.row(data, transport="usb")["ratio"], 5.0)
        self.assertEqual(self.row(data, transport="usb-a04")["ratio"], 2.0)
        self.assertEqual(self.row(data, transport="emulator")["ratio"], 2.0)

    def test_labels_s24_unchanged_a04_named_and_in_markdown(self):
        self.usb("a04", "usb-a04", 100.0, 50.0)
        self.usb("", "R5", 40.0, 8.0, session="S2")
        labels = {t["id"]: t["label"] for t in self.build()["transports"]}
        self.assertEqual(labels, {"usb": "USB 2.0", "usb-a04": "USB (Galaxy A04-class, USB 2.0)"})
        head = [l for l in self.md().splitlines() if l.startswith("| Class")][0]
        self.assertIn("Stock, USB 2.0 [M]", head)
        self.assertIn("Stock, USB (Galaxy A04-class, USB 2.0) [M]", head)

    def test_usb_order_is_stable_whatever_the_directory_order(self):
        self.usb("zz", "z", 10.0, 5.0)
        self.usb("a04", "a", 10.0, 5.0, session="S2")
        self.usb("", "R5", 10.0, 5.0, session="S3")
        self.assertEqual([t["id"] for t in self.build()["transports"]], ["usb", "usb-a04", "usb-zz"])

    def test_invalid_device_run_is_excluded_not_a_column(self):
        run_dir(self.root, "stock-adb-usb-a04", "a", serial="usb-a04", transport="USB (usb:1-1)", medians=W, invalid="# bad link")
        data = self.build()
        self.assertEqual(data["transports"], [])
        self.assertEqual([e["reason"] for e in data["excluded"]], ["bad link"])


class Roles(Base):
    def test_stock_label_with_adb2_binary_is_refused(self):
        run_dir(self.root, "stock-adb", "a", bins="target/release/adb2", medians={"d_shell_true": 6.0})
        d = self.build()
        self.assertIn("disagrees with binary identity", d["excluded"][0]["reason"])
        self.assertEqual(d["transports"], [])

    def test_adb2_label_with_stock_binary_is_refused(self):
        run_dir(self.root, "adb2-as-adb", "a", bins="adb", medians={"d_shell_true": 6.0})
        self.assertEqual(len(self.build()["excluded"]), 1)

    def test_adb2_installed_as_adb_is_judged_by_sha(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2-as-adb", "b", bins="adb", bin_sha=ADB2_SHA, via="native", date="2026-12-20T10:10:00Z",
                medians={"d_shell_true": 5.0})
        self.assertEqual(self.row(self.build())["ratio"], 4.0)  # commands normalise: bin path differs from none

    def test_legacy_runs_without_sha_are_stock_only_baselines(self):
        run_dir(self.root, "stock-adb", "a", shas=False, session=None, boot_id=None, verify=False, medians=W)
        run_dir(self.root, "adb2", "b", shas=False, session=None, boot_id=None, bins="target/release/adb2", medians={"d_shell_true": 5.0})
        d = self.build()
        r = self.row(d)
        self.assertEqual((r["stock"]["median_ms"], r["ratio"]), (20.0, None))
        self.assertIn("verification not recorded", r["caveats"])


class Via(Base):
    def test_missing_via_means_no_ratio(self):
        r = self.unpaired(via=None)
        self.assertEqual(r["ratio_text"], "no ratio (path unknown)")

    def test_anything_but_exact_native_is_unknown(self):
        for v in ("Native", "unknown", "native stock-adb", "mixed"):
            with self.subTest(v):
                self.tearDown_root()
                self.assertEqual(self.unpaired(via=v)["ratio_text"], "no ratio (path unknown)")

    def tearDown_root(self):
        import shutil
        shutil.rmtree(self.root)
        self.root.mkdir()

    def test_per_workload_via_not_per_label(self):
        run_dir(self.root, "stock-adb", "a", medians={"d_shell_true": 20.0, "d_push_100m": 200.0})
        run_dir(self.root, "adb2", "b", **{**A2, "via": {"d_shell_true": "native", "d_push_100m": "stock-adb"}},
                medians={"d_shell_true": 7.0, "d_push_100m": 180.0})
        d = self.build()
        self.assertEqual(self.row(d)["ratio_kind"], "native")
        push = self.row(d, "d_push_100m")
        self.assertEqual((push["ratio_kind"], push["ratio"]), ("passthrough", 1.111))
        self.assertIn("(passthrough via stock adb)", push["ratio_text"])
        self.assertIn("passthrough ratio outside 0.9–1.1: investigate, not a speedup", push["caveats"])

    def test_passthrough_label_does_not_change_anything(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2-passthrough", "b", **A2, medians={"d_shell_true": 5.0})  # via says native
        self.assertEqual(self.row(self.build())["ratio"], 4.0)

    def test_passthrough_in_band_has_no_flag_and_markdown_says_passthrough(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", **{**A2, "via": "stock-adb"}, medians={"d_shell_true": 20.5})
        d = self.build()
        r = self.row(d)
        self.assertEqual(r["ratio_text"], "0.98× (passthrough via stock adb)")
        self.assertEqual(r["caveats"], [])
        self.assertIn("0.98× (passthrough via stock adb)", showcase.render_markdown(d))


class Skips(Base):
    def case(self, **kw):
        run_dir(self.root, "stock-adb", "a", medians=W)
        d = run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_true": 2.0})
        return d

    def test_na_file_is_n_a(self):
        d = self.case()
        (d / "d_shell_true.na").write_text("verification failed\n")
        r = self.row(self.build())
        self.assertEqual((r["ratio"], r["adb2"]), (None, None))
        self.assertEqual(r["ratio_text"], "n/a (.na: verification failed)")
        self.assertIn("n/a (.na: verification failed)", self.md())

    def test_verify_fail_or_missing_pass_is_n_a(self):
        for log, reason in (("FAIL d_shell_true\n", "verify.log has FAIL"), ("PASS h_version\n", "verify.log lacks PASS")):
            with self.subTest(log):
                self.tearDown_root()
                d = self.case()
                (d / "verify.log").write_text(log)
                self.assertEqual(self.row(self.build())["ratio_text"], f"n/a ({reason})")

    def tearDown_root(self):
        import shutil
        shutil.rmtree(self.root)
        self.root.mkdir()

    def test_adb2_without_verify_log_is_n_a(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", **A2, verify=False, medians={"d_shell_true": 2.0})
        self.assertEqual(self.row(self.build())["ratio_text"], "n/a (no verify.log)")

    def test_nonzero_exit_code_is_n_a(self):
        d = self.case()
        j = json.loads((d / "d_shell_true.json").read_text())
        j["results"][0]["measurements"][3]["exit_code"] = 1
        (d / "d_shell_true.json").write_text(json.dumps(j))
        self.assertEqual(self.row(self.build())["ratio_text"], "n/a (hyperfine exit_code != 0)")

    def test_stock_side_failures_remove_the_pair(self):
        run_dir(self.root, "stock-adb", "a", medians=W, verify=False)
        (self.root / "stock-adb/a/verify.log").write_text("FAIL d_shell_true\nPASS d_shell_x50\nPASS h_devices\n")
        run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_true": 2.0})
        r = self.row(self.build())
        self.assertEqual((r["ratio"], r["stock"]), (None, None))
        self.assertTrue(r["na"])


class Caveats(Base):
    def test_notes_caveats_propagate_and_usb_label(self):
        run_dir(self.root, "stock-adb-usb", "a", serial="R5CX", transport="USB (usb:0-1)", medians=W,
                notes="# Provisional USB baseline\n- **Link is USB 2.0: 480 Mb/s**\n")
        r = self.row(self.build(), transport="usb")
        self.assertIn("provisional", r["caveats"])
        self.assertIn("USB 2.0 link", r["caveats"])
        self.assertEqual(r["stock"]["transport"], "USB 2.0")

    def test_noisy_is_stddev_over_mean(self):
        for sd, noisy in ((0.26, False), (0.27, True)):  # mean = 1.05 * median, so 0.26 < 0.25 * mean < 0.27
            with self.subTest(sd):
                self.tearDown_root()
                run_dir(self.root, "stock-adb", "a", medians=W, sd=sd)
                self.assertEqual(showcase.NOISY in self.row(self.build())["caveats"], noisy)

    def tearDown_root(self):
        import shutil
        shutil.rmtree(self.root)
        self.root.mkdir()

    def test_load_threshold_and_unknown_load(self):
        for load, expect in (("4.0", None), ("4.1", "host loaded (loadavg 4.1)"), (None, "loadavg unknown")):
            with self.subTest(load):
                self.tearDown_root()
                run_dir(self.root, "stock-adb", "a", medians=W, load=load)
                cav = self.row(self.build())["caveats"]
                self.assertEqual(any(c.startswith(("host loaded", "loadavg")) for c in cav), expect is not None)
                if expect:
                    self.assertIn(expect, cav)

    def test_adb2_row_caveats_are_rendered_in_readme(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", **A2, load="9.5", notes="Provisional.\n", medians={"d_shell_true": 5.0})
        md = self.md()
        self.assertIn("Caveat, `shell true` (emulator): provisional; host loaded (loadavg 9.5)", md)
        self.assertIn("[1]‡", md)

    def test_missed_cause_and_auto_flag(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_x50": 400.0, "d_shell_true": 9.0},
                missed="d_shell_x50: agent still forks per op\n")
        d = self.build()
        self.assertEqual(self.row(d, "d_shell_x50")["missed"], "agent still forks per op")
        self.assertEqual(self.row(d, "d_shell_x50")["target_missed"], {"target_ms": 11.0, "cause": "agent still forks per op"})
        self.assertEqual(self.row(d)["target_missed"], {"target_ms": 7.0, "cause": "not recorded"})
        self.assertIsNone(self.row(d, "h_devices")["target_missed"])
        self.assertIn("target missed (not recorded)", showcase.render_markdown(d))

    def test_target_met_is_not_flagged(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_true": 6.0})
        self.assertIsNone(self.row(self.build())["target_missed"])


class Sessions(Base):
    def test_bimodal_is_a_range_or_refused(self):
        run_dir(self.root, "stock-adb", "a", date="2026-12-20T10:00:00Z", medians={"d_uidump": 2104.0})
        run_dir(self.root, "stock-adb", "b", date="2026-12-20T10:20:00Z", medians={"d_uidump": 2723.0})
        run_dir(self.root, "adb2", "c", **{**A2, "date": "2026-12-20T10:25:00Z"}, medians={"d_uidump": 1000.0})
        r = self.row(self.build(), "d_uidump")
        self.assertIsNone(r["ratio"])
        self.assertEqual(r["ratio_range"], [2.104, 2.723])
        self.assertEqual(r["ratio_text"], "2.10–2.72×")
        self.assertEqual(r["stock_range"]["min_ms"], 2104.0)

    def test_bimodal_with_one_stock_run_is_refused(self):
        run_dir(self.root, "stock-adb", "a", medians={"d_uidump": 2104.0})
        run_dir(self.root, "adb2", "c", **A2, medians={"d_uidump": 1000.0})
        r = self.row(self.build(), "d_uidump")
        self.assertEqual((r["ratio"], r["ratio_range"]), (None, None))
        self.assertIn("bimodal", r["ratio_text"])

    def test_bimodal_baseline_shows_min_max(self):
        run_dir(self.root, "stock-adb", "a", date="2026-12-20T10:00:00Z", medians={"d_uidump": 2104.0})
        run_dir(self.root, "stock-adb", "b", date="2026-12-20T10:20:00Z", medians={"d_uidump": 2723.0})
        self.assertIn("2104–2723 ms (bimodal)", self.md())

    def test_newest_unpaired_adb2_run_is_listed_not_hidden(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_true": 5.0})
        run_dir(self.root, "adb2", "c", **{**A2, "date": "2026-12-22T10:00:00Z", "session": "S9"}, medians={"d_shell_true": 30.0})
        d = self.build()
        r = self.row(d)
        self.assertIsNone(r["ratio"])
        self.assertEqual(r["unpaired_adb2_dirs"], ["bench/results/adb2/c"])
        self.assertEqual(r["superseded_adb2_dirs"], ["bench/results/adb2/b"])
        md = showcase.render_markdown(d)
        self.assertIn("`bench/results/adb2/c`", md)
        self.assertIn("`bench/results/adb2/b`", md)

    def test_baseline_counts_only_real_workloads(self):
        run_dir(self.root, "stock-adb", "x", date="2026-12-20T09:00:00Z", medians={"d_shell_true": 50.0, "x_floor": 1.0, "x_other": 1.0})
        run_dir(self.root, "stock-adb", "y", date="2026-12-20T10:00:00Z", medians={"d_shell_true": 20.0, "h_devices": 15.0})
        self.assertEqual(self.row(self.build())["stock"]["dir"], "bench/results/stock-adb/y")

    def test_numbers_are_rounded_once(self):
        run_dir(self.root, "stock-adb", "a", medians={"d_shell_true": 20.0004})
        run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_true": 3.0})
        r = self.row(self.build())
        self.assertEqual(r["ratio"], 6.667)
        self.assertEqual(r["stock"]["median_ms"], 20.0)

    def test_compat_counts_include_invalid_and_skip(self):
        d = self.root / "diff-x" / "t"
        d.mkdir(parents=True)
        (d / "env.txt").write_text("date: 2026-12-20T10:00:00Z\n")
        (d / "results.tsv").write_text("PASS\ta\tb\nINVALID\tc\td\nSKIP\te\tf\nSKIP\tg\th\n")
        run_dir(self.root, "stock-adb", "a", medians=W)
        self.assertIn("1 PASS, 0 FAIL, 1 INVALID, 2 SKIP", self.md())


class Readme(Base):
    def test_idempotent_rewrite_preserves_surroundings(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        md = self.md()
        readme = "before\n" + showcase.START + "\nold\n" + showcase.END + "\nafter\n"
        once = showcase.rewrite_readme(readme, md)
        self.assertEqual(once, showcase.rewrite_readme(once, md))
        self.assertTrue(once.startswith("before\n") and once.endswith("after\n"))
        self.assertNotIn("old", once)
        self.assertIn("not measured", once)

    def test_missing_markers_is_error(self):
        with self.assertRaises(ValueError):
            showcase.rewrite_readme("no markers", "x")

    def test_targets_are_tagged_estimates(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        md = self.md()
        self.assertIn("[E]", md)
        self.assertIn("[M]", md)
        self.assertEqual([c for c in self.build()["classes"] if c["id"] == "C"][0]["target"]["tag"], "E")

    def test_check_detects_changes_in_verify_na_and_notes(self):
        d = run_dir(self.root, "stock-adb", "a", medians=W)
        readme, js = self.tmp / "README.md", self.tmp / "s.json"
        readme.write_text(showcase.START + "\n" + showcase.END + "\n")
        args = ["--results", str(self.root), "--plan", str(self.tmp / "PLAN.md"), "--readme", str(readme), "--json", str(js)]
        self.assertEqual(showcase.main(args), 0)
        self.assertEqual(showcase.main(args + ["--check"]), 0)
        for name, change in (("verify.log", lambda: (d / "verify.log").write_text("PASS d_shell_true\nPASS d_shell_x50\nPASS h_devices\n# x\n")),
                             ("NOTES.md", lambda: (d / "NOTES.md").write_text("new note\n")),
                             ("na", lambda: (d / "h_devices.na").write_text("verification failed\n"))):
            with self.subTest(name):
                change()
                self.assertEqual(showcase.main(args + ["--check"]), 1)
                showcase.main(args)
                self.assertEqual(showcase.main(args + ["--check"]), 0)
        self.assertIn("new note", js.read_text())



class StockDrift(Base):
    """adb-bench: a stock run is valid only if a second same-session stock run agrees within 15%; ratio is a range vs all."""
    def two_stock(self, m1, m2, adb2_ms, w="d_screencap"):
        run_dir(self.root, "stock-adb", "a", date="2026-12-20T10:00:00Z", medians={w: m1})
        run_dir(self.root, "stock-adb", "b", date="2026-12-20T10:20:00Z", medians={w: m2})
        run_dir(self.root, "adb2", "c", **{**A2, "date": "2026-12-20T10:25:00Z"}, medians={w: adb2_ms})
        return self.row(self.build(), w)

    def test_issue_numbers_render_a_range_not_a_bare_1_2x(self):
        r = self.two_stock(578.7, 627.7, 541.1)
        self.assertEqual(r["ratio_range"], [1.069, 1.16])
        self.assertEqual(r["ratio_text"], "1.07–1.16×")
        self.assertNotIn("1.2×", r["ratio_text"])
        self.assertEqual(r["ratio_kind"], "native")
        self.assertEqual(r["stock_drift_pct"], 8.5)

    def test_markdown_shows_range_and_every_stock_dir(self):
        self.two_stock(578.7, 627.7, 541.1)
        md = self.md()
        self.assertIn("= 1.07–1.16× [M]", md)
        self.assertNotIn("= 1.2×", md)
        self.assertIn("bench/results/stock-adb/a", md)
        self.assertIn("bench/results/stock-adb/b", md)

    def test_drift_over_15_percent_has_no_ratio(self):
        r = self.two_stock(100.0, 120.0, 50.0)
        self.assertEqual((r["ratio"], r["ratio_range"]), (None, None))
        self.assertEqual(r["ratio_text"], "no ratio (stock drift 20.0%)")
        self.assertIn("no ratio (stock drift 20.0%)", self.md())

    def test_drift_exactly_15_percent_is_shown(self):
        r = self.two_stock(100.0, 115.0, 50.0)
        self.assertEqual(r["ratio_text"], "2.00–2.30×")

    def test_single_stock_run_keeps_single_ratio(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", **A2, medians={"d_shell_true": 5.0})
        r = self.row(self.build())
        self.assertEqual((r["ratio"], r["ratio_range"], r["ratio_text"]), (4.0, None, "4.0×"))

    def test_passthrough_range_keeps_the_tag(self):
        run_dir(self.root, "stock-adb", "a", date="2026-12-20T10:00:00Z", medians={"d_shell_true": 20.0})
        run_dir(self.root, "stock-adb", "b", date="2026-12-20T10:20:00Z", medians={"d_shell_true": 21.0})
        run_dir(self.root, "adb2", "c", **{**A2, "via": "stock-adb", "date": "2026-12-20T10:25:00Z"}, medians={"d_shell_true": 23.0})
        r = self.row(self.build())
        self.assertEqual(r["ratio_text"], "0.87–0.91× (passthrough via stock adb)")
        self.assertEqual(r["ratio_kind"], "passthrough")

    def test_bimodal_is_not_drift_gated(self):
        r = self.two_stock(2104.0, 2723.0, 1000.0, w="d_uidump")
        self.assertEqual(r["ratio_text"], "2.10–2.72×")

    def test_caveats_come_from_every_stock_run_the_range_uses(self):
        run_dir(self.root, "stock-adb", "a", date="2026-12-20T10:00:00Z", load="7.01", medians={"d_screencap": 100.0})
        run_dir(self.root, "stock-adb", "b", date="2026-12-20T10:20:00Z", medians={"d_screencap": 105.0})
        run_dir(self.root, "adb2", "c", **{**A2, "date": "2026-12-20T10:25:00Z"}, medians={"d_screencap": 50.0})
        r = self.row(self.build(), "d_screencap")
        self.assertIn("host loaded (loadavg 7.01)", r["caveats"])  # the farther stock run, not the nearest one
        self.assertIn("host loaded (loadavg 7.01)", self.md())

    def test_noisy_from_the_farther_stock_run(self):
        run_dir(self.root, "stock-adb", "a", date="2026-12-20T10:00:00Z", sd=0.5, medians={"d_screencap": 100.0})
        run_dir(self.root, "stock-adb", "b", date="2026-12-20T10:20:00Z", medians={"d_screencap": 105.0})
        run_dir(self.root, "adb2", "c", **{**A2, "date": "2026-12-20T10:25:00Z"}, medians={"d_screencap": 50.0})
        r = self.row(self.build(), "d_screencap")
        self.assertIn(showcase.NOISY, r["caveats"])  # only run a (farther) is noisy

    def test_equal_ends_collapse_to_one_number(self):
        r = self.two_stock(100.0, 100.4, 50.0)
        self.assertEqual(r["ratio_text"], "2.00–2.01×")

    def test_identical_ends_collapse_to_one_number(self):
        r = self.two_stock(100.0, 100.0, 50.0)
        self.assertEqual(r["ratio_text"], "2.00×")

    def test_gated_row_still_shows_both_numbers_and_the_reason(self):
        self.two_stock(100.0, 120.0, 50.0)
        self.assertIn("50.0 ms vs stock 100.0–120.0 ms (no ratio (stock drift 20.0%))", self.md())


if __name__ == "__main__":
    unittest.main()
