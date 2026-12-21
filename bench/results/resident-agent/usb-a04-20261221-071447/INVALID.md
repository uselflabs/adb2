# INVALID: aborted in round 3 (harness race, a real product bug)

Rounds 1-2 completed. Round 3's `adb2 agent up` started while round 2's last `miss_trigger`
background start was still running; both pushed the device secret to the same temp name and the
explicit start failed: `pushing the secret failed (exit Some(1)): chmod: .../secret.part: No such
file or directory` (`run.log`). One daemon of this run's secret was still running on the device
after the script's exit trap (`agent down`, then the host secret deleted); it was killed by hand.
Cause not isolated [E]: most likely the background start finished after `agent down` had run.

Cause in code (PR #98 at c341c2b, `crates/adb2-core/src/agent/resident.rs` `start`): the secret is
written to a fixed `{spath}.part`, and the failure branch `rm -f {spath}.part` removes the other
starter's file. Reproduced: `../race-usb-a04-20261221-072530/race.txt` (20/20 concurrent pairs, one
start fails, exit 14). The valid run waits for the start lock before each round's `agent up`:
`../usb-a04-20261221-071755/`.
