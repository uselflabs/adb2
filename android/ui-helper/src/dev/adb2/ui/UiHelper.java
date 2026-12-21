package dev.adb2.ui;

import android.app.UiAutomation;
import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.system.Os;
import android.system.StructStat;
import android.view.accessibility.AccessibilityNodeInfo;

import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.concurrent.TimeoutException;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * The resident UI helper: one UiAutomation connection kept open, `dump` and `release` served over
 * the resident agent's authenticated session ({@link Session}). Started by adb2 as the shell uid:
 *
 * <pre>
 * CLASSPATH=/data/local/tmp/adb2-ui-&lt;sha12&gt;.jar:/system/framework/uiautomator.jar \
 *   app_process /system/bin dev.adb2.ui.UiHelper --listen &lt;secret-file&gt; --name &lt;abstract name&gt; [--ttl SECS]
 * </pre>
 *
 * Prints one line on stdout when it accepts, `adb2-ui listening <name> <jar sha256>`, or
 * `adb2-ui error <code> <message>` and exits 1. Requests: crates/adb2-proto/src/ui.rs.
 *
 * Idle TTL: counted from the end of the last request. An open but silent connection does NOT keep
 * the helper alive, because the helper holds the system's only UiAutomation slot (Appium and
 * stock `uiautomator dump` fail while we hold it): an idle `serve` session must not pin it.
 * The dump uses the platform's own AccessibilityNodeInfoDumper, as `uiautomator dump` does
 * (frameworks/base/cmds/uiautomator/cmds/uiautomator/src/.../DumpCommand.java, android-17.0.0_r2).
 */
public final class UiHelper {
    static final int OP_DUMP = 0x20;
    static final int OP_RELEASE = 0x21;
    static final int STATUS_OK = 0;
    static final int STATUS_ERR = 1;
    static final int STATUS_BAD_REQUEST = 2;
    static final int UI_PROTOCOL = 1;
    static final int MAX_CONNECTIONS = 16;
    static final int HANDSHAKE_MS = 2000;

    static byte[] secret;
    static byte[] hello;
    static long ttlMs = 120_000;
    static File dumpFile;
    static int myUid;

    static Object wrapper;
    static UiAutomation ua;
    static Method dumpToFile;

    /** Guards `inflight`, `lastEnd`, `exiting` and every use of {@link #ua}. */
    static final Object lock = new Object();
    static int inflight;
    static long lastEnd = System.nanoTime();
    static boolean exiting;
    static boolean firstDumpDone;
    static final AtomicInteger conns = new AtomicInteger();

    public static void main(String[] args) throws Exception {
        String secretPath = null, name = null;
        for (int i = 0; i < args.length; i++) {
            switch (args[i]) {
                case "--listen": secretPath = args[++i]; break;
                case "--name": name = args[++i]; break;
                case "--ttl": ttlMs = Long.parseLong(args[++i]) * 1000; break;
                default: fail("usage", "unknown argument " + args[i]);
            }
        }
        if (secretPath == null || name == null) fail("usage", "--listen and --name are required");
        myUid = Os.getuid();
        // a root adbd would run files the shell user can write as root (docs/agent-protocol.md)
        if (myUid == 0) fail("root", "refusing to run as root");
        secret = readSecret(secretPath);
        dumpFile = new File(new File(secretPath).getParentFile(), "dump-" + Os.getpid() + ".xml");
        String jar = System.getProperty("java.class.path").split(":")[0];
        byte[] jarSha = sha256(readAll(new File(jar)));
        hello = buildHello(jarSha);

        LocalServerSocket server;
        try {
            // bound before the (slow) UiAutomation connect: a second helper started at the same
            // moment loses here and never reaches the exclusive slot
            server = new LocalServerSocket(name);
        } catch (IOException e) {
            fail("in_use", "abstract name " + name + " is taken: " + e.getMessage());
            return;
        }
        try {
            connect();
        } catch (Throwable t) {
            Throwable c = root(t);
            String m = String.valueOf(c.getMessage());
            fail(m.contains("already registered") ? "already_registered" : "connect", c + ": " + m);
            return;
        }
        System.out.println("adb2-ui listening " + name + " " + hex(jarSha));
        System.out.flush();

        Thread dog = new Thread(UiHelper::watchdog, "ttl");
        dog.setDaemon(true);
        dog.start();
        while (true) {
            final LocalSocket s;
            try {
                s = server.accept();
            } catch (IOException e) {
                continue;
            }
            if (conns.incrementAndGet() > MAX_CONNECTIONS) {
                conns.decrementAndGet();
                closeQuietly(s);
                continue;
            }
            Thread t = new Thread(() -> {
                try {
                    serveConnection(s);
                } catch (Throwable ignored) {
                    // a broken or hostile peer ends its own connection only
                } finally {
                    closeQuietly(s);
                    conns.decrementAndGet();
                }
            }, "conn");
            t.setDaemon(true);
            t.start();
        }
    }

