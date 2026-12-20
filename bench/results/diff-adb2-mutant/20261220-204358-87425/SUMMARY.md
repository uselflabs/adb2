# diff-adb2-mutant: 25 PASS, 11 FAIL, 0 INVALID, 0 SKIP

| result | case | detail |
|---|---|---|
| PASS | shell-true | stock rc=0 out=0B err=0B |
| PASS | shell-exit7 | stock rc=7 out=0B err=0B |
| PASS | shell-stderr | stock rc=0 out=0B err=2B |
| PASS | shell-stdin-pipe | stock rc=0 out=3B err=0B |
| FAIL | exec-out-binary | differs in: out err rc (stock rc=0, bin rc=255) |
| FAIL | exec-out-3mb | differs in: out err rc (stock rc=0, bin rc=255) |
| FAIL | exec-out-quote | differs in: out err rc (stock rc=0, bin rc=255) |
| FAIL | exec-out-stdin | differs in: out err rc (stock rc=0, bin rc=255) |
| FAIL | exec-out-png | differs in: out(first 33B) err rc (stock rc=0, bin rc=255) |
| PASS | shell-multiarg | stock rc=0 out=4B err=0B |
| PASS | shell-3mb | stock rc=0 out=3145728B err=0B |
| PASS | sockenv-shell | stock rc=0 out=3B err=0B |
| PASS | lflag-shell | stock rc=0 out=3B err=0B |
| PASS | pflag-shell | stock rc=0 out=3B err=0B |
| PASS | tflag-shell | stock rc=0 out=3B err=0B |
| PASS | devices | stock rc=0 out=89B err=0B |
| PASS | devices-l | stock rc=0 out=359B err=0B |
| PASS | sockenv-devices | stock rc=0 out=89B err=0B |
| PASS | lflag-devices | stock rc=0 out=359B err=0B |
| PASS | pflag-devices | stock rc=0 out=89B err=0B |
| PASS | bad-serial | stock rc=1 out=0B err=43B |
| PASS | no-device | stock rc=1 out=0B err=32B |
| PASS | devices-empty | stock rc=0 out=26B err=0B |
| PASS | devices-badusage | stock rc=1 out=0B err=22B |
| FAIL | exec-out-nosuch | differs in: err (stock rc=255, bin rc=255) |
| PASS | exec-out-nodevice | stock rc=255 out=0B err=34B |
| FAIL | exec-out-unauth | differs in: err (stock rc=255, bin rc=255) |
| FAIL | exec-out-offline | differs in: err (stock rc=255, bin rc=255) |
| PASS | shell-unauth | stock rc=1 out=0B err=173B |
| PASS | shell-offline | stock rc=1 out=0B err=20B |
| PASS | devices-down | stock rc=0 out=26B err=77B |
| FAIL | stale-devices | differs in: out err rc WRONG-VIA(want stock-adb, got native,) |
| FAIL | stale-exec-out | differs in: err WRONG-VIA(want stock-adb, got native,) |
| PASS | multi-device | stock rc=1 out=0B err=35B |
| PASS | exec-out-multi | stock rc=255 out=0B err=37B |
| FAIL | tflag-exec-out | differs in: out err rc (stock rc=0, bin rc=255) |
