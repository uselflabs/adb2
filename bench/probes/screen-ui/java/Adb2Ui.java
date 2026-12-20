// Probe only (bench/probes/screen-ui). A resident app_process helper that keeps one
// UiAutomation connection open and answers "dump" / "shot" requests on stdin.
//
// Run on device (no APK install; shell uid):
//   CLASSPATH=/data/local/tmp/adb2-ui.jar:/system/framework/uiautomator.jar \
//     app_process /system/bin Adb2Ui serve
//
// Protocol (one request per stdin line, one framed reply on stdout):
//   dump [idleMs]            -> uiautomator-format XML (same dumper class as `uiautomator dump`)
//   shot png|pngfast|pngfast0|jpeg<q>|webpll|raw -> encoded screenshot of display 0 via UiAutomation.takeScreenshot()
//   quit
// Reply: "<len> <deviceMs>\n" then <len> bytes. Errors: "-1 <msg>\n".
//
// The UiAutomation connection is obtained the same way `uiautomator dump` does it
// (com.android.uiautomator.core.UiAutomationShellWrapper in /system/framework/uiautomator.jar,
// see frameworks/base/cmds/uiautomator/.../DumpCommand.java at android-17.0.0_r2), via reflection
// so this file compiles against the public android.jar only.

import android.app.UiAutomation;
import android.graphics.Bitmap;
import android.graphics.Point;
import android.view.accessibility.AccessibilityNodeInfo;

import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.io.PrintStream;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;

public class Adb2Ui {
    static Object wrapper;
    static UiAutomation ua;
    static Method dumpToFile;
    static int rotation;
    static int width, height;

    public static void main(String[] args) throws Exception {
        long t0 = System.nanoTime();
        PrintStream err = System.err;
        connect();
        err.println("connect_ms " + (System.nanoTime() - t0) / 1e6);
        String mode = args.length > 0 ? args[0] : "serve";
        OutputStream out = new java.io.FileOutputStream(java.io.FileDescriptor.out);
        if (mode.equals("serve")) {
            BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
            String line;
            while ((line = in.readLine()) != null) {
                line = line.trim();
                if (line.equals("quit")) break;
                if (line.isEmpty()) continue;
                handle(line, out);
            }
        } else {
            // one-shot: e.g. `Adb2Ui dump 0` or `Adb2Ui shot png`, repeated N times (bench inside device)
            int n = args.length > 2 ? Integer.parseInt(args[2]) : 1;
            String req = args[0] + " " + (args.length > 1 ? args[1] : "");
            for (int i = 0; i < n; i++) handle(req.trim(), out);
        }
        disconnect();
        System.exit(0);
    }

    static void connect() throws Exception {
        Class<?> w = Class.forName("com.android.uiautomator.core.UiAutomationShellWrapper");
        wrapper = w.getConstructor().newInstance();
        w.getMethod("connect").invoke(wrapper);
        w.getMethod("setCompressedLayoutHierarchy", boolean.class).invoke(wrapper, false);
        ua = (UiAutomation) w.getMethod("getUiAutomation").invoke(wrapper);
        Class<?> d = Class.forName("com.android.uiautomator.core.AccessibilityNodeInfoDumper");
        dumpToFile = d.getMethod("dumpWindowToFile", AccessibilityNodeInfo.class, File.class,
                int.class, int.class, int.class);
    }

    static void disconnect() {
        try {
            wrapper.getClass().getMethod("disconnect").invoke(wrapper);
        } catch (Throwable t) {
            // probe: ignore
        }
    }

    static void displayInfo() throws Exception {
        // Same source of truth as DumpCommand: DisplayManagerGlobal real display 0.
        Class<?> dmg = Class.forName("android.hardware.display.DisplayManagerGlobal");
        Object g = dmg.getMethod("getInstance").invoke(null);
        android.view.Display disp = (android.view.Display) dmg.getMethod("getRealDisplay", int.class)
                .invoke(g, 0);
        rotation = disp.getRotation();
        Point p = new Point();
        disp.getRealSize(p);
        width = p.x;
        height = p.y;
    }

