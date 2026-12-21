import hmac, hashlib, struct
H=lambda k,*p: hmac.new(k,b"".join(p),hashlib.sha256).digest()
x=lambda b:''.join('%02x'%c for c in b)
secret=bytes(range(32)); ns=bytes(range(0xa0,0xb0)); nc=bytes(range(0xb0,0xc0))
print("secret",x(secret)); print("ns",x(ns)); print("nc",x(nc))
print("greeting",x(b"A2AL"+struct.pack("<H",1)+ns))
pc=H(secret,b"adb2-c",ns,nc); print("client", x(nc+pc))
sha=bytes([0xcc])*32; boot=b"0123456789abcdef0123456789abcdef0123"; abi=b"x86_64-linux-android"
hello=struct.pack("<H",2)+sha+bytes([len(boot)])+boot+bytes([len(abi)])+abi
print("hello",x(hello))
ps=H(secret,b"adb2-s",ns,nc,hello); print("server",x(struct.pack("<H",len(hello))+hello+ps))
k1=H(secret,b"adb2-k1",ns,nc); k2=H(secret,b"adb2-k2",ns,nc); print("k1",x(k1),"k2",x(k2))
def frame(kind,i,p): return struct.pack("<IBI",len(p)+5,kind,i)+p
f0=frame(2,7,b"ro.build.id"); print("req",x(f0+H(k1,struct.pack("<Q",0),f0)))
f1=frame(0,7,b"ok"); f2=frame(0,8,b"ok2")
print("resp0",x(f1+H(k2,struct.pack("<Q",0),f1)))
print("resp1",x(f2+H(k2,struct.pack("<Q",1),f2)))
# rfc4231 case 2
print("rfc2",x(H(b"Jefe",b"what do ya want for nothing?")))
print("rfc1",x(H(b"\x0b"*20,b"Hi There")))
