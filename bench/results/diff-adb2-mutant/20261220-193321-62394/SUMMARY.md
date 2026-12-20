# diff-adb2-mutant: 15 PASS, 1 FAIL, 0 INVALID, 0 SKIP

| result | case | detail |
|---|---|---|
| PASS | shell-true | stock rc=0 out=0B err=0B |
| PASS | shell-exit7 | stock rc=7 out=0B err=0B |
| PASS | shell-stderr | stock rc=0 out=0B err=2B |
| PASS | shell-stdin-pipe | stock rc=0 out=3B err=0B |
| PASS | exec-out-binary | stock rc=0 out=4096B err=0B |
| PASS | shell-multiarg | stock rc=0 out=4B err=0B |
| PASS | shell-3mb | stock rc=0 out=3145728B err=0B |
| FAIL | sockenv-shell | differs in: NOT-NATIVE(via=stock-adb,) (stock rc=0, bin rc=0) |
| PASS | lflag-shell | stock rc=0 out=3B err=0B |
| PASS | pflag-shell | stock rc=0 out=3B err=0B |
| PASS | tflag-shell | stock rc=0 out=3B err=0B |
| PASS | devices | stock rc=0 out=47B err=0B |
| PASS | devices-l | stock rc=0 out=137B err=0B |
| PASS | bad-serial | stock rc=1 out=0B err=43B |
| PASS | no-device | stock rc=1 out=0B err=32B |
| PASS | multi-device | stock rc=1 out=0B err=35B |
