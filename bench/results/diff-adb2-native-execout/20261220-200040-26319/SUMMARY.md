# diff-adb2-native-execout: 30 PASS, 0 FAIL, 0 INVALID, 0 SKIP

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
| PASS | exec-out-png | stock rc=0 out=1330979B err=0B |
| PASS | shell-multiarg | stock rc=0 out=4B err=0B |
| PASS | shell-3mb | stock rc=0 out=3145728B err=0B |
| PASS | sockenv-shell | stock rc=0 out=3B err=0B |
| PASS | lflag-shell | stock rc=0 out=3B err=0B |
| PASS | pflag-shell | stock rc=0 out=3B err=0B |
| PASS | tflag-shell | stock rc=0 out=3B err=0B |
| PASS | devices | stock rc=0 out=68B err=0B |
| PASS | devices-l | stock rc=0 out=248B err=0B |
| PASS | bad-serial | stock rc=1 out=0B err=43B |
| PASS | no-device | stock rc=1 out=0B err=32B |
| PASS | devices-empty | stock rc=0 out=26B err=0B |
| PASS | devices-badusage | stock rc=1 out=0B err=22B |
| PASS | exec-out-nosuch | stock rc=255 out=0B err=45B |
| PASS | exec-out-nodevice | stock rc=255 out=0B err=34B |
| PASS | exec-out-unauth | stock rc=255 out=0B err=175B |
| PASS | exec-out-offline | stock rc=255 out=0B err=22B |
| PASS | shell-unauth | stock rc=1 out=0B err=173B |
| PASS | shell-offline | stock rc=1 out=0B err=20B |
| PASS | devices-down | stock rc=0 out=26B err=77B |
| PASS | multi-device | stock rc=1 out=0B err=35B |
| PASS | exec-out-multi | stock rc=255 out=0B err=37B |