    static void fail(String code, String msg) {
        System.out.println("adb2-ui error " + code + " " + msg.replace('\n', ' '));
        System.out.flush();
        System.exit(1);
    }

    static Throwable root(Throwable t) {
        while (t instanceof InvocationTargetException && t.getCause() != null) t = t.getCause();
        return t;
    }

    /** Same checks as adb2-agent `read_secret`: a regular file of ours, no group/other bits, 32 bytes. */
    static byte[] readSecret(String path) throws Exception {
        StructStat st = Os.lstat(path);
        if ((st.st_mode & 0170000) != 0100000) fail("secret", path + " is not a regular file");
        if (st.st_uid != myUid) fail("secret", path + " is owned by another user");
        if ((st.st_mode & 077) != 0) fail("secret", path + " is accessible by group or others");
        byte[] b = readAll(new File(path));
        if (b.length != 32) fail("secret", path + " is not 32 bytes");
        return b;
    }

    static byte[] buildHello(byte[] jarSha) throws IOException {
        byte[] boot = readBootId().getBytes(StandardCharsets.UTF_8);
        byte[] abi = "ui-helper/1".getBytes(StandardCharsets.UTF_8);
        ByteBuffer b = ByteBuffer.allocate(2 + 32 + 1 + boot.length + 1 + abi.length).order(ByteOrder.LITTLE_ENDIAN);
        b.putShort((short) UI_PROTOCOL).put(jarSha).put((byte) boot.length).put(boot).put((byte) abi.length).put(abi);
        return b.array();
    }

    static String readBootId() {
        try {
            return new String(readAll(new File("/proc/sys/kernel/random/boot_id")), StandardCharsets.UTF_8).trim();
        } catch (IOException e) {
            return "";
        }
    }

    static byte[] sha256(byte[] b) throws Exception {
        return MessageDigest.getInstance("SHA-256").digest(b);
    }

    static String hex(byte[] b) {
        StringBuilder sb = new StringBuilder();
        for (byte x : b) sb.append(String.format("%02x", x));
        return sb.toString();
    }

    static byte[] readAll(File f) throws IOException {
        try (FileInputStream in = new FileInputStream(f)) {
            byte[] b = new byte[(int) f.length()];
            int off = 0;
            while (off < b.length) {
                int r = in.read(b, off, b.length - off);
                if (r < 0) break;
                off += r;
            }
            return off == b.length ? b : java.util.Arrays.copyOf(b, off);
        }
    }

    /** The platform's own wrapper, as DumpCommand uses it (reflection: only android.jar is on the compile path). */
    static void connect() throws Exception {
        Class<?> w = Class.forName("com.android.uiautomator.core.UiAutomationShellWrapper");
        wrapper = w.getConstructor().newInstance();
        w.getMethod("connect").invoke(wrapper);
        w.getMethod("setCompressedLayoutHierarchy", boolean.class).invoke(wrapper, false);
        ua = (UiAutomation) w.getMethod("getUiAutomation").invoke(wrapper);
        Class<?> d = Class.forName("com.android.uiautomator.core.AccessibilityNodeInfoDumper");
        dumpToFile = d.getMethod("dumpWindowToFile", AccessibilityNodeInfo.class, File.class,
                int.class, int.class, int.class);
    }

    /** Frees the system's UiAutomation slot. Callers hold {@link #lock}. */
    static void disconnect() {
        try {
            wrapper.getClass().getMethod("disconnect").invoke(wrapper);
        } catch (Throwable ignored) {
            // exiting anyway: the process death frees the slot too
        }
        dumpFile.delete();
    }

    static void watchdog() {
        while (true) {
            long waitMs;
            synchronized (lock) {
                long idleMs = (System.nanoTime() - lastEnd) / 1_000_000;
                if (inflight == 0 && idleMs >= ttlMs) {
                    exiting = true;
                    disconnect();
                    System.exit(0);
                }
                waitMs = inflight > 0 ? 500 : Math.max(20, ttlMs - idleMs);
            }
            try {
                Thread.sleep(Math.min(waitMs, 1000));
            } catch (InterruptedException ignored) {
                // keep watching
            }
        }
    }

