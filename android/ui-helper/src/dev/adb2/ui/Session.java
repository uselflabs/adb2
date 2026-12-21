package dev.adb2.ui;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.security.GeneralSecurityException;
import java.security.MessageDigest;
import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;

/**
 * Server side of the authenticated session of the resident agent, in Java, with no android.*
 * imports so the host JVM can test it against the same vectors as the Rust side
 * (docs/agent-protocol.md, "Resident agent"; crates/adb2-proto/src/auth.rs).
 *
 * <pre>
 * server -> "A2AL" u16 1 nonce_s[16]
 * client -> nonce_c[16] HMAC(secret, "adb2-c" nonce_s nonce_c)
 * server -> u16 n  hello[n]  HMAC(secret, "adb2-s" nonce_s nonce_c hello)
 * then   -> frame || HMAC(k_dir, u64le counter || frame)       frame = u32le len, kind, u32le id, payload
 * </pre>
 * k_c2s = HMAC(secret, "adb2-k1" ns nc), k_s2c = HMAC(secret, "adb2-k2" ns nc); counters are
 * implicit and per direction. One Session per connection; not thread safe (one reader, and writers
 * must serialise their own calls to seal).
 */
public final class Session {
    public static final int MAX_FRAME = 16 * 1024 * 1024;
    public static final int GREETING_LEN = 22;
    /** Sent in place of the greeting by a helper at its connection limit (adb2_proto::ui::BUSY). */
    public static final byte[] BUSY = {'A', '2', 'B', 'Y'};
    public static final int CLIENT_HELLO_LEN = 48;
    private static final int TAG_LEN = 32;

    public static final class AuthException extends Exception {
        public AuthException(String m) {
            super(m);
        }
    }

    public static final class Frame {
        public final int kind;
        public final int id;
        public final byte[] payload;

        Frame(int kind, int id, byte[] payload) {
            this.kind = kind;
            this.id = id;
            this.payload = payload;
        }
    }

    private final byte[] secret;
    private final byte[] ns;
    private final byte[] hello;
    private byte[] kRecv; // client -> server
    private byte[] kSend; // server -> client
    private long recvCtr;
    private long sendCtr;

    public Session(byte[] secret, byte[] nonceS, byte[] hello) {
        this.secret = secret;
        this.ns = nonceS;
        this.hello = hello;
    }

    /** Lower-case hex. Locale.ROOT: the default locale may use other digits or separators (A04: "1067,22"). */
    public static String hex(byte[] b) {
        StringBuilder sb = new StringBuilder();
        for (byte x : b) sb.append(String.format(java.util.Locale.ROOT, "%02x", x));
        return sb.toString();
    }

    public static byte[] hmac(byte[] key, byte[]... parts) {
        try {
            Mac m = Mac.getInstance("HmacSHA256");
            m.init(new SecretKeySpec(key, "HmacSHA256"));
            for (byte[] p : parts) m.update(p);
            return m.doFinal();
        } catch (GeneralSecurityException e) {
            throw new IllegalStateException(e);
        }
    }

    /** {idle_ms, ttl_secs or -1} of a dump request (4 or 8 bytes, little endian, unsigned), else null. */
    public static long[] parseDump(byte[] p) {
        if (p.length != 4 && p.length != 8) return null;
        java.nio.ByteBuffer b = java.nio.ByteBuffer.wrap(p).order(java.nio.ByteOrder.LITTLE_ENDIAN);
        long idle = b.getInt() & 0xffffffffL;
        return new long[] {idle, p.length == 8 ? (b.getInt() & 0xffffffffL) : -1};
    }

    /**
     * {Long idle_ms, String path} of a dump_file request: u32le idle_ms, then the UTF-8 path, which
     * must be absolute, at most 4096 bytes, and free of NUL and control characters. Else null.
     */
    public static Object[] parseDumpFile(byte[] p) {
        if (p.length < 5 || p.length > 4 + 4096) return null;
        java.nio.ByteBuffer b = java.nio.ByteBuffer.wrap(p).order(java.nio.ByteOrder.LITTLE_ENDIAN);
        long idle = b.getInt() & 0xffffffffL;
        String path = new String(p, 4, p.length - 4, java.nio.charset.StandardCharsets.UTF_8);
        if (path.charAt(0) != '/') return null;
        for (int i = 0; i < path.length(); i++) {
            if (path.charAt(i) < 0x20 || path.charAt(i) == 0x7f) return null;
        }
        return new Object[] {idle, path};
    }

