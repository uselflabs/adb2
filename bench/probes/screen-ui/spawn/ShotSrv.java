// Probe (bench/probes/screen-ui/spawn, issue #74): a resident app_process screenshot source, to
// price "no per-shot process start" against `screencap`. Not #73's UI helper: a throwaway probe.
//
// usage (device, shell uid):
//   CLASSPATH=/data/local/tmp/shotsrv.jar app_process /system/bin ShotSrv once <route> <readback>
//   CLASSPATH=/data/local/tmp/shotsrv.jar app_process /system/bin ShotSrv serve <route> <readback>
// route:    wm = IWindowManager.captureDisplay (what UiAutomation uses; WMS turns it into a layer
//                capture of the display root, WindowManagerService.java:11449 android-17.0.0_r2)
//           sf = SurfaceControl display capture with the physical display token (the request
//                `screencap` makes, via ScreenshotClient::captureDisplay)
// readback: cpu = AHardwareBuffer_lock + memcpy in libshotjni.so (what `screencap` raw does)
//           gpu = ScreenshotHardwareBuffer.asBitmap().copy(ARGB_8888) (what UiAutomation does,
//                 UiAutomation.java:1285-1292 android-17.0.0_r2)
// Output per shot: `screencap` raw layout (16-byte header w,h,format,dataspace=0, packed rows) on
// stdout. serve mode reads one line per shot from stdin; per-shot timings go to stderr.
import android.graphics.Bitmap;
import android.hardware.HardwareBuffer;
import android.os.IBinder;

import java.io.BufferedReader;
import java.io.FileDescriptor;
import java.io.FileOutputStream;
import java.io.InputStreamReader;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.channels.FileChannel;

public class ShotSrv {
    static native long lockCopy(HardwareBuffer hb, ByteBuffer dst, int dataspace);

    static Class<?> sci;
    static Object wm;
    static Method wmCapture;
    static IBinder displayToken;
    static ByteBuffer buf;

    public static void main(String[] a) throws Exception {
        System.load("/data/local/tmp/libshotjni.so");
        if (a[0].equals("methods")) {
            // Lists hidden capture/token entry points per release, to pick a route without guessing.
            for (int i = 1; i < a.length; i++) {
                for (Method m : Class.forName(a[i]).getDeclaredMethods()) {
                    String n = m.getName();
                    if (n.contains("Token") || n.contains("capture") || n.contains("Capture") || n.contains("DisplayId"))
                        System.out.println(a[i] + " " + m);
                }
            }
            return;
        }
        String mode = a[0], route = a[1], readback = a[2];
        long t0 = System.nanoTime();
        init(route);
        System.err.printf("init_ms=%.1f route=%s readback=%s%n", (System.nanoTime() - t0) / 1e6, route, readback);
        FileChannel out = new FileOutputStream(FileDescriptor.out).getChannel();
        if (mode.equals("once")) {
            shot(route, readback, out);
            // Exit now: a normal return waits for runtime teardown, which is not capture cost.
            System.exit(0);
        }
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        while (in.readLine() != null) shot(route, readback, out);
    }

    static void init(String route) throws Exception {
        try {
            sci = Class.forName("android.window.ScreenCaptureInternal");
        } catch (ClassNotFoundException e) {
            // API 34-36 name of the same hidden class.
            sci = Class.forName("android.window.ScreenCapture");
        }
        if (route.equals("wm")) {
            Class<?> sm = Class.forName("android.os.ServiceManager");
            IBinder b = (IBinder) sm.getMethod("getService", String.class).invoke(null, "window");
            wm = Class.forName("android.view.IWindowManager$Stub").getMethod("asInterface", IBinder.class)
                    .invoke(null, b);
            wmCapture = wm.getClass().getMethod("captureDisplay", int.class,
                    Class.forName(sci.getName() + "$CaptureArgs"),
                    Class.forName(sci.getName() + "$ScreenCaptureListener"));
        } else {
            displayToken = physicalDisplayToken();
        }
    }

