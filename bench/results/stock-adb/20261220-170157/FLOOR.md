| probe | mean ms | median | min | runs |
|---|---:|---:|---:|---:|
| host:devices (no process spawn) | 0.38 | 0.38 | 0.33 | 30 |
| exec:true | 5.92 | 5.54 | 4.67 | 30 |
| shell,v2:true | 5.60 | 5.39 | 4.02 | 30 |
| shell,v2:getprop ro.product.model | 6.84 | 6.88 | 5.49 | 30 |
| abb_exec:package list packages | 3.89 | 3.43 | 2.74 | 30 |
| exec:cmd package list packages | 9.60 | 9.35 | 7.29 | 30 |
| shell,v2: 50x getprop in one shell | 122.41 | 120.80 | 119.09 | 10 |
| persistent sh, 50 sequential round-trips | 192.42 | 194.12 | 179.24 | 10 |

## Output verification (added later the same day, fresh emulator boot; probe bytes vs stock adb)
| verification | bytes (probe) | bytes (stock adb) | result |
|---|---:|---:|---|
| exec:true | 0 | 0 | SAME |
| shell,v2:true exit | 1 | 1 | SAME |
| shell,v2:getprop | 19 | 19 | SAME |
| abb_exec:package list packages (sorted) | 11608 | 11608 | SAME |
| exec:cmd package list packages (sorted) | 11608 | 11608 | SAME |
| 50x getprop | 950 | 950 | SAME |
