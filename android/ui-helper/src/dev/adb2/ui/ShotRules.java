package dev.adb2.ui;

import java.io.IOException;
import java.util.concurrent.Callable;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;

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

    /** Loads once and keeps the outcome, a failure too, for the life of the process. */
    public static final class Once<T> {
        private T value;
        private Throwable failed;

        public synchronized T get(Callable<T> loader) throws Exception {
            if (failed == null && value == null) {
                try {
                    value = loader.call();
                } catch (Throwable t) {
                    failed = t;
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
     * release and the process TTL from ending the process. It bounds a stall, not the reply: a write
     * that has moved some bytes returns them and the rest waits again, so giving up on a client that
     * stopped takes up to twice this.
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
}
