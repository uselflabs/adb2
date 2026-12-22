package dev.adb2.ui;

/**
 * The helper's lifetime state: the exit flag, the two idle clocks ({@link Idle}) and the number of
 * captures in flight. No android.* imports, so the host JVM tests it.
 *
 * <p>This object is its own monitor, held only to read or change those fields: nothing blocks, does
 * I/O or calls into the framework under it. The UiAutomation lock (`uiLock`, UiHelper.lock) is held
 * through a whole dump, up to 10 s of idle wait, so a capture must never need it: {@link #begin},
 * {@link #end} and {@link #capture} take this monitor alone.
 *
 * <p>Lock order: `uiLock`, then this. Every decision to exit takes both and sets the flag in the same
 * block, so no capture can start between the check and the flag.
 */
public final class Lifetime {
    private final Object uiLock;
    private final Idle idle;
    private boolean exiting;
    private int captures;

    public Lifetime(Object uiLock, long nowNs) {
        this.uiLock = uiLock;
        this.idle = new Idle(nowNs);
    }

    /** A request has arrived; false, without counting it, when the helper is exiting. */
    public synchronized boolean begin(boolean ui) {
        if (exiting) return false;
        idle.begin(ui);
        return true;
    }

    public synchronized void end(boolean ui, long nowNs) {
        idle.end(ui, nowNs);
    }

    /** Runs `work` while counted as a capture; false, without running it, when exiting. */
    public boolean capture(Runnable work) {
        synchronized (this) {
            if (exiting) return false;
            captures++;
        }
        try {
            work.run();
        } finally {
            synchronized (this) {
                captures--;
            }
        }
        return true;
    }

    public synchronized boolean capturing() {
        return captures > 0;
    }

    public synchronized boolean exiting() {
        return exiting;
    }

    public synchronized long uiIdleMs(long nowNs) {
        return idle.uiIdleMs(nowNs);
    }

    public synchronized long procIdleMs(long nowNs) {
        return idle.procIdleMs(nowNs);
    }

    /** A release: true, with the flag set, unless a capture is in flight. */
    public boolean exitForRelease() {
        synchronized (uiLock) {
            synchronized (this) {
                if (captures > 0) return false;
                exiting = true;
                return true;
            }
        }
    }

    /**
     * The watchdog's two reasons to end the process, checked and acted on in one step: UiAutomation
     * cannot be reconnected ({@link Idle#recycleDue}), or the process TTL has passed. Never while a
     * capture or any request is running. True with the flag set.
     */
    public boolean exitIfDue(long nowNs, long procTtlMs, boolean slotHeld, boolean reconnectable,
            int undisposedQueues, int maxUndisposed) {
        synchronized (uiLock) {
            synchronized (this) {
                if (captures > 0) return false;
                long procIdle = idle.procIdleMs(nowNs);
                if (!Idle.recycleDue(slotHeld, reconnectable, undisposedQueues, maxUndisposed, procIdle < 0)
                        && procIdle < procTtlMs) {
                    return false;
                }
                exiting = true;
                return true;
            }
        }
    }
}
