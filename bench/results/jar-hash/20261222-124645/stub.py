"""An adb server that refuses everything: enough for `adb2 ui dump` to reach open(), and no further."""
import socketserver
class H(socketserver.BaseRequestHandler):
    def handle(self):
        n = self.request.recv(4)
        if n:
            self.request.recv(int(n, 16))
            self.request.sendall(b"FAIL0004stub")
socketserver.ThreadingTCPServer.allow_reuse_address = True
socketserver.ThreadingTCPServer(("127.0.0.1", 5130), H).serve_forever()
