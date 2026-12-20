"""How big are the chunks each adbd service hands the host? The server forwards each A_WRTE payload
as one write, so recv() sizes on a slow reader approximate packet sizes (an upper bound on what one
device packet carried, since TCP may coalesce). Reads 8 MiB of zeros via exec:, shell,v2 and sync.
Usage: python3 -I chunk_sizes.py SERIAL PORT"""
import collections, socket, struct, sys, time
SERIAL, PORT = sys.argv[1], int(sys.argv[2])
def req(s, q):
    b = q.encode(); s.sendall(b"%04x" % len(b) + b)
    assert s.recv(4, socket.MSG_WAITALL) == b"OKAY"
def open_svc(svc):
    s = socket.create_connection(("127.0.0.1", PORT), timeout=60)
    req(s, f"host:tport:serial:{SERIAL}"); s.recv(8, socket.MSG_WAITALL); req(s, svc); return s
def sizes(svc):
    s = open_svc(svc); out = []
    while True:
        time.sleep(0.0005)  # let a whole server write land so recv sees it un-split
        c = s.recv(4 << 20)
        if not c: break
        out.append(len(c))
    return out
N = 8 << 20
for name, svc in [("exec:", f"exec:head -c {N} /dev/zero"), ("shell,v2", f"shell,v2,raw:head -c {N} /dev/zero")]:
    sz = sizes(svc); c = collections.Counter(sz)
    print(f"{name:9} recvs={len(sz):6d} total={sum(sz)} median={sorted(sz)[len(sz)//2]} max={max(sz)} top={c.most_common(3)}")
