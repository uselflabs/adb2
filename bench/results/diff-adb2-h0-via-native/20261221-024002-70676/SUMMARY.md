# diff-adb2-h0-via-native: 27 PASS, 9 FAIL, 0 INVALID, 0 SKIP

| result | case | detail |
|---|---|---|
| PASS | shell-true | stock rc=0 out=0B err=0B |
| PASS | shell-exit7 | stock rc=7 out=0B err=0B |
| PASS | shell-stderr | stock rc=0 out=0B err=2B |
| PASS | shell-stdin-pipe | stock rc=0 out=3B err=0B |
| PASS | exec-out-binary | stock rc=0 out=4096B err=0B |
| PASS | exec-out-3mb | stock rc=0 out=3145728B err=0B |
| PASS | exec-out-quote | stock rc=0 out=14B err=0B |
| PASS | exec-out-stdin | stock rc=0 out=5B err=0B |
| PASS | exec-out-png | stock rc=0 out=1324869B err=0B |
| PASS | shell-multiarg | stock rc=0 out=4B err=0B |
| PASS | shell-3mb | stock rc=0 out=3145728B err=0B |
| PASS | sockenv-shell | stock rc=0 out=3B err=0B |
| PASS | lflag-shell | stock rc=0 out=3B err=0B |
| PASS | pflag-shell | stock rc=0 out=3B err=0B |
| PASS | tflag-shell | stock rc=0 out=3B err=0B |
| PASS | devices | stock rc=0 out=68B err=0B |
| PASS | devices-l | stock rc=0 out=248B err=0B |
| PASS | sockenv-devices | stock rc=0 out=68B err=0B |
| PASS | lflag-devices | stock rc=0 out=248B err=0B |
| PASS | pflag-devices | stock rc=0 out=68B err=0B |
| FAIL | bad-serial | differs in: err (stock rc=1, bin rc=1) |
| FAIL | no-device | differs in: err (stock rc=1, bin rc=1) |
| PASS | devices-empty | stock rc=0 out=26B err=0B |
| FAIL | devices-badusage | differs in: err rc (stock rc=1, bin rc=2) |
| PASS | exec-out-nosuch | stock rc=255 out=0B err=45B |
| PASS | exec-out-nodevice | stock rc=255 out=0B err=34B |
| PASS | exec-out-unauth | stock rc=255 out=0B err=175B |
| PASS | exec-out-offline | stock rc=255 out=0B err=22B |
| FAIL | shell-unauth | differs in: err (stock rc=1, bin rc=1) |
| FAIL | shell-offline | differs in: err (stock rc=1, bin rc=1) |
| FAIL | devices-down | differs in: out err rc WRONG-VIA(want stock-adb, got ) |
| FAIL | stale-devices | differs in: out err rc WRONG-VIA(want stock-adb, got ) |
| FAIL | stale-exec-out | differs in: err rc WRONG-VIA(want stock-adb, got ) |
| FAIL | multi-device | differs in: err (stock rc=1, bin rc=1) |
| PASS | exec-out-multi | stock rc=255 out=0B err=37B |
| PASS | tflag-exec-out | stock rc=0 out=3B err=0B |
