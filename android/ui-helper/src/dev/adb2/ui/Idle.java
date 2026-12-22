package dev.adb2.ui;

/**
 * The helper's two idle clocks, kept apart on purpose. The ui clock moves only for ui ops and
 * decides when UiAutomation (the system's single slot) is given back; the process clock moves for
 * every op and decides when the process ends. The capture service ({@link Shot}) therefore
 * keeps the process alive but can never keep the slot held.
 * Not thread-safe: {@link Lifetime} owns the helper's instance and calls it under its monitor.
 * Times are System.nanoTime() values.
 */
public final class Idle {
    private int inflight;
    private int inflightUi;
    private long lastNs;
    private long lastUiNs;

    public Idle(long nowNs) {
        lastNs = nowNs;
        lastUiNs = nowNs;
    }

    public void begin(boolean ui) {
        inflight++;
        if (ui) inflightUi++;
    }

    public void end(boolean ui, long nowNs) {
        inflight--;
        lastNs = nowNs;
        if (ui) {
            inflightUi--;
            lastUiNs = nowNs;
        }
    }

    /** Milliseconds since the last ui op ended; -1 while one is running. */
    public long uiIdleMs(long nowNs) {
        return inflightUi > 0 ? -1 : (nowNs - lastUiNs) / 1_000_000L;
    }

    /** Milliseconds since the last op of any kind ended; -1 while one is running. */
    public long procIdleMs(long nowNs) {
        return inflight > 0 ? -1 : (nowNs - lastNs) / 1_000_000L;
    }

    /**
     * True when the process must end with its slot because UiAutomation cannot be reconnected
     * cleanly (the looper reset was refused, or too many queues could not be disposed). Every path
     * that disconnects (TTL, release, a failed dump) leaves the same state behind, so the watchdog
     * asks this whatever disconnected last; it never ends a process with a request running.
     */
    public static boolean recycleDue(boolean slotHeld, boolean reconnectable, int undisposedQueues,
            int maxUndisposed, boolean requestRunning) {
        return !slotHeld && !requestRunning && (!reconnectable || undisposedQueues >= maxUndisposed);
    }
}