    static IBinder physicalDisplayToken() throws Exception {
        Class<?> sc = Class.forName("android.view.SurfaceControl");
        try {
            return (IBinder) sc.getMethod("getInternalDisplayToken").invoke(null);
        } catch (NoSuchMethodException e) {
            System.err.println("token: no SurfaceControl.getInternalDisplayToken");
        }
        try {
            // Present on API <= 33 and still on Samsung's SDK 34 build (A04, `ShotSrv methods`).
            long[] ids = (long[]) sc.getMethod("getPhysicalDisplayIds").invoke(null);
            IBinder t = (IBinder) sc.getMethod("getPhysicalDisplayToken", long.class).invoke(null, ids[0]);
            System.err.println("token: SurfaceControl.getPhysicalDisplayToken");
            return t;
        } catch (NoSuchMethodException e) {
            System.err.println("token: no SurfaceControl.getPhysicalDisplayToken");
        }
        try {
            // SurfaceFlinger's own AIDL interface, if framework.jar carries its Java stub: no
            // libandroid_servers needed (that load fails on SDK 34 Samsung: libadb_pairing_server.so
            // is not visible from the shared class-loader namespace).
            IBinder sf = (IBinder) Class.forName("android.os.ServiceManager").getMethod("getService", String.class)
                    .invoke(null, "SurfaceFlingerAIDL");
            Object comp = Class.forName("android.gui.ISurfaceComposer$Stub").getMethod("asInterface", IBinder.class)
                    .invoke(null, sf);
            long[] ids = (long[]) comp.getClass().getMethod("getPhysicalDisplayIds").invoke(comp);
            IBinder t = (IBinder) comp.getClass().getMethod("getPhysicalDisplayToken", long.class).invoke(comp, ids[0]);
            System.err.println("token: ISurfaceComposer");
            return t;
        } catch (ReflectiveOperationException e) {
            System.err.println("token: no ISurfaceComposer Java stub: " + e);
        }
        {
            // API 34+: DisplayControl lives in services.jar with its JNI in libandroid_servers
            // (the route scrcpy takes; see its DisplayControl wrapper).
            ClassLoader cl = (ClassLoader) Class.forName("com.android.internal.os.ClassLoaderFactory")
                    .getMethod("createClassLoader", String.class, String.class, String.class,
                            ClassLoader.class, int.class, boolean.class, String.class)
                    .invoke(null, "/system/framework/services.jar", null, null,
                            ClassLoader.getSystemClassLoader(), 0, true, null);
            Class<?> dc = cl.loadClass("com.android.server.display.DisplayControl");
            Method load = Runtime.class.getDeclaredMethod("loadLibrary0", Class.class, String.class);
            load.setAccessible(true);
            load.invoke(Runtime.getRuntime(), dc, "android_servers");
            long[] ids = (long[]) dc.getMethod("getPhysicalDisplayIds").invoke(null);
            System.err.println("token: DisplayControl");
            return (IBinder) dc.getMethod("getPhysicalDisplayToken", long.class).invoke(null, ids[0]);
        }
    }

    static void shot(String route, String readback, FileChannel out) throws Exception {
        long t0 = System.nanoTime();
        Object listener = sci.getMethod("createSyncCaptureListener").invoke(null);
        if (route.equals("wm")) {
            wmCapture.invoke(wm, 0, null, listener);
        } else {
            Class<?> b = Class.forName(sci.getName() + "$DisplayCaptureArgs$Builder");
            Object args = b.getMethod("build").invoke(b.getConstructor(IBinder.class).newInstance(displayToken));
            sci.getMethod("captureDisplay", args.getClass(),
                    Class.forName(sci.getName() + "$ScreenCaptureListener")).invoke(null, args, listener);
        }
        Object shb = listener.getClass().getMethod("getBuffer").invoke(listener);
        if (shb == null) throw new IllegalStateException("capture returned no buffer");
        HardwareBuffer hb = (HardwareBuffer) shb.getClass().getMethod("getHardwareBuffer").invoke(shb);
        long t1 = System.nanoTime();
        int need = 16 + hb.getWidth() * hb.getHeight() * 4;
        if (buf == null || buf.capacity() < need) buf = ByteBuffer.allocateDirect(need).order(ByteOrder.LITTLE_ENDIAN);
        buf.clear();
        if (readback.equals("cpu")) {
            long n = lockCopy(hb, buf, 0);
            if (n < 0) throw new IllegalStateException("lockCopy " + n);
            buf.limit((int) n);
        } else {
            Bitmap hw = (Bitmap) shb.getClass().getMethod("asBitmap").invoke(shb);
            Bitmap sw = hw.copy(Bitmap.Config.ARGB_8888, false);
            buf.putInt(sw.getWidth()).putInt(sw.getHeight()).putInt(1).putInt(0);
            sw.copyPixelsToBuffer(buf);
            buf.flip();
            hw.recycle();
            sw.recycle();
        }
        hb.close();
        long t2 = System.nanoTime();
        while (buf.hasRemaining()) out.write(buf);
        long t3 = System.nanoTime();
        System.err.printf("capture_ms=%.1f readback_ms=%.1f write_ms=%.1f%n",
                (t1 - t0) / 1e6, (t2 - t1) / 1e6, (t3 - t2) / 1e6);
    }
}
