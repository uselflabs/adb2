"""tools/release-sums.py: LF-only checksum lines, and a publish-time check that every archive is verified."""
import hashlib
import importlib.util
import os
import pathlib
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location(
    "release_sums", pathlib.Path(__file__).resolve().parents[2] / "tools" / "release-sums.py"
)
sums = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(sums)


class Sums(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.TemporaryDirectory()
        self.old = os.getcwd()
        os.chdir(self.d.name)

    def tearDown(self):
        os.chdir(self.old)
        self.d.cleanup()

    def mk(self, name, data=b"x"):
        pathlib.Path(name).write_bytes(data)

    def test_write_is_lf_only_and_matches_sha256sum_format(self):
        self.mk("a.tar.gz", b"hello")
        out = sums.write_lines(["a.tar.gz"])
        self.assertEqual(out, hashlib.sha256(b"hello").hexdigest().encode() + b"  a.tar.gz\n")
        self.assertNotIn(b"\r", out)

    def test_check_passes_when_every_archive_is_listed_and_verified(self):
        self.mk("a.zip", b"1")
        self.mk("b.tar.gz", b"2")
        pathlib.Path("S").write_bytes(sums.write_lines(["a.zip", "b.tar.gz"]))
        self.assertEqual(sums.check("S", ["*.zip", "*.tar.gz"], 2), [])

    def test_check_rejects_crlf_lines(self):
        self.mk("a.zip")
        pathlib.Path("S").write_bytes(sums.write_lines(["a.zip"]).replace(b"\n", b"\r\n"))
        self.assertTrue(sums.check("S", ["*.zip"], 1))

    def test_check_rejects_a_missing_unlisted_or_wrong_archive(self):
        self.mk("a.zip", b"1")
        self.mk("b.zip", b"2")
        pathlib.Path("S").write_bytes(sums.write_lines(["a.zip"]))
        self.assertTrue(sums.check("S", ["*.zip"], 2), "b.zip is not listed")
        pathlib.Path("S").write_bytes(sums.write_lines(["a.zip", "b.zip"]))
        self.mk("b.zip", b"tampered")
        self.assertTrue(sums.check("S", ["*.zip"], 2), "hash mismatch")
        pathlib.Path("S").write_bytes(b"")
        self.assertTrue(sums.check("S", ["*.zip"], 2), "empty file verifies nothing")

    def test_check_rejects_a_wrong_count(self):
        self.mk("a.zip")
        pathlib.Path("S").write_bytes(sums.write_lines(["a.zip"]))
        self.assertTrue(sums.check("S", ["*.zip"], 5))

    def test_check_rejects_duplicate_names(self):
        self.mk("a.zip", b"1")
        line = sums.write_lines(["a.zip"])
        pathlib.Path("S").write_bytes(line + line)
        self.assertTrue(any("duplicate" in p for p in sums.check("S", ["*.zip"], 2)))

    def test_check_reports_non_utf8_names_instead_of_crashing(self):
        pathlib.Path("S").write_bytes(b"0" * 64 + b"  \xff.zip\n")
        self.assertTrue(sums.check("S", ["*.zip"], 1))
        pathlib.Path("S").write_bytes(b"\xff\xfe\n")
        self.assertTrue(sums.check("S", ["*.zip"], 1))


if __name__ == "__main__":
    unittest.main()
