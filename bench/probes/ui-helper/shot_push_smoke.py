#!/usr/bin/env python3
"""One helper process, in order (#169, library outside the jar): capture asks for the library, `ui
dump` works without it, the library is pushed, capture works, `ui dump` works again. Same pid all
through. Untimed, saves no screen content.

  python3 -I -B bench/probes/ui-helper/shot_push_smoke.py SHOT_PROOF SERIAL JAR OUTDIR

SHOT_PROOF is the shot_proof.py to take Helper, shot and the phone guards from; its environment
rules apply (SHOT_PHONE_LEASE=1 and ADB_USB=0 on server 5146).
"""
import struct, sys

path, serial, jar, out = sys.argv[1:5]
src = open(path).read()
head = src[:src.index('\nsay("mode", mode')]  # everything but the dispatch
sys.argv = [path, "smoke", serial, jar, out]
g = {"__name__": "shot_proof", "__file__": path}
exec(compile(head, path, "exec"), g)
verdict, shot, describe = g["verdict"], g["shot"], g["describe"]

h = g["Helper"](jar)
pid = h.pid()
c = h.conn()


def dump(what):
    st, p = c.call(0x20, struct.pack("<I", 1000), rid=50)
    verdict(what, st == 0 and b"</hierarchy>" in p, f"status {st}, {len(p)} B")


st, p = shot(c, 1)
verdict("before the push: capture answers no_library", st == 1 and p.startswith(b"no_library\n"), describe(st, p))
abi, sha, name = g["wanted"](p)
dump("before the push: ui dump works")
h.put(name, g["library"](jar, abi, sha))
st, p = shot(c, 2)
verdict("after the push: capture works", st == 0 and p.startswith(g["PNG"]), describe(st, p if st else b"x" * len(p)))
dump("after the push: ui dump works")
verdict("one helper process served all of it", pid.isdigit() and h.pid() == pid)
g["say"](f"  library {abi} sha256 {sha}")
h.stop()
g["say"]("VERDICT", "PASS" if not g["failed"] else f"FAIL: {g['failed']}")
sys.exit(1 if g["failed"] else 0)
