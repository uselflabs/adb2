package dev.adb2.ui;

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
}
