Host cost of hashing the embedded UI helper jar (#169). M-series Mac, release build, load1 8-12,
one fresh process per call. `adb2 ui dump` reaches open() and is then refused, so no device is used.

in-process-hash.txt  run.py: temporary phase marks around sha256 (never committed). `old` embeds the
                     21 KB jar of origin/main, `new` the 878 KB jar; both hash on each call. 300
                     calls each. Port 5130 turned out to be held by another adb server, which
                     answered "device not found" in the stub's place; the hash precedes the connect.
before-after.txt     ab.py: no marks, own stub on 5139, 600 rounds in random order. `before` is
                     c4bb328 (hashes per call), `after` e829641 (digest from the build).
Hashes per call, counted with the marks on the API 37 emulator before the fix: warm 1, cold 3 with
the jar already there, cold 4 when it is pushed.