    static void handle(String line, OutputStream out) throws Exception {
        String[] a = line.split(" ");
        long t0 = System.nanoTime();
        byte[] body;
        try {
            if (a[0].equals("dump")) {
                long idle = a.length > 1 ? Long.parseLong(a[1]) : 0;
                if (idle > 0) ua.waitForIdle(idle, 10_000);
                AccessibilityNodeInfo root = ua.getRootInActiveWindow();
                for (int retry = 0; root == null && retry < 20; retry++) {
                    // Right after connect the bridge may not be ready (see DumpCommand comment);
                    // retry briefly instead of a fixed 1 s idle wait on every dump.
                    Thread.sleep(50);
                    root = ua.getRootInActiveWindow();
                }
                if (root == null) throw new IllegalStateException("null root");
                displayInfo();
                File f = new File("/data/local/tmp/adb2-ui-dump.xml");
                dumpToFile.invoke(null, root, f, rotation, width, height);
                body = readAll(f);
            } else if (a[0].equals("shot")) {
                String fmt = a.length > 1 ? a[1] : "png";
                Bitmap bmp = ua.takeScreenshot();
                if (bmp == null) throw new IllegalStateException("null bitmap");
                if (fmt.equals("pngfast")) {
                    body = pngFast(bmp, true);
                } else if (fmt.equals("pngfast0")) {
                    body = pngFast(bmp, false);
                } else if (fmt.equals("raw")) {
                    if (bmp.getConfig() != Bitmap.Config.ARGB_8888) {
                        bmp = bmp.copy(Bitmap.Config.ARGB_8888, false);
                    }
                    ByteBuffer bb = ByteBuffer.allocate(16 + bmp.getByteCount());
                    bb.order(java.nio.ByteOrder.LITTLE_ENDIAN);
                    bb.putInt(bmp.getWidth()).putInt(bmp.getHeight()).putInt(1).putInt(0);
                    bmp.copyPixelsToBuffer(bb);
                    body = bb.array();
                } else {
                    ByteArrayOutputStream bos = new ByteArrayOutputStream(1 << 20);
                    Bitmap.CompressFormat cf;
                    int q = 100;
                    if (fmt.equals("png")) cf = Bitmap.CompressFormat.PNG;
                    else if (fmt.equals("webpll")) cf = Bitmap.CompressFormat.WEBP_LOSSLESS;
                    else if (fmt.startsWith("jpeg")) {
                        cf = Bitmap.CompressFormat.JPEG;
                        if (fmt.length() > 4) q = Integer.parseInt(fmt.substring(4));
                    } else throw new IllegalArgumentException("fmt " + fmt);
                    if (bmp.getConfig() == Bitmap.Config.HARDWARE) {
                        bmp = bmp.copy(Bitmap.Config.ARGB_8888, false);
                    }
                    bmp.compress(cf, q, bos);
                    body = bos.toByteArray();
                }
                bmp.recycle();
            } else {
                throw new IllegalArgumentException("unknown " + a[0]);
            }
        } catch (Throwable t) {
            Throwable c = t.getCause() != null ? t.getCause() : t;
            String msg = ("-1 " + c + "\n");
            out.write(msg.getBytes());
            out.flush();
            return;
        }
        double ms = (System.nanoTime() - t0) / 1e6;
        out.write((body.length + " " + String.format("%.2f", ms) + "\n").getBytes());
        out.write(body);
        out.flush();
    }

    // PNG with zlib level 1 and the Up filter, written by hand: Bitmap.compress(PNG) ignores quality
    // and always spends ~0.5 s of Skia/zlib time on a 1080x2424 frame. Output is RGBA8, lossless.
    static byte[] pngFast(Bitmap bmp, boolean up) throws Exception {
        if (bmp.getConfig() != Bitmap.Config.ARGB_8888) bmp = bmp.copy(Bitmap.Config.ARGB_8888, false);
        int w = bmp.getWidth(), h = bmp.getHeight(), stride = w * 4;
        ByteBuffer px = ByteBuffer.allocate(stride * h);
        bmp.copyPixelsToBuffer(px); // ARGB_8888 is stored R,G,B,A in memory
        byte[] p = px.array();
        // ARGB_8888 from takeScreenshot is opaque (setHasAlpha(false)); premultiplication is a no-op.
        java.util.zip.Deflater d = new java.util.zip.Deflater(1);
        ByteArrayOutputStream idat = new ByteArrayOutputStream(1 << 20);
        java.util.zip.DeflaterOutputStream dz = new java.util.zip.DeflaterOutputStream(idat, d, 1 << 16);
        byte[] row = new byte[stride + 1];
        row[0] = 2; // Up
        byte[] none = new byte[] {0};
        for (int y = 0; !up && y < h; y++) {
            // Filter None: no per-byte Java loop, zlib (native) does all the work.
            dz.write(none);
            dz.write(p, y * stride, stride);
        }
        for (int y = 0; up && y < h; y++) {
            int o = y * stride;
            if (y == 0) {
                System.arraycopy(p, 0, row, 1, stride);
            } else {
                int q = o - stride;
                for (int i = 0; i < stride; i++) row[i + 1] = (byte) (p[o + i] - p[q + i]);
            }
            dz.write(row);
        }
        dz.finish();
        ByteArrayOutputStream out = new ByteArrayOutputStream(idat.size() + 64);
        out.write(new byte[] {(byte) 0x89, 'P', 'N', 'G', '\r', '\n', 0x1a, '\n'});
        ByteBuffer ihdr = ByteBuffer.allocate(13);
        ihdr.putInt(w).putInt(h).put((byte) 8).put((byte) 6).put((byte) 0).put((byte) 0).put((byte) 0);
        chunk(out, "IHDR", ihdr.array());
        chunk(out, "IDAT", idat.toByteArray());
        chunk(out, "IEND", new byte[0]);
        return out.toByteArray();
    }

    static void chunk(ByteArrayOutputStream out, String type, byte[] data) throws Exception {
        java.util.zip.CRC32 crc = new java.util.zip.CRC32();
        byte[] t = type.getBytes("US-ASCII");
        out.write(ByteBuffer.allocate(4).putInt(data.length).array());
        out.write(t);
        out.write(data);
        crc.update(t);
        crc.update(data);
        out.write(ByteBuffer.allocate(4).putInt((int) crc.getValue()).array());
    }

    static byte[] readAll(File f) throws Exception {
        try (FileInputStream in = new FileInputStream(f)) {
            byte[] b = new byte[(int) f.length()];
            int off = 0;
            while (off < b.length) {
                int r = in.read(b, off, b.length - off);
                if (r < 0) break;
                off += r;
            }
            return b;
        }
    }
}
