# adb2 (agent entry point)

A Rust reimplementation of Google's `adb`: native `shell`, `exec-out` and `devices`, everything else passed through to stock adb, a typed `--json` mode, and a warm `adb2 serve --stdio` JSON-RPC session. Pre-alpha.

## Using adb2 (you are an agent driving a device)

Read [docs/agents/USING-ADB2.md](docs/agents/USING-ADB2.md) first: which entry point to use, the envelope, exit codes, serve methods, recipes, known limits. The exact contract is [docs/agents/cli-contract.md](docs/agents/cli-contract.md); the serve wire protocol is [docs/agent-protocol.md](docs/agent-protocol.md). Machine-readable index: [llms.txt](llms.txt). What is covered today vs planned, per workflow: [docs/COVERAGE.md](docs/COVERAGE.md).

## Working on adb2 (you are changing this repo)

Read [CLAUDE.md](CLAUDE.md): evidence rule, shared-machine safety (private adb port 5130-5199, never 5037), layout rules, workflow. Plan and targets: [docs/PLAN.md](docs/PLAN.md); decisions: `docs/adr/`.

```sh
cargo build --workspace
cargo nextest run --workspace
cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --check
python3 -I -B -m unittest discover -s bench/tests     # bench + site generators
python3 -I -B bench/showcase.py --check               # README table and bench/showcase.json
python3 -I -B site/build.py --check                   # site/index.html (regenerate: drop --check)
```

The README table and `site/index.html` are generated from `bench/results/`. Edit `site/index.template.html` or `site/style.css`, then run `python3 -I -B site/build.py`.
Every number needs a saved run in `bench/results/` ([M]), a cited source ([C]) or an [E] tag.
