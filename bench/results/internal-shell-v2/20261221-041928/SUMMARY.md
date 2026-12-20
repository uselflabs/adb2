# internal-shell-v2: emulator-5570 (TCP), 15 interleaved rounds, same session, load1 4-8 (above the 5 gate after start; own builds)

| what | route | n | median ms | min | max |
|---|---|---:|---:|---:|---:|
| agent_deploy | exec | 15 | 71.9 | 63.6 | 129.6 |
| agent_deploy | shell_v2_raw | 15 | 52.6 | 42.5 | 92.5 |
| agent_deploy | stock_push | 15 | 22.7 | 19.5 | 29.3 |
| read_32MiB | exec | 15 | 1628.3 | 1257.7 | 2482.9 |
| read_32MiB | shell_v2_raw | 15 | 227.9 | 187.7 | 414.7 |

agent_deploy = whole deploy() (features, file check, sweep, push, re-check) of the 391888-byte agent from an absent file; stock_push = `adb push` of the same file (push only).