    /**
     * Whether writing the dump to `f` from this process is what `uiautomator dump f` would do in
     * the caller's shell: the last component is missing or a regular file and not a link, and the
     * directory it lives in does not resolve into /proc, /dev or /sys (names for the writer's own
     * streams: `/proc/self/fd/1`, `/dev/stdout`, `/dev/tty` are a different thing here than in
     * the client's command). A parent that is a link elsewhere (`/sdcard`) is fine.
     */
    public static boolean servable(File f) {
        try {
            File parent = f.getParentFile();
            if (parent == null) return false;
            String dir = parent.getCanonicalPath() + "/";
            for (String bad : new String[] {"/proc/", "/dev/", "/sys/"}) {
                if (dir.startsWith(bad)) return false;
            }
            java.nio.file.Path p = f.toPath();
            if (java.nio.file.Files.isSymbolicLink(p)) return false;
            return !java.nio.file.Files.exists(p, java.nio.file.LinkOption.NOFOLLOW_LINKS)
                    || java.nio.file.Files.isRegularFile(p, java.nio.file.LinkOption.NOFOLLOW_LINKS);
        } catch (IOException | RuntimeException e) {
            return false;
        }
    }

    public byte[] greeting() {
        ByteBuffer b = ByteBuffer.allocate(GREETING_LEN).order(ByteOrder.LITTLE_ENDIAN);
        b.put(new byte[] {'A', '2', 'A', 'L'}).putShort((short) 1).put(ns);
        return b.array();
    }

    /** Verify the 48-byte client hello; the reply to send is hello + proof. Nothing is sent on failure. */
    public byte[] acceptClient(byte[] clientHello) throws AuthException {
        if (clientHello.length != CLIENT_HELLO_LEN) throw new AuthException("short client hello");
        byte[] nc = java.util.Arrays.copyOfRange(clientHello, 0, 16);
        byte[] got = java.util.Arrays.copyOfRange(clientHello, 16, CLIENT_HELLO_LEN);
        byte[] want = hmac(secret, "adb2-c".getBytes(), ns, nc);
        if (!MessageDigest.isEqual(want, got)) throw new AuthException("bad proof");
        ByteBuffer out = ByteBuffer.allocate(2 + hello.length + TAG_LEN).order(ByteOrder.LITTLE_ENDIAN);
        out.putShort((short) hello.length).put(hello);
        out.put(hmac(secret, "adb2-s".getBytes(), ns, nc, hello));
        kRecv = hmac(secret, "adb2-k1".getBytes(), ns, nc);
        kSend = hmac(secret, "adb2-k2".getBytes(), ns, nc);
        return out.array();
    }

    private static byte[] u64(long v) {
        return ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putLong(v).array();
    }

    /** One server -> client frame with its tag. */
    public byte[] seal(int kind, int id, byte[] payload) {
        if (payload.length + 5 > MAX_FRAME) throw new IllegalArgumentException("frame too large");
        ByteBuffer f = ByteBuffer.allocate(4 + 5 + payload.length).order(ByteOrder.LITTLE_ENDIAN);
        f.putInt(payload.length + 5).put((byte) kind).putInt(id).put(payload);
        byte[] frame = f.array();
        byte[] tag = hmac(kSend, u64(sendCtr++), frame);
        byte[] out = new byte[frame.length + TAG_LEN];
        System.arraycopy(frame, 0, out, 0, frame.length);
        System.arraycopy(tag, 0, out, frame.length, TAG_LEN);
        return out;
    }

    private static void readFully(InputStream in, byte[] b, int off, int len) throws IOException {
        while (len > 0) {
            int r = in.read(b, off, len);
            if (r < 0) throw new IOException("eof");
            off += r;
            len -= r;
        }
    }

    /** The next client -> server frame, verified. The length is checked before anything is allocated. */
    public Frame open(InputStream in) throws IOException, AuthException {
        byte[] head = new byte[4];
        readFully(in, head, 0, 4);
        long len = ByteBuffer.wrap(head).order(ByteOrder.LITTLE_ENDIAN).getInt() & 0xffffffffL;
        if (len < 5 || len > MAX_FRAME) throw new AuthException("bad frame length");
        byte[] frame = new byte[(int) (4 + len)];
        System.arraycopy(head, 0, frame, 0, 4);
        readFully(in, frame, 4, (int) len);
        byte[] tag = new byte[TAG_LEN];
        readFully(in, tag, 0, TAG_LEN);
        if (!MessageDigest.isEqual(hmac(kRecv, u64(recvCtr), frame), tag)) throw new AuthException("bad mac");
        recvCtr++;
        ByteBuffer b = ByteBuffer.wrap(frame).order(ByteOrder.LITTLE_ENDIAN);
        b.position(4);
        int kind = b.get() & 0xff;
        int id = b.getInt();
        byte[] payload = new byte[(int) len - 5];
        b.get(payload);
        return new Frame(kind, id, payload);
    }
}
