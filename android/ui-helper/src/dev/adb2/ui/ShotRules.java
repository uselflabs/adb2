package dev.adb2.ui;

import java.util.function.BooleanSupplier;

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

    /**
     * Counts the captures in flight under the helper's own lock, which the watchdog and the release
     * path hold while they ask {@link #active} and decide to exit: a capture is either counted
     * before they look, or sees that the helper is exiting and does not start. The lock is held
     * only to read the flag and to move the count, never while the capture runs.
     */
    public static final class Gate {
        private final Object lock;
        private int inFlight;

        public Gate(Object lock) {
            this.lock = lock;
        }

        /** Runs `capture` while counted; false, without running it, when `exiting` says so. */
        public boolean run(BooleanSupplier exiting, Runnable capture) {
            synchronized (lock) {
                if (exiting.getAsBoolean()) return false;
                inFlight++;
            }
            try {
                capture.run();
            } finally {
                synchronized (lock) {
                    inFlight--;
                }
            }
            return true;
        }

        public boolean active() {
            synchronized (lock) {
                return inFlight > 0;
            }
        }
    }
}
