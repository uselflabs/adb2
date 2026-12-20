# diff-adb2-stub: 0 PASS, 10 FAIL, 0 SKIP

| result | case | detail |
|---|---|---|
| FAIL | shell-true | differs in: err rc (stock rc=0, bin rc=2) |
| FAIL | shell-exit7 | differs in: err rc (stock rc=7, bin rc=2) |
| FAIL | shell-stderr | differs in: err rc (stock rc=0, bin rc=2) |
| FAIL | shell-stdin-pipe | differs in: out err rc (stock rc=0, bin rc=2) |
| FAIL | exec-out-binary | differs in: out err rc (stock rc=0, bin rc=2) |
| FAIL | devices | differs in: out err rc (stock rc=0, bin rc=2) |
| FAIL | devices-l | differs in: out err rc (stock rc=0, bin rc=2) |
| FAIL | bad-serial | differs in: err rc (stock rc=1, bin rc=2) |
| FAIL | no-device | differs in: err rc (stock rc=1, bin rc=2) |
| FAIL | multi-device | differs in: err rc (stock rc=1, bin rc=2) |
