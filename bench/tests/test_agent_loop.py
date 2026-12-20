import json, pathlib, struct, sys, tempfile, unittest, os
ROOT = pathlib.Path(__file__).resolve().parents[1] / "agent-loop"
sys.path.insert(0, str(ROOT))
os.environ.setdefault("ADB_BENCH_SERIAL", "emulator-0")
os.environ.setdefault("ANDROID_ADB_SERVER_PORT", "5199")
import agent_loop as al
import summarize

PNG = b"\x89PNG\r\n\x1a\n" + b"\x00\x00\x00\rIHDR" + struct.pack(">II", 1080, 2424) + b"\x08\x06\x00\x00\x00"
XML = ('<hierarchy><node index="0" text="Network &amp; internet" resource-id="" bounds="[221,665][566,722]" />'
       '<node index="1" text="" bounds="[0,0][5,5]"/></hierarchy>')


class Parsers(unittest.TestCase):
    def test_png_dims(self):
        self.assertEqual(al.png_dims(PNG), (1080, 2424))

    def test_png_rejects_garbage(self):
        with self.assertRaises(al.Fail):
            al.png_dims(b"not a png at all, just text........")

    def test_find_node_unescapes_and_centres(self):
        self.assertEqual(al.find_node(XML, "Network & internet"), (393, 693))
        self.assertIsNone(al.find_node(XML, "Bluetooth"))

    def test_focus_of(self):
        line = b"  mCurrentFocus=Window{9621999 u0 com.android.settings/com.android.settings.Settings}\n"
        self.assertEqual(al.focus_of(line), "com.android.settings/com.android.settings.Settings")
        self.assertIsNone(al.focus_of(b"  mCurrentFocus=null\n"))


MARK = b"12-20 23:54:17.687 634 652 I ActivityTaskManager: Displayed com.android.settings/.Settings for user 0: +1s192ms\n"


class NoOpGuard(unittest.TestCase):
    """A variant whose force-stop / logcat -c / am start did nothing must not pass."""

    def test_passes_when_restarted_and_one_marker(self):
        al.check_trial_effects("100", "200", MARK)

    def test_same_pid_means_force_stop_or_start_did_nothing(self):
        with self.assertRaises(al.Fail):
            al.check_trial_effects("100", "100", MARK)

    def test_no_pid_after_means_app_not_running(self):
        with self.assertRaises(al.Fail):
            al.check_trial_effects("100", "", MARK)

    def test_stale_marker_from_before_logcat_c(self):
        with self.assertRaises(al.Fail):
            al.check_trial_effects("100", "200", MARK + MARK)

    def test_missing_marker(self):
        with self.assertRaises(al.Fail):
            al.check_trial_effects("100", "200", b"nothing\n")


def run(variant, rnd, ok=True, total=1e9, procs=5, poll_ns=(1e6,), disp=800, over=100.0, steps=None):
    r = {"flow": "trial", "variant": variant, "round": rnd, "ok": ok, "load": "load1 1.00"}
    if ok:
        r.update(total_ns=total, procs=procs, steps=steps or [
            {"name": "a", "ns": total, "procs": procs, "calls": 3, "routes": ["stock"]}],
            facts={"displayed_ms": disp, "polls": 2, "app_bound_ms": 300.0, "overhead_ms": over,
                   "poll_ns": list(poll_ns), "poll_procs": 2})
    else:
        r["error"] = "Fail: boom"
    return r


def write(d, flow, runs):
    with open(os.path.join(d, f"runs-{flow}.jsonl"), "w") as f:
        for r in runs:
            f.write(json.dumps(r) + "\n")


class Summary(unittest.TestCase):
    def setUp(self):
        self._t = tempfile.TemporaryDirectory()
        self.addCleanup(self._t.cleanup)
        self.d = self._t.name

    def test_too_few_valid_runs_is_a_problem(self):
        write(self.d, "trial", [run("stock", i) for i in range(4)] + [run("cli", i) for i in range(5)])
        text, problems = summarize.render(self.d)
        self.assertTrue(any("stock" in p and "4" in p for p in problems), problems)
        self.assertFalse(any("cli" in p for p in problems), problems)

    def test_enough_runs_no_problem(self):
        write(self.d, "trial", [run(v, i) for v in ("stock", "cli") for i in range(5)])
        text, problems = summarize.render(self.d)
        self.assertEqual(problems, [])
        self.assertIn("overhead", text)

    def test_invalid_runs_are_listed_not_hidden(self):
        write(self.d, "trial", [run("stock", i) for i in range(5)] + [run("stock", 9, ok=False)])
        text, _ = summarize.render(self.d)
        self.assertIn("INVALID stock round 9", text)

    def test_missing_displayed_ms_does_not_crash(self):
        write(self.d, "trial", [run("stock", i, disp=None) for i in range(5)])
        text, _ = summarize.render(self.d)
        self.assertIn("n/a", text)

    def test_no_valid_stock_runs_does_not_crash(self):
        write(self.d, "trial", [run("cli", i) for i in range(5)])
        text, problems = summarize.render(self.d)
        self.assertIn("cli", text)

    def test_ratio_is_overhead_over_stock_per_round(self):
        write(self.d, "trial", [run("stock", i, over=200.0) for i in range(5)] + [run("cli", i, over=100.0) for i in range(5)])
        text, _ = summarize.render(self.d)
        self.assertIn("0.50x", text)


if __name__ == "__main__":
    unittest.main()
