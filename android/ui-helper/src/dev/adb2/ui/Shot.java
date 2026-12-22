package dev.adb2.ui;

import android.hardware.HardwareBuffer;
import android.os.Build;
import android.os.IBinder;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;
import android.system.StructStat;

import java.io.File;
import java.io.FileDescriptor;
import java.io.FileInputStream;
import java.lang.reflect.Method;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;

/**
 * One capture of the default display through SurfaceFlinger, as a PNG: the display capture that
 * `screencap` asks for (no WindowManager layer capture, no UiAutomation), with the default capture
 * arguments, then a CPU lock and png-fast in `libadb2shot-<sha12>.so` (crates/adb2-shot), which
 * the host puts in the helper's directory when a capture first asks for it. Hidden classes are reached by reflection. The library and token state belongs to the one worker thread; the
 * helper's lock is never taken here.
 */
final class Shot {
    /**
     * Above {@link #PROBE_MS} on the first call plus the listener's own wait on an ordinary build
     * (4 s times Build.HW_TIMEOUT_MULTIPLIER,
     * frameworks/base/core/java/android/window/ScreenCaptureInternal.java:53, android-17.0.0_r2). A
     * capture that outlasts it fails; the next is taken once the worker is free.
     */
    private static final long TIMEOUT_MS = 15_000;
    private static final long PROBE_MS = 8_000;

