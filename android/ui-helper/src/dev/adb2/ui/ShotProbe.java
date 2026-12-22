package dev.adb2.ui;

/**
 * Started by {@link Shot} in its own `app_process`: whether this device can load
 * `DisplayControl` and give a display token without the process dying. Exit 0 when it can.
 */
public final class ShotProbe {
    public static void main(String[] args) {
        try {
            Shot.displayControlToken();
        } catch (Throwable t) {
            System.exit(1);
        }
        System.exit(0);
    }
}
