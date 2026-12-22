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
 * The resident UI helper: listens from the start, connects UiAutomation lazily on the first `ui`
 * request and serves `dump`, `release` and the screen capture ({@link Shot}, which needs no
 * UiAutomation) over the resident agent's authenticated session ({@link Session}). Started by adb2
 * as the shell uid:
 *
 * <pre>
 * CLASSPATH=/data/local/tmp/adb2-ui-&lt;8 hex&gt;/adb2-ui-&lt;sha12&gt;.jar:/system/framework/uiautomator.jar \
 *   app_process /system/bin dev.adb2.ui.UiHelper --listen &lt;dir&gt;/secret --name &lt;abstract name&gt; \
 *   [--ttl SECS] [--proc-ttl SECS]
 * </pre>
 *
 * Prints one line on stdout when it accepts, `adb2-ui listening <name> <jar sha256>`, or
 * `adb2-ui error <code> <message>` and exits 1. Requests: crates/adb2-proto/src/ui.rs.
 *
 * Two idle clocks, both counted from the end of the last request (an open but silent connection
 * keeps neither alive); the ui clock counts only ui requests, the process clock every request
 * ({@link Idle}): `--ttl` (default 120) disconnects UiAutomation, which frees the system's
 * only slot (stock `uiautomator dump` and Appium fail while we hold it); `--proc-ttl` (default 300)
 * ends the process. A dump that fails as `other` disconnects UiAutomation before it answers, so
 * the stock recipe can take the slot. `release` disconnects UiAutomation and, unless a capture is
 * in flight ({@link Lifetime#exitForRelease}), ends the process. A foreign owner of the
 * slot is answered as `already_registered` and left alone; the next request tries again.
 * `dump_file` (0x22, ticket #73 slice 2) writes the dump to a client-named absolute path through the
 * same dumper, so `uiautomator dump <path>` can be served byte- and file-identically.
 * The dump uses the platform's own AccessibilityNodeInfoDumper, as `uiautomator dump` does
 * (frameworks/base/cmds/uiautomator/cmds/uiautomator/src/.../DumpCommand.java, android-17.0.0_r2).
 */
public final class UiHelper {
    static final int OP_DUMP = 0x20;
    static final int OP_RELEASE = 0x21;
    static final int OP_DUMP_FILE = 0x22;
    static final int STATUS_OK = 0;
    static final int STATUS_ERR = 1;
    static final int STATUS_BAD_REQUEST = 2;
    static final int UI_PROTOCOL = 1;
    static final int MAX_CONNECTIONS = 16;
    static final int HANDSHAKE_MS = 2000;

    static byte[] secret;
    static byte[] hello;
    static long ttlMs = 120_000;
    static long procTtlMs = 300_000;
    static LocalServerSocket server;
    static File dumpFile;
    static int myUid;

    static Object wrapper;
    static UiAutomation ua;
    static Method dumpToFile;

    /**
     * Guards the UiAutomation state (`ua`, `wrapper`, the dump, disconnect, `undisposedQueues`,
     * `reconnectable`) and the two TTLs. A dump holds it for up to 10 s, so a capture never takes
     * it: the exit flag, the clocks and the capture count are {@link #life}'s, under its own monitor.
     * Lock order: this, then `life`.
     */
    static final Object lock = new Object();
    static final Lifetime life = new Lifetime(lock, System.nanoTime());
    /** Main-looper queues whose native half (an eventfd and an epoll fd) could not be disposed. */
    static int undisposedQueues;
    /** Undisposed queues after which the process ends with its slot instead of reconnecting. */
    static final int MAX_UNDISPOSED = 32;
    static boolean firstDumpDone;
    static boolean reconnectable = true;
    static final AtomicInteger conns = new AtomicInteger();

    public static void main(String[] args) throws Exception {
        String secretPath = null, name = null;
        for (int i = 0; i < args.length; i++) {
            switch (args[i]) {
                case "--listen": secretPath = args[++i]; break;
                case "--name": name = args[++i]; break;
                case "--ttl": ttlMs = Long.parseLong(args[++i]) * 1000; break;
                case "--proc-ttl": procTtlMs = Long.parseLong(args[++i]) * 1000; break;
                default: fail("usage", "unknown argument " + args[i]);
            }
        }
        if (secretPath == null || name == null) fail("usage", "--listen and --name are required");
        if (procTtlMs < ttlMs) procTtlMs = ttlMs; // the process outlives the slot it may hold
        myUid = Os.getuid();
        // a root adbd would run files the shell user can write as root (docs/agent-protocol.md)
        if (myUid == 0) fail("root", "refusing to run as root");
        secret = readSecret(secretPath);
        dumpFile = new File(new File(secretPath).getParentFile(), "dump-" + Os.getpid() + ".xml");
        Shot.dir = new File(secretPath).getParentFile();
        String jar = System.getProperty("java.class.path").split(":")[0];
        byte[] jarSha = sha256(readAll(new File(jar)));
        hello = buildHello(jarSha);

        try {
            // a second helper started at the same moment loses here
            server = new LocalServerSocket(name);
        } catch (IOException e) {
            fail("in_use", "abstract name " + name + " is taken: " + e.getMessage());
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
                if (life.exiting()) {
                    // the listener was closed for a release or TTL exit: wait for System.exit
                    try {
                        Thread.sleep(Long.MAX_VALUE);
                    } catch (InterruptedException ignored) {
                        // exiting anyway
                    }
                }
                continue;
            }
            if (conns.incrementAndGet() > MAX_CONNECTIONS) {
                conns.decrementAndGet();
                refuseBusy(s);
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

    /**
     * At the connection limit: say so, in place of the greeting, to the peers that would have been
     * answered (a refused uid still hears nothing). Four bytes never block on a fresh socket.
     */
    static void refuseBusy(LocalSocket s) {
        try {
            int uid = s.getPeerCredentials().getUid();
            if (uid == 0 || uid == 2000 || uid == myUid) {
                s.getOutputStream().write(Session.BUSY);
                s.getOutputStream().flush();
            }
        } catch (Throwable ignored) {
            // the peer is gone: nothing to tell
        } finally {
            closeQuietly(s);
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
        return Session.hex(b);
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

    static final class AlreadyRegisteredException extends Exception {
        AlreadyRegisteredException(String m) {
            super(m);
        }
    }

    /** The platform's own wrapper, as DumpCommand uses it (reflection: only android.jar is on the compile path). Callers hold {@link #lock}. */
    static void ensureConnected() throws Exception {
        if (ua != null) return;
        // The wrapper's connect() starts its HandlerThread and calls Looper.prepareMainLooper(),
        // which throws on a thread that already has a looper and once the process has a main
        // looper (UiAutomationShellWrapper.java:24-35, android-17.0.0_r2). A fresh thread per
        // connect takes care of the first, clearing sMainLooper (see disconnectUi) of the second.
        final Throwable[] failed = new Throwable[1];
        Thread t = new Thread(() -> {
            try {
                connectOnThisThread();
            } catch (Throwable e) {
                failed[0] = e;
            }
        }, "ui-connect");
        t.start();
        t.join();
        if (failed[0] instanceof Exception) throw (Exception) failed[0];
        if (failed[0] != null) throw new Exception(failed[0]);
    }

    static void connectOnThisThread() throws Exception {
        Object wr = null;
        try {
            Class<?> w = Class.forName("com.android.uiautomator.core.UiAutomationShellWrapper");
            wr = w.getConstructor().newInstance();
            w.getMethod("connect").invoke(wr);
            w.getMethod("setCompressedLayoutHierarchy", boolean.class).invoke(wr, false);
            UiAutomation u = (UiAutomation) w.getMethod("getUiAutomation").invoke(wr);
            Class<?> d = Class.forName("com.android.uiautomator.core.AccessibilityNodeInfoDumper");
            dumpToFile = d.getMethod("dumpWindowToFile", AccessibilityNodeInfo.class, File.class,
                    int.class, int.class, int.class);
            wrapper = wr;
            ua = u;
            firstDumpDone = false; // the null-root retry belongs to the first dump after each connect
        } catch (Throwable t) {
            // connect() may have prepared the main looper and started its thread before it failed:
            // undo both, or every later attempt fails on "already prepared" and leaks a thread
            abandon(wr);
            Throwable c = root(t);
            String m = String.valueOf(c.getMessage());
            if (m.contains("already registered")) throw new AlreadyRegisteredException(m);
            throw new Exception(c.toString(), c);
        }
    }

    static void abandon(Object wr) {
        resetMainLooper();
        if (wr == null) return;
        try {
            java.lang.reflect.Field f = wr.getClass().getDeclaredField("mHandlerThread");
            f.setAccessible(true);
            ((android.os.HandlerThread) f.get(wr)).quit();
        } catch (Throwable ignored) {
            // a leaked idle thread only
        }
    }

    /** Frees the system's UiAutomation slot (no-op when not connected). Callers hold {@link #lock}. */
    static void disconnectUi() {
        if (wrapper != null) {
            try {
                wrapper.getClass().getMethod("disconnect").invoke(wrapper);
            } catch (Throwable ignored) {
                // exiting or retrying anyway: the process death frees the slot too
            }
        }
        wrapper = null;
        ua = null;
        reconnectable = resetMainLooper();
        dumpFile.delete();
    }

    /**
     * The wrapper prepares the process's main looper on every connect and refuses a second one, so
     * a reconnect after a disconnect needs it cleared. The old looper's queue (an eventfd and an
     * epoll fd that nothing releases, not even GC: measured +2 fds per reconnect on API 37) is quit
     * and disposed too. Hidden fields: false when this Android version does not let us clear it
     * (then the process ends with its slot, see {@link #watchdog}).
     */
    static boolean resetMainLooper() {
        try {
            java.lang.reflect.Field f = android.os.Looper.class.getDeclaredField("sMainLooper");
            f.setAccessible(true);
            Object old = f.get(null);
            f.set(null, null);
            if (old != null && !disposeQueue((android.os.Looper) old)) undisposedQueues++;
            return true;
        } catch (Throwable t) {
            return false;
        }
    }

    /**
     * Quits the queue (a late post is then dropped, not sent to a destroyed native queue) and
     * disposes it directly: a deliberate departure, as dispose() is meant for the looper thread or
     * the finalizer (MessageQueue.java, all three variants, android-17.0.0_r2). That thread is gone,
     * next() could block under {@link #lock}, and the concurrent variants' teardown wait
     * (setMptrTeardownAndWaitForRefsToDrop) is skipped. The main queue is created with quitting not
     * allowed, hence the flag. True when the native queue is gone (mPtr == 0).
     */
    static boolean disposeQueue(android.os.Looper l) {
        try {
            java.lang.reflect.Field qf = android.os.Looper.class.getDeclaredField("mQueue");
            qf.setAccessible(true);
            Object q = qf.get(l);
            Class<?> mq = q.getClass();
            java.lang.reflect.Field allowed = mq.getDeclaredField("mQuitAllowed");
            allowed.setAccessible(true);
            allowed.setBoolean(q, true);
            java.lang.reflect.Method quit = mq.getDeclaredMethod("quit", boolean.class);
            quit.setAccessible(true);
            quit.invoke(q, false);
            java.lang.reflect.Method dispose = mq.getDeclaredMethod("dispose");
            dispose.setAccessible(true);
            dispose.invoke(q);
            java.lang.reflect.Field ptr = mq.getDeclaredField("mPtr");
            ptr.setAccessible(true);
            return ptr.getLong(q) == 0;
        } catch (Throwable t) {
            return false; // the two fds stay until the process ends; MAX_UNDISPOSED bounds them
        }
    }

    /** Stop accepting, so that a client arriving after this sees "closed" and starts a new helper. */
    static void closeListener() {
        try {
            server.close();
        } catch (IOException ignored) {
            // exiting
        }
    }

    /**
     * Whole-process exit: slot freed and listener closed first. Callers hold {@link #lock} and have
     * had {@link #life} decide the exit, so no request or capture starts from here on.
     */
    static void shutdown() {
        disconnectUi();
        closeListener();
        System.exit(0);
    }

    static void watchdog() {
        while (true) {
            long waitMs = 500;
            synchronized (lock) {
                long now = System.nanoTime();
                long uiIdle = life.uiIdleMs(now);
                // the ui clock decides the slot, the process clock the process: see Idle
                if (ua != null && uiIdle >= ttlMs) disconnectUi();
                // no way back in (or too many leaked queues), or idle past the process TTL: end the
                // process; the next client starts a new one. Asked after every kind of disconnect
                // (TTL, a failed dump): a helper whose dumps keep failing never reaches the ui TTL
                if (life.exitIfDue(now, procTtlMs, ua != null, reconnectable, undisposedQueues, MAX_UNDISPOSED)) {
                    shutdown();
                }
                long procIdle = life.procIdleMs(now);
                if (procIdle >= 0) waitMs = Math.max(20, procTtlMs - procIdle);
                if (ua != null && uiIdle >= 0) waitMs = Math.min(waitMs, Math.max(20, ttlMs - uiIdle));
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
        boolean[] done = {false}; // set when the connection is to close
        while (!done[0]) {
            Session.Frame f;
            try {
                f = sess.open(in);
            } catch (IOException eof) {
                return;
            }
            if (f.kind == ShotRules.OP_SHOT) {
                ShotRules.withSendTimeout(s::setSoTimeout, ShotRules.SEND_STALL_MS,
                        () -> done[0] = handle(sess, f, out));
            } else {
                done[0] = handle(sess, f, out);
            }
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

    /**
     * True when the connection is done (release). Verb dispatch: ui ops are 0x20..0x2f, the capture
     * is {@link ShotRules#OP_SHOT}.
     */
    static boolean handle(Session sess, Session.Frame f, OutputStream out) throws Exception {
        final boolean ui = f.kind >= 0x20 && f.kind <= 0x2f;
        if (!life.begin(ui)) return true;
        boolean exit = false;
        try {
            if (ui) {
                exit = handleUi(sess, f, out);
            } else if (f.kind == ShotRules.OP_SHOT) {
                handleShot(sess, f, out);
            } else {
                send(sess, out, STATUS_BAD_REQUEST, f.id, err("bad_request", "unknown op " + f.kind));
            }
        } finally {
            life.end(ui, System.nanoTime());
            // a release whose reply could not be written still ends the process: the listener is
            // already closed, so a process left running would be deaf
            if (exit) System.exit(0);
        }
        return exit;
    }

    /**
     * The capture service. The reply is sent while the capture is still counted, so that a release
     * arriving meanwhile does not end the process in the middle of it.
     */
    static void handleShot(Session sess, Session.Frame f, OutputStream out) throws IOException {
        if (!ShotRules.validRequest(f.payload)) {
            send(sess, out, STATUS_BAD_REQUEST, f.id, err("bad_request", "shot takes no payload"));
            return;
        }
        boolean ran = life.capture(() -> {
            try {
                byte[] png;
                try {
                    png = Shot.png();
                } catch (Shot.Failure e) {
                    send(sess, out, STATUS_ERR, f.id, err(e.code, e.getMessage()));
                    return;
                }
                if (!ShotRules.fits(png.length)) {
                    send(sess, out, STATUS_ERR, f.id, err("too_large", png.length + " bytes"));
                    return;
                }
                send(sess, out, STATUS_OK, f.id, png);
            } catch (IOException e) {
                throw new java.io.UncheckedIOException(e); // the peer is gone: end the connection
            }
        });
        if (!ran) send(sess, out, STATUS_ERR, f.id, err("capture_failed", "the helper is exiting"));
    }

    /** The ui service. True when the process is to end (release with nothing else in use). */
    static boolean handleUi(Session sess, Session.Frame f, OutputStream out) throws Exception {
        if (f.kind == OP_DUMP || f.kind == OP_DUMP_FILE) {
            final boolean toFile = f.kind == OP_DUMP_FILE;
            long[] req = null;
            File target = null;
            if (toFile) {
                Object[] r = Session.parseDumpFile(f.payload);
                if (r != null) {
                    req = new long[] {(Long) r[0], -1};
                    target = new File((String) r[1]);
                }
            } else {
                req = Session.parseDump(f.payload);
            }
            if (req == null) {
                send(sess, out, STATUS_BAD_REQUEST, f.id, err("bad_request", toFile
                        ? "dump_file takes u32 idle_ms and an absolute path"
                        : "dump takes u32 idle_ms [, u32 ttl_secs]"));
                return false;
            }
            long idleMs = req[0];
            if (req[1] >= 0) {
                if (req[1] < 1 || req[1] > 86_400) {
                    send(sess, out, STATUS_BAD_REQUEST, f.id, err("bad_request", "ttl_secs must be 1..86400"));
                    return false;
                }
                synchronized (lock) {
                    // the latest request wins, whether it is shorter or longer than what started us
                    ttlMs = req[1] * 1000;
                    if (procTtlMs < ttlMs) procTtlMs = ttlMs;
                }
            }
            if (target != null && !Session.servable(target)) {
                send(sess, out, STATUS_ERR, f.id, err("not_servable", "the target is not a plain file path"));
                return false;
            }
            byte[] xml;
            try {
                xml = dump(idleMs, target);
            } catch (ExitingException e) {
                throw e; // closes the connection unanswered, as a request arriving after the exit
            } catch (TimeoutException e) {
                send(sess, out, STATUS_ERR, f.id, err("not_idle", "no idle state within " + idleMs + " ms (10 s limit)"));
                return false;
            } catch (NoRootException e) {
                send(sess, out, STATUS_ERR, f.id, err("no_root", e.getMessage()));
                return false;
            } catch (NotServableException e) {
                send(sess, out, STATUS_ERR, f.id, err("not_servable", e.getMessage()));
                return false;
            } catch (AlreadyRegisteredException e) {
                send(sess, out, STATUS_ERR, f.id, err("already_registered", e.getMessage()));
                return false;
            } catch (Throwable t) {
                // after UiAutomation connected, a failure of ours must not leave the slot held: the
                // client's next move is stock `uiautomator dump`, which fails while we hold it
                synchronized (lock) {
                    disconnectUi();
                }
                send(sess, out, STATUS_ERR, f.id, err("other", root(t).toString()));
                return false;
            }
            // every dump reply (0x20, 0x22) says how long the slot stays held after it (release and error
            // replies carry nothing): the host's `uiautomator` passthrough lives off this, not off
            // a guess of the TTL
            long ttl;
            synchronized (lock) {
                ttl = Math.min(ttlMs, 0xffffffffL);
            }
            ByteBuffer ok = ByteBuffer.allocate(4 + xml.length).order(ByteOrder.LITTLE_ENDIAN);
            ok.putInt((int) ttl).put(xml);
            send(sess, out, STATUS_OK, f.id, ok.array());
            return false;
        }
        if (f.kind == OP_RELEASE) {
            boolean end;
            synchronized (lock) {
                // slot freed, and (when the process ends) the listener closed, BEFORE the OK goes
                // out: a client that sees the OK and connects again must find "closed" and start a
                // new helper, not a dying one that still accepts
                if (life.exiting()) throw new ExitingException();
                disconnectUi();
                end = life.exitForRelease();
                if (end) closeListener();
            }
            try {
                send(sess, out, STATUS_OK, f.id, new byte[0]);
            } catch (IOException ignored) {
                // the caller went away first; the release itself is done
            }
            return end;
        }
        send(sess, out, STATUS_BAD_REQUEST, f.id, err("bad_request", "unknown op " + f.kind));
        return false;
    }

    /**
     * A ui op that got {@link #lock} after the exit was decided: it must neither reconnect
     * UiAutomation nor answer while another thread is ending the process.
     */
    static final class ExitingException extends Exception {
    }

    static final class NotServableException extends Exception {
        NotServableException(String m) {
            super(m);
        }
    }

    static final class NoRootException extends Exception {
        NoRootException(String m) {
            super(m);
        }
    }

    /**
     * The dump as bytes (`target` null: through the helper's own scratch file), or, with a target,
     * written to that path by the platform's dumper exactly as `uiautomator dump <path>` writes it
     * (nothing deleted first; the dumper swallows an unwritable path as stock does) and an empty array.
     */
    static byte[] dump(long idleMs, File target) throws Exception {
        synchronized (lock) {
            if (life.exiting()) throw new ExitingException();
            ensureConnected();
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
            if (target != null) {
                // checked again after the idle wait (up to 10 s): a link planted meanwhile by the
                // shell user is refused. What is left is the dumper's own open of the path.
                if (!Session.servable(target)) throw new NotServableException("the target changed during the idle wait");
                dumpToFile.invoke(null, root, target, disp.getRotation(), p.x, p.y);
                return new byte[0];
            }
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
