import json, pathlib, sys, tempfile, unittest
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import showcase
from fixtures import run_dir, PLAN

W = {"d_shell_true": 20.0, "d_shell_x50": 1000.0, "h_devices": 15.0}


class Base(unittest.TestCase):
    def setUp(self):
        self._t = tempfile.TemporaryDirectory()
        self.addCleanup(self._t.cleanup)
        self.root = pathlib.Path(self._t.name) / "results"
        self.root.mkdir()
        (pathlib.Path(self._t.name) / "PLAN.md").write_text(PLAN)

    def build(self):
        return showcase.build(self.root, pathlib.Path(self._t.name) / "PLAN.md")

    def row(self, data, workload, transport="emulator"):
        for c in data["classes"]:
            for r in c["rows"]:
                if r["workload"] == workload and r["transport"] == transport:
                    return r
        self.fail(f"no row {workload}/{transport}")


class Pairing(Base):
    def test_ratio_from_same_session_pair(self):
        run_dir(self.root, "stock-adb", "20261220-100000", medians=W)
        run_dir(self.root, "adb2", "20261220-101000", bins="adb2", date="2026-12-20T10:10:00Z",
                medians={"d_shell_true": 5.0, "d_shell_x50": 10.0})
        r = self.row(self.build(), "d_shell_x50")
        self.assertEqual(r["ratio"], 100.0)
        self.assertEqual(r["stock"]["median_ms"], 1000.0)
        self.assertEqual(r["adb2"]["median_ms"], 10.0)
        self.assertEqual(r["stock"]["label"], "M")
        self.assertTrue(r["adb2"]["dir"].endswith("adb2/20261220-101000"))
        self.assertTrue(r["stock"]["dir"].endswith("stock-adb/20261220-100000"))

    def test_refuses_ratio_without_stock_pair(self):
        run_dir(self.root, "adb2", "20261220-101000", bins="adb2", date="2026-12-20T10:10:00Z",
                medians={"d_shell_true": 5.0})
        r = self.row(self.build(), "d_shell_true")
        self.assertIsNone(r["ratio"])
        self.assertIsNone(r["adb2"])
        self.assertEqual(r["ratio_text"], "not measured")

    def test_refuses_stale_stock_outside_window(self):
        run_dir(self.root, "stock-adb", "a", medians=W, date="2026-12-20T05:00:00Z")
        run_dir(self.root, "adb2", "b", bins="adb2", date="2026-12-20T10:10:00Z", medians={"d_shell_true": 5.0})
        self.assertIsNone(self.row(self.build(), "d_shell_true")["ratio"])

    def test_refuses_other_serial_or_transport(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", bins="adb2", serial="emulator-5584", date="2026-12-20T10:10:00Z",
                medians={"d_shell_true": 5.0})
        run_dir(self.root, "adb2-usb", "c", bins="adb2", transport="USB (usb:0-1)", date="2026-12-20T10:10:00Z",
                medians={"d_shell_true": 5.0})
        d = self.build()
        self.assertIsNone(self.row(d, "d_shell_true")["ratio"])

    def test_invalid_stock_never_a_pair(self):
        run_dir(self.root, "stock-adb", "a", medians=W, invalid="# INVALID\nbusy host\n")
        run_dir(self.root, "adb2", "b", bins="adb2", date="2026-12-20T10:10:00Z", medians={"d_shell_true": 5.0})
        d = self.build()
        self.assertIsNone(self.row(d, "d_shell_true")["ratio"])
        self.assertEqual(d["excluded"][0]["reason"], "# INVALID")

    def test_missing_date_is_unpaired(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        p = run_dir(self.root, "adb2", "b", bins="adb2", medians={"d_shell_true": 5.0})
        (p / "env.txt").write_text("bin: adb2 label: adb2\nserial: emulator-5580\ntransport: emulator TCP\n")
        self.assertIsNone(self.row(self.build(), "d_shell_true")["ratio"])


class Passthrough(Base):
    def test_passthrough_is_one_x_never_speedup(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2-passthrough", "b", bins="target/release/adb2", date="2026-12-20T10:10:00Z",
                medians={"d_shell_true": 10.0})  # even if it were 2x "faster"
        r = self.row(self.build(), "d_shell_true")
        self.assertTrue(r["adb2"]["passthrough"])
        self.assertIsNone(r["ratio"])
        self.assertEqual(r["ratio_text"], "~1× (passthrough via stock adb)")

    def test_env_via_stock_marks_passthrough(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", bins="adb2", date="2026-12-20T10:10:00Z",
                medians={"d_shell_true": 20.0}, extra_env="via: stock-adb\n")
        self.assertTrue(self.row(self.build(), "d_shell_true")["adb2"]["passthrough"])


class Caveats(Base):
    def test_notes_caveats_propagate(self):
        run_dir(self.root, "stock-adb-usb", "a", serial="R5CX", transport="USB (usb:0-1)", medians=W,
                notes="# Provisional USB baseline\n- **Link is USB 2.0: 480 Mb/s**\n- Host was loaded\n")
        r = self.row(self.build(), "d_shell_true", "usb")
        self.assertIn("provisional", r["caveats"])
        self.assertIn("USB 2.0 link", r["caveats"])
        self.assertEqual(r["stock"]["transport"], "USB 2.0")

    def test_noisy_flag(self):
        d = run_dir(self.root, "stock-adb", "a", medians=W)
        (d / "d_shell_true.json").write_text(json.dumps({"results": [{"command": "x", "median": .02,
            "mean": .02, "stddev": .01, "min": .01, "max": .05, "times": [.02] * 5}]}))
        self.assertIn("noisy (stddev > 25% of mean)", self.row(self.build(), "d_shell_true")["caveats"])

    def test_missed_cause(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        run_dir(self.root, "adb2", "b", bins="adb2", date="2026-12-20T10:10:00Z",
                medians={"d_shell_x50": 400.0}, missed="d_shell_x50: agent still forks per op\n")
        r = self.row(self.build(), "d_shell_x50")
        self.assertEqual(r["missed"], "agent still forks per op")


class Readme(Base):
    def test_idempotent_rewrite_preserves_surroundings(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        data = self.build()
        md = showcase.render_markdown(data)
        readme = "before\n" + showcase.START + "\nold\n" + showcase.END + "\nafter\n"
        once = showcase.rewrite_readme(readme, md)
        twice = showcase.rewrite_readme(once, md)
        self.assertEqual(once, twice)
        self.assertTrue(once.startswith("before\n") and once.endswith("after\n"))
        self.assertNotIn("old", once)
        self.assertIn("not measured", once)

    def test_missing_markers_is_error(self):
        with self.assertRaises(ValueError):
            showcase.rewrite_readme("no markers", "x")

    def test_targets_are_tagged_estimates(self):
        run_dir(self.root, "stock-adb", "a", medians=W)
        md = showcase.render_markdown(self.build())
        self.assertIn("[E]", md)
        self.assertIn("[M]", md)
        c = [c for c in self.build()["classes"] if c["id"] == "C"][0]
        self.assertEqual(c["target"]["tag"], "E")


if __name__ == "__main__":
    unittest.main()
