package dev.adb2.ui;

/**
 * Started by {@link Shot} in its own `app_process`: whether this device can load
 * `DisplayControl` and ask it for a display token without the process dying. Exit 0 when it can,
 * else {@link ShotRules#probeExit}.
 */
public final class ShotProbe {
    public static void main(String[] args) {
        try {
            Shot.probeRoute();
        } catch (Throwable t) {
            System.exit(ShotRules.probeExit(t));
        }
        System.exit(0);
    }
}
