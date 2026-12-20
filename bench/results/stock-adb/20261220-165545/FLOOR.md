| probe | mean ms | median | min | runs |
|---|---:|---:|---:|---:|
| host:devices (no process spawn) | 0.63 | 0.60 | 0.39 | 30 |
| exec:true | 3.65 | 3.54 | 3.19 | 30 |
| shell,v2:true | 4.67 | 3.93 | 3.19 | 30 |
| shell,v2:getprop ro.product.model | 5.60 | 5.53 | 5.01 | 30 |
| abb_exec:package list packages | 2.94 | 2.78 | 2.19 | 30 |
| exec:cmd package list packages | 8.17 | 8.12 | 7.18 | 30 |
| shell,v2: 50x getprop in one shell | 126.33 | 125.74 | 118.64 | 10 |
| persistent sh, 50 sequential round-trips | 184.51 | 183.98 | 176.78 | 10 |
