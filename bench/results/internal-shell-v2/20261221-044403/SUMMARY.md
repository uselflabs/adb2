# internal-shell-v2 (rerun): emulator-5570 (TCP), 16 rounds, same session, route order rotated per round

| what | route | median ms | min | max |
|---|---|---:|---:|---:|
| agent_deploy | exec | 77.4 | 64.6 | 123.4 |
| agent_deploy | shell_v2_raw | 55.2 | 44.9 | 161.7 |
| agent_deploy | auto | 64.8 | 45.8 | 126.2 |
| agent_deploy | stock_push | 24.4 | 20.9 | 37.3 |
| read_32MiB | exec | 1401.6 | 1003.8 | 2715.6 |
| read_32MiB | shell_v2_raw | 288.8 | 187.0 | 472.7 |

Per-round ratios (exec / shell_v2_raw), median with the minimum round:
- read_32MiB exec/shell_v2_raw: median 5.97x, min round 3.45x, max 9.49x
- agent_deploy exec/shell_v2_raw: median 1.44x, min round 0.56x, max 2.10x
- agent_deploy exec/auto: median 1.39x, min round 0.92x, max 1.68x
- agent_deploy auto/stock_push: median 2.17x (bigger = adb2 slower)

agent_deploy exec / shell_v2_raw force the push route and skip host:features; auto is deploy() as shipped (features query + pick); stock_push is `adb push` of the same 391888-byte file (push only).
