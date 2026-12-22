package dev.adb2.ui;

import java.io.IOException;
import java.lang.reflect.InvocationTargetException;
import java.util.concurrent.Callable;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import java.util.function.LongSupplier;

/**
 * The rules of the capture op with no android.* imports, so the host JVM tests them
 * (crates/adb2-proto/src/shot.rs is the wire format). The capture itself is {@link Shot}.
 */
public final class ShotRules {
    public static final int OP_SHOT = 0x30;
    /** The largest PNG a reply can hold: a frame's `len` counts kind and id and the payload. */
    public static final int MAX_PNG = Session.MAX_FRAME - 5;

    public static boolean validRequest(byte[] payload) {
        return payload.length == 0;
    }

    public static boolean fits(int pngLen) {
        return pngLen <= MAX_PNG;
    }

    /** The display capture classes {@code Shot} reaches for are from API 34; 30-33 is #187. */
    public static boolean supportsSdk(int sdk) {
        return sdk >= 34;
    }

    /** Not 1, which an `app_process` that could not run the probe at all may also end with. */
    public static final int PROBE_PERMANENT_EXIT = 3;

    /**
     * Whether something that passes on its own is anywhere behind {@code t}: ART reports an error
     * inside a reflective call, a class load or a static initialiser wrapped around it.
     */
    public static boolean temporary(Throwable t) {
        for (; t != null; t = t.getCause()) {
            if (t instanceof Temporary || t instanceof OutOfMemoryError || t instanceof IOException
                    || t instanceof InterruptedException) return true;
        }
        return false;
    }

    /**
     * Proven to fail again: a class, method or library that is not there, or one the platform
     * refuses. Only this may be answered `unsupported`, which the host remembers.
     */
    public static boolean permanent(Throwable t) {
        if (temporary(t)) return false;
        while ((t instanceof InvocationTargetException || t instanceof ExceptionInInitializerError)
                && t.getCause() != null) {
            t = t.getCause();
        }
        return t instanceof UnsupportedOperationException || t instanceof ReflectiveOperationException
                || t instanceof LinkageError;
    }

    /** What {@code ShotProbe} exits with when its route threw {@code t}. */
    public static int probeExit(Throwable t) {
        return permanent(t) ? PROBE_PERMANENT_EXIT : 1;
    }

    /**
     * Whether a probe that ended with {@code rc} (not 0) may fare better later: every end but the
     * probe's own verdict. 137 is SIGKILL: the memory killer, or the crash seen loading
     * DisplayControl on a Samsung SDK 34 build (#169), and the exit code cannot tell them apart.
     * A device where it is a crash pays one process per {@link #PROBE_RETRY_NANOS}, while keeping
     * it would leave a device that was only short of memory without capture.
     */
    public static boolean temporaryExit(int rc) {
        return rc != 0 && rc != PROBE_PERMANENT_EXIT;
    }

    public static final long PROBE_RETRY_NANOS = 60_000_000_000L;

    /** A failure that says nothing about the next try. */
    public static final class Temporary extends Exception {
        public Temporary(String message) {
            super(message);
        }
    }

    /**
     * Loads once and keeps the outcome. A permanent failure is kept for the life of the process; a
     * temporary one ({@link #temporary}: {@link Temporary}, out of memory, an I/O error such as a
     * process that could not start, however it is wrapped) is repeated to callers only until the pause has passed.
     */
    public static final class Once<T> {
        private final LongSupplier nanos;
        private final long pause;
        private T value;
        private Throwable failed;
        private long failedAt;

        public Once() {
            this(System::nanoTime, PROBE_RETRY_NANOS);
        }

        public Once(LongSupplier nanos, long pause) {
            this.nanos = nanos;
            this.pause = pause;
        }

        public synchronized T get(Callable<T> loader) throws Exception {
            if (failed != null && temporary(failed) && nanos.getAsLong() - failedAt >= pause) failed = null;
            if (failed == null && value == null) {
                try {
                    value = loader.call();
                } catch (Throwable t) {
                    failed = t;
                    failedAt = nanos.getAsLong();
                }
            }
            if (failed instanceof Error) throw (Error) failed;
            if (failed != null) throw (Exception) failed;
            return value;
        }
    }

    /** The worker is still on a task that outlived its limit. */
    public static final class Busy extends Exception {
    }

    /** A single-thread worker with a limit on each task; nothing queues behind one that overran. */
    public static final class Bounded {
        private final ExecutorService worker;
        private Future<?> overran;

        public Bounded(ExecutorService worker) {
            this.worker = worker;
        }

        public <T> T call(Callable<T> task, long ms) throws Exception {
            if (overran != null && !overran.isDone()) throw new Busy();
            overran = null;
            Future<T> f = worker.submit(task);
            try {
                return f.get(ms, TimeUnit.MILLISECONDS);
            } catch (TimeoutException e) {
                overran = f;
                throw e;
            }
        }
    }

    public interface SendTimeout {
        void set(int ms) throws IOException;
    }

    public interface Send {
        void run() throws Exception;
    }

    /**
     * How long one write of a capture reply may wait for the client to take more. A capture stays
     * counted while its reply is sent, so without a bound a client that stops reading would keep
     * release and the process TTL from ending the process. It bounds a stall, not the reply.
     * LocalSocket.setSoTimeout sets SO_SNDTIMEO too (LocalSocketImpl.java:485-492) and the native
     * write sends the rest after a partial send (core/jni/android_net_LocalSocketImpl.cpp:222-235,
     * both frameworks/base android-17.0.0_r2), so giving up on a client that stopped can take more
     * than one wait. Measured on the API 37 emulator: releases ended the process 51 s after the
     * client stopped reading.
     */
    public static final int SEND_STALL_MS = 20_000;

    /** Runs {@code send} with the socket's timeout at {@code ms}, then back to none for the reads. */
    public static void withSendTimeout(SendTimeout socket, int ms, Send send) throws Exception {
        socket.set(ms);
        try {
            send.run();
        } finally {
            socket.set(0);
        }
    }

    /** The capture library's name in the helper's directory (crates/adb2-proto/src/shot.rs). */
    public static String libraryName(String sha256) {
        return "libadb2shot-" + sha256.substring(0, 12) + ".so";
    }

    public static String sha256Hex(java.io.InputStream in) throws Exception {
        java.security.MessageDigest md = java.security.MessageDigest.getInstance("SHA-256");
        byte[] chunk = new byte[1 << 16];
        for (int n; (n = in.read(chunk)) >= 0; ) md.update(chunk, 0, n);
        StringBuilder hex = new StringBuilder(64);
        for (byte b : md.digest()) {
            hex.append(Character.forDigit((b >> 4) & 15, 16)).append(Character.forDigit(b & 15, 16));
        }
        return hex.toString();
    }

    /** Why the file must not be loaded, or null. `mode` and `uid` are its fstat's. */
    public static String libraryFault(int mode, int uid, int myUid, String sha256, String wanted) {
        if ((mode & 0170000) != 0100000) return "is not a regular file";
        String open = ownFault(mode, uid, myUid);
        if (open != null) return open;
        return sha256.equals(wanted) ? null : "has another SHA-256";
    }

    /** The same for the directory holding it: who could replace the file by a rename. */
    public static String dirFault(int mode, int uid, int myUid) {
        if ((mode & 0170000) != 040000) return "is not a directory";
        return ownFault(mode, uid, myUid);
    }

    private static String ownFault(int mode, int uid, int myUid) {
        if (uid != myUid) return "is owned by another user";
        return (mode & 022) != 0 ? "is writable by group or others" : null;
    }
}
