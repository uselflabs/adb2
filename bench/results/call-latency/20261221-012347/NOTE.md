# Second run of the session (drift check)

Host load1 3.79 at start, 8.62 at the end; it rose during the hyperfine block. The raw-protocol
routes (`routes.tsv`, `device_spawn.tsv`) agree with `20261221-012204` in order and roughly in ratio.
The CLI block does NOT pass the adb-bench 15% stock-drift rule (stock `shell true` 25.97 vs 18.40 ms,
+41%), so `cli.tsv` and `passthrough.tsv` here are indicative only; the CLI numbers cited in
`docs/research/call-latency.md` come from `20261221-012204`.
