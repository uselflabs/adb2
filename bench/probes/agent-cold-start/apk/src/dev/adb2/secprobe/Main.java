package dev.adb2.secprobe;

import android.app.Activity;
import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.net.LocalSocketAddress;
import android.os.Bundle;
import android.util.Log;
import java.io.BufferedReader;
import java.io.FileReader;
import java.net.InetSocketAddress;
import java.net.Socket;

/** Runs in the untrusted_app SELinux domain; logs (tag adb2secprobe) which agent endpoints an
 *  ordinary app can reach. Intent extras: abs (abstract name), tcp (port), squat (name to bind). */
public class Main extends Activity {
    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        final String abs = getIntent().getStringExtra("abs");
        final int tcp = getIntent().getIntExtra("tcp", 0);
        final String squat = getIntent().getStringExtra("squat");
        new Thread(() -> {
            log("context " + readLine("/proc/self/attr/current"));
            try (LocalSocket s = new LocalSocket()) {
                s.connect(new LocalSocketAddress(abs, LocalSocketAddress.Namespace.ABSTRACT));
                log("connect abstract OK");
            } catch (Exception e) { log("connect abstract " + e); }
            try (Socket s = new Socket()) {
                s.connect(new InetSocketAddress("127.0.0.1", tcp), 2000);
                log("connect tcp OK");
            } catch (Exception e) { log("connect tcp " + e); }
            try { new LocalServerSocket(squat); log("bind abstract (squat) OK"); }
            catch (Exception e) { log("bind abstract (squat) " + e); }
            log("read /proc/net/unix " + readLine("/proc/net/unix"));
            log("done");
            finish();
        }).start();
    }
    private static String readLine(String p) {
        try (BufferedReader r = new BufferedReader(new FileReader(p))) { return "OK: " + r.readLine(); }
        catch (Exception e) { return e.toString(); }
    }
    private static void log(String m) { Log.i("adb2secprobe", m); }
}