    private static final ExecutorService worker = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "shot");
        t.setDaemon(true);
        return t;
    });
    private static final ShotRules.Bounded bounded = new ShotRules.Bounded(worker);
    /**
     * Loaded once: ART refuses to open libandroid_servers for a second class loader
     * (art/runtime/jni/java_vm_ext.cc:985-1032, android-17.0.0_r2). A failed probe or load is kept
     * too, for good or for a pause ({@link ShotRules.Once}), so it never costs a process per shot.
     */
    private static final ShotRules.Once<Class<?>> displayControl = new ShotRules.Once<>();
    private static boolean loaded;
    private static IBinder token;
    /** The helper's own 0700 directory, set before the first request. */
    static File dir;

    private static native byte[] encode(HardwareBuffer buffer, int dataspace);

    /** `code` is one of the error tokens of crates/adb2-proto/src/shot.rs. */
    static final class Failure extends Exception {
        final String code;

        Failure(String code, String message) {
            super(message);
            this.code = code;
        }
    }

    /**
     * Synchronized, so that one capture at a time holds the worker and {@link #TIMEOUT_MS} never
     * counts time spent behind another one.
     */
    static synchronized byte[] png() throws Failure {
        if (!ShotRules.supportsSdk(Build.VERSION.SDK_INT)) {
            throw new Failure("unsupported", "capture needs API 34, this is " + Build.VERSION.SDK_INT);
        }
        try {
            return bounded.call(Shot::capture, TIMEOUT_MS);
        } catch (ShotRules.Busy e) {
            throw new Failure("capture_failed", "an earlier capture is still running");
        } catch (TimeoutException e) {
            throw new Failure("capture_failed", "no frame within " + TIMEOUT_MS + " ms");
        } catch (InterruptedException e) {
            throw new Failure("capture_failed", "interrupted");
        } catch (ExecutionException e) {
            // Errors included (UnsatisfiedLinkError, NoSuchMethodError, OutOfMemoryError): the
            // process is shared with the ui service and must survive every one of them
            Throwable c = UiHelper.root(e.getCause());
            if (c instanceof Failure) throw (Failure) c;
            if (c instanceof ShotRules.Temporary) throw new Failure("capture_failed", c.getMessage());
            boolean unsupported = c instanceof UnsupportedOperationException
                    || c instanceof ReflectiveOperationException || c instanceof LinkageError;
            throw new Failure(unsupported ? "unsupported" : "capture_failed", c.toString());
        } catch (Exception e) {
            throw new Failure("capture_failed", e.toString());
        }
    }

    private static byte[] capture() throws Exception {
        load();
        if (token == null) token = displayToken();
        boolean ok = false;
        try {
            Class<?> sc = captureClass();
            Object listener = sc.getMethod("createSyncCaptureListener").invoke(null);
            Class<?> builder = Class.forName(sc.getName() + "$DisplayCaptureArgs$Builder");
            Object args = builder.getMethod("build").invoke(builder.getConstructor(IBinder.class).newInstance(token));
            sc.getMethod("captureDisplay", args.getClass(), Class.forName(sc.getName() + "$ScreenCaptureListener"))
                    .invoke(null, args, listener);
            Object shot = listener.getClass().getMethod("getBuffer").invoke(listener);
            if (shot == null) throw new Failure("capture_failed", "SurfaceFlinger returned no buffer");
            HardwareBuffer buffer = (HardwareBuffer) shot.getClass().getMethod("getHardwareBuffer").invoke(shot);
            try {
                byte[] png = encode(buffer, dataspaceWord(shot));
                ok = true;
                return png;
            } finally {
                buffer.close();
            }
        } finally {
            // the display may have changed (a fold, a hotplug): look the token up again, with the
            // DisplayControl class that is already loaded
            if (!ok) token = null;
        }
    }

    private static Class<?> captureClass() throws ClassNotFoundException {
        try {
            return Class.forName("android.window.ScreenCaptureInternal");
        } catch (ClassNotFoundException e) {
            return Class.forName("android.window.ScreenCapture"); // the name of API 34-36
        }
    }

    /**
     * The `screencap` header word of the captured buffer's dataspace (screencap.cpp:113-121,
     * android-17.0.0_r2), which the encoder accepts only when it is sRGB. Java keeps the dataspace
     * only as a ColorSpace and substitutes sRGB for one it cannot name
     * (ScreenCaptureInternal.java, createFromNative). With the default capture arguments
     * SurfaceFlinger picks V0_SRGB or DISPLAY_P3 only (ui/ColorMode.h, pickDataspaceFor,
     * android-17.0.0_r2), both named, so the substitution is not reached on that release.
     */
    private static int dataspaceWord(Object shot) throws Exception {
        try {
            if ((Boolean) shot.getClass().getMethod("containsHdrLayers").invoke(shot)) {
                throw new Failure("unsupported", "the frame contains HDR layers");
            }
        } catch (NoSuchMethodException e) {
            // releases without HDR screenshots
        }
        Object cs = shot.getClass().getMethod("getColorSpace").invoke(shot);
        if (cs == android.graphics.ColorSpace.get(android.graphics.ColorSpace.Named.SRGB)) return 1;
        if (cs == android.graphics.ColorSpace.get(android.graphics.ColorSpace.Named.DISPLAY_P3)) return 2;
        return 0;
    }

    /**
     * Loads the library from {@link #dir}. Nothing is remembered before the load has returned, so a
     * capture after the host's push works in this process.
     *
     * <p>The check covers a missing, cut, stale or damaged file, and a file or directory that
     * another uid owns or may write. It does not cover the gap before the load: the linker opens
     * the path again, so a process of our uid, or root, can swap or rewrite the file after it was
     * hashed. Such a process can already read the secret and ptrace the helper
     * (docs/agent-protocol.md), so this is no boundary against it.
     */
    private static void load() throws Exception {
        if (loaded) return;
        String abi = android.os.Process.is64Bit() && Build.SUPPORTED_64_BIT_ABIS.length > 0
                ? Build.SUPPORTED_64_BIT_ABIS[0] : "32-bit";
        String wanted = ShotLibs.sha256(abi);
        if (wanted == null) throw new Failure("unsupported", "no native library for " + abi);
        StructStat parent = Os.lstat(dir.getPath());
        String fault = ShotRules.dirFault(parent.st_mode, parent.st_uid, Os.getuid());
        if (fault != null) throw new Failure("capture_failed", "the helper's directory " + fault);
        File lib = new File(dir, ShotRules.libraryName(wanted));
        String ask = abi + " " + wanted; // what the host needs to push the one file
        FileDescriptor fd;
        try {
            fd = Os.open(lib.getPath(), OsConstants.O_RDONLY | OsConstants.O_NOFOLLOW | OsConstants.O_NONBLOCK, 0);
        } catch (ErrnoException e) {
            if (e.errno == OsConstants.ENOENT) throw new Failure("no_library", ask);
            throw new Failure("bad_library", ask + " cannot be opened: " + e.getMessage());
        }
        try {
            StructStat st = Os.fstat(fd);
            String sha = OsConstants.S_ISREG(st.st_mode) ? ShotRules.sha256Hex(new FileInputStream(fd)) : "";
            fault = ShotRules.libraryFault(st.st_mode, st.st_uid, Os.getuid(), sha, wanted);
        } finally {
            Os.close(fd);
        }
        if (fault != null) throw new Failure("bad_library", ask + " " + fault);
        try {
            System.load(lib.getPath());
        } catch (UnsatisfiedLinkError e) {
            throw new Failure("unsupported", e.toString());
        }
        loaded = true;
    }

    /**
     * The token of the one physical display. More than one (a foldable, an external screen) is
     * unsupported: which one `screencap` would take is its choice to make.
     */
    private static IBinder displayToken() throws Exception {
        Class<?> sc = Class.forName("android.view.SurfaceControl");
        Method ids;
        Method byId;
        try {
            ids = sc.getMethod("getPhysicalDisplayIds");
            byId = sc.getMethod("getPhysicalDisplayToken", long.class);
        } catch (NoSuchMethodException e) {
            return tokenFrom(displayControl.get(() -> {
                probeDisplayControl();
                return loadDisplayControl();
            }));
        }
        return only((long[]) ids.invoke(null), byId);
    }

    private static IBinder only(long[] ids, Method byId) throws Exception {
        if (ids == null || ids.length != 1) {
            throw new Failure("unsupported", (ids == null ? 0 : ids.length) + " physical displays");
        }
        IBinder t = (IBinder) byId.invoke(null, ids[0]);
        if (t == null) throw new Failure("unsupported", "no display token");
        return t;
    }

    /**
     * AOSP 34+ moved the token to `DisplayControl` in services.jar, whose JNI is in
     * libandroid_servers. Loading that ended the #169 probe with rc=137 on a Samsung SDK 34 build,
     * so a throwaway process tries it first ({@link ShotProbe}) and only its success lets the load
     * happen here.
     */
    private static void probeDisplayControl() throws Exception {
        ProcessBuilder b = new ProcessBuilder("/system/bin/app_process", "/system/bin", "dev.adb2.ui.ShotProbe");
        b.environment().put("CLASSPATH", System.getProperty("java.class.path"));
        b.redirectOutput(new File("/dev/null")).redirectError(new File("/dev/null"));
        Process p = b.start();
        if (!p.waitFor(PROBE_MS, TimeUnit.MILLISECONDS)) {
            p.destroyForcibly();
            throw new ShotRules.Temporary("the display token probe did not finish");
        }
        int rc = p.exitValue();
        if (ShotRules.temporaryExit(rc)) {
            throw new ShotRules.Temporary("the display token probe was killed (rc=" + rc + ")");
        }
        if (rc != 0) throw new Failure("unsupported", "no usable display token (probe rc=" + rc + ")");
    }

    /**
     * The whole route, for {@link ShotProbe} to try in its own process: load, then ask for a token.
     * How many displays there are is not its business: that can change, so {@link #only} judges it
     * in the helper on each lookup.
     */
    static void probeRoute() throws Exception {
        Class<?> dc = loadDisplayControl();
        long[] ids = (long[]) dc.getMethod("getPhysicalDisplayIds").invoke(null);
        if (ids != null && ids.length > 0) {
            dc.getMethod("getPhysicalDisplayToken", long.class).invoke(null, ids[0]);
        }
    }

    private static IBinder tokenFrom(Class<?> dc) throws Exception {
        return only((long[]) dc.getMethod("getPhysicalDisplayIds").invoke(null),
                dc.getMethod("getPhysicalDisplayToken", long.class));
    }

    private static Class<?> loadDisplayControl() throws Exception {
        ClassLoader cl = (ClassLoader) Class.forName("com.android.internal.os.ClassLoaderFactory")
                .getMethod("createClassLoader", String.class, String.class, String.class,
                        ClassLoader.class, int.class, boolean.class, String.class)
                .invoke(null, "/system/framework/services.jar", null, null,
                        ClassLoader.getSystemClassLoader(), 0, true, null);
        Class<?> dc = cl.loadClass("com.android.server.display.DisplayControl");
        Method load = Runtime.class.getDeclaredMethod("loadLibrary0", Class.class, String.class);
        load.setAccessible(true);
        load.invoke(Runtime.getRuntime(), dc, "android_servers");
        return dc;
    }
}
