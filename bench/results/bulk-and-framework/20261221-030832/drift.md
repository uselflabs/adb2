Drift vs ../20261221-025107 (run A). Medians in ms. Stock rows all within 15%.

| workload | run A | run B | drift |
|---|---:|---:|---:|
| small: stock adb push | 200.4 | 206.4 | +3.0% |
| small: raw sync v1 pipelined | 184.3 | 188.1 | +2.1% |
| small: tar over exec: | 244.0 | 255.9 | +4.9% |
| small: tar over shell,v2 stdin | 33.0 | 34.6 | +4.8% |
| skip: stock adb push --sync | 25.5 | 26.9 | +5.5% |
| skip: exec: size+mtime listing | 13.2 | 13.6 | +3.0% |
| skip: exec: md5sum listing | 23.0 | 21.5 | -6.5% |
| stream: pull: stock adb pull -Z | 471.9 | 504.8 | +7.0% |
| stream: pull: raw sync RECV v1 | 481.7 | 487.0 | +1.1% |
| stream: pull: raw exec:cat (= exec-out) | 4532.9 | 4993.8 | +10.2% |
| stream: pull: raw shell,v2:cat | 703.6 | 738.2 | +4.9% |
| stream: push: stock adb push -Z | 200.5 | 203.9 | +1.7% |
| stream: push: raw sync SEND v1 | 191.6 | 198.8 | +3.8% |
| stream: push: raw shell,v2 stdin > file | 292.7 | 300.0 | +2.5% |
| stream: push: raw exec: stdin (head -c) > file | 3997.6 | 4591.7 | +14.9% |
| pty: exec: | 1290.1 | 1625.5 | +26.0% |
| pty: shell,raw: | 1282.4 | 1620.2 | +26.3% |
| pty: shell,v2,pty: | 2121.1 | 2490.7 | +17.4% |
| pty: shell,v2,raw: | 191.4 | 229.5 | +19.9% |
