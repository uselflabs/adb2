import re, sys, glob
S = "/private/tmp/claude-501/s/375343187251/scratchpad/a04/logs"
load = []
for f in ("triple1-load.txt", "triple-load.txt", "chain-load.txt"):
    for ln in open(f"{S}/{f}"):
        m = re.match(r"(\S+) \{ ([\d.]+) .* rustc=(\d+)", ln)
        if m: load.append((m[1], float(m[2]), int(m[3])))
state = [ln.split() for ln in open(f"{S}/state.txt")]
runs = []
for f in ("triple1.log", "triple.log", "chain.log"):
    cur = None
    for ln in open(f"{S}/{f}"):
        m = re.match(r"start (\w+) (\S+)", ln)
        if m: cur = (m[1], m[2])
        m = re.match(r"end (\w+) (\S+)", ln)
        if m and cur: runs.append((cur[0], cur[1], m[2])); cur = None
for kind, a, b in runs:
    w = [x for x in load if a <= x[0] <= b]
    st = [x for x in state if a <= x[0] <= b]
    bad5037 = sum(1 for x in st if x[1] != "5037=")
    badph = sum(1 for x in st if x[2] != "phone=device" or x[3] != "tid=transport_id:4")
    mx = max(x[1] for x in w); rus = sum(1 for x in w if x[2])
    ok = mx < 6 and bad5037 == 0 and badph == 0 and (st or a < "23:32")
    print(f"{kind:5} {a}-{b} load1 start {w[0][1]:.2f} max {mx:.2f} samples {len(w)} rustc-samples {rus} "
          f"state-samples {len(st)} 5037-listener {bad5037} phone-bad {badph} -> {'VALID' if ok else 'INVALID'}")