    static void serveConnection(LocalSocket s) throws Exception {
        int uid = s.getPeerCredentials().getUid();
        // a refused uid hears nothing, not even the greeting
        if (uid != 0 && uid != 2000 && uid != myUid) return;
        byte[] nonce = new byte[16];
        new java.security.SecureRandom().nextBytes(nonce);
        Session sess = new Session(secret, nonce, hello);
        InputStream in = s.getInputStream();
        OutputStream out = s.getOutputStream();
        s.setSoTimeout(HANDSHAKE_MS);
        out.write(sess.greeting());
        out.flush();
        byte[] ch = new byte[Session.CLIENT_HELLO_LEN];
        long end = System.nanoTime() + HANDSHAKE_MS * 1_000_000L;
        for (int got = 0; got < ch.length; ) {
            // one deadline for the whole handshake: a peer trickling bytes is dropped too
            long left = (end - System.nanoTime()) / 1_000_000;
            if (left <= 0) return;
            s.setSoTimeout((int) left);
            int r = in.read(ch, got, ch.length - got);
            if (r < 0) return;
            got += r;
        }
        byte[] reply = sess.acceptClient(ch); // a bad proof throws: the peer is dropped, nothing answered
        out.write(reply);
        out.flush();
        s.setSoTimeout(0);
        while (true) {
            Session.Frame f;
            try {
                f = sess.open(in);
            } catch (IOException eof) {
                return;
            }
            boolean release = handle(sess, f, out);
            if (release) return;
        }
    }

    static void send(Session sess, OutputStream out, int kind, int id, byte[] payload) throws IOException {
        byte[] b;
        synchronized (sess) {
            b = sess.seal(kind, id, payload);
        }
        out.write(b);
        out.flush();
    }

    static byte[] err(String code, String msg) {
        return (code + "\n" + msg).getBytes(StandardCharsets.UTF_8);
    }

    /** True when the connection and process are done (release). */
    static boolean handle(Session sess, Session.Frame f, OutputStream out) throws Exception {
        synchronized (lock) {
            if (exiting) return true;
            inflight++;
        }
        boolean release = false;
        try {
            if (f.kind == OP_DUMP) {
                if (f.payload.length != 4) {
                    send(sess, out, STATUS_BAD_REQUEST, f.id, err("bad_request", "dump takes a u32 idle_ms"));
                } else {
                    long idle = ByteBuffer.wrap(f.payload).order(ByteOrder.LITTLE_ENDIAN).getInt() & 0xffffffffL;
                    byte[] xml;
                    try {
                        xml = dump(idle);
                    } catch (TimeoutException e) {
                        send(sess, out, STATUS_ERR, f.id, err("not_idle", "no idle state within " + idle + " ms (10 s limit)"));
                        return false;
                    } catch (NoRootException e) {
                        send(sess, out, STATUS_ERR, f.id, err("no_root", e.getMessage()));
                        return false;
                    } catch (Throwable t) {
                        Throwable c = root(t);
                        send(sess, out, STATUS_ERR, f.id, err("other", c.toString()));
                        return false;
                    }
                    send(sess, out, STATUS_OK, f.id, xml);
                }
            } else if (f.kind == OP_RELEASE) {
                synchronized (lock) {
                    exiting = true;
                    // disconnect first: once the OK is out the caller may start a stock dump at once
                    disconnect();
                }
                send(sess, out, STATUS_OK, f.id, new byte[0]);
                release = true;
            } else {
                send(sess, out, STATUS_BAD_REQUEST, f.id, err("bad_request", "unknown op " + f.kind));
            }
        } finally {
            synchronized (lock) {
                inflight--;
                lastEnd = System.nanoTime();
            }
        }
        if (release) System.exit(0);
        return release;
    }

    static final class NoRootException extends Exception {
        NoRootException(String m) {
            super(m);
        }
    }

    static byte[] dump(long idleMs) throws Exception {
        synchronized (lock) {
            if (idleMs > 0) ua.waitForIdle(idleMs, 10_000); // throws TimeoutException, as DumpCommand's idle wait
            AccessibilityNodeInfo root = ua.getRootInActiveWindow();
            // The bridge may not be ready right after connect (DumpCommand's comment): retry for at
            // most 1 s, on the first call only. Later calls report a missing root at once.
            if (root == null && !firstDumpDone) {
                for (int i = 0; i < 20 && root == null; i++) {
                    Thread.sleep(50);
                    root = ua.getRootInActiveWindow();
                }
            }
            firstDumpDone = true;
            if (root == null) throw new NoRootException("the active window has no root node");
            // DumpCommand takes rotation and size from the real display 0
            Class<?> dmg = Class.forName("android.hardware.display.DisplayManagerGlobal");
            Object g = dmg.getMethod("getInstance").invoke(null);
            android.view.Display disp = (android.view.Display) dmg.getMethod("getRealDisplay", int.class).invoke(g, 0);
            android.graphics.Point p = new android.graphics.Point();
            disp.getRealSize(p);
            dumpFile.delete(); // a stale file can never be mistaken for this dump
            dumpToFile.invoke(null, root, dumpFile, disp.getRotation(), p.x, p.y);
            if (!dumpFile.exists()) throw new IllegalStateException("the dumper wrote no file");
            return readAll(dumpFile);
        }
    }

    static void closeQuietly(LocalSocket s) {
        try {
            s.close();
        } catch (IOException ignored) {
            // nothing left to do
        }
    }
}
