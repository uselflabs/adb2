// Host-JVM test (no android.* classes): pins Session against the vectors that the Rust side
// (crates/adb2-proto/src/auth.rs, ui.rs) asserts on, both taken from python hmac/struct
// (bench/probes/resident-agent/vectors.py). Run: android/ui-helper/build.sh test
import java.io.File;
import dev.adb2.ui.Idle;
import dev.adb2.ui.Lifetime;
import dev.adb2.ui.Session;
import dev.adb2.ui.ShotRules;

import java.io.ByteArrayInputStream;

public class SelfTest {
    static int failed = 0;

    static byte[] unhex(String s) {
        byte[] b = new byte[s.length() / 2];
        for (int i = 0; i < b.length; i++) b[i] = (byte) Integer.parseInt(s.substring(2 * i, 2 * i + 2), 16);
        return b;
    }

    static String hex(byte[] b) {
        return Session.hex(b);
    }

    static void eq(String what, String want, String got) {
        if (!want.equals(got)) {
            failed++;
            System.out.println("FAIL " + what + "\n  want " + want + "\n  got  " + got);
        } else {
            System.out.println("ok   " + what);
        }
    }

    static final String SECRET = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    static final String NS = "a0a1a2a3a4a5a6a7a8a9aaabacadaeaf";
    static final String GREETING = "4132414c0100a0a1a2a3a4a5a6a7a8a9aaabacadaeaf";
    static final String CLIENT = "b0b1b2b3b4b5b6b7b8b9babbbcbdbebf3b64222a1d382dea14b067d1a33adfc1149b79ca3ddff15da432f09e0b9d008e";
    static final String SERVER = "5c000200cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc24303132333435363738396162636465663031323334353637383961626364656630313233147838365f36342d6c696e75782d616e64726f69643e922f67520b4d74fd9ca0a3a1ef67bbb22a3fa7d398e92a221a4f2985376d64";
    static final String HELLO = "0200cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc24303132333435363738396162636465663031323334353637383961626364656630313233147838365f36342d6c696e75782d616e64726f6964";
    static final String REQ_DUMP = "090000002001000000e8030000dbf28a0d429e61486848a5bbdfc752ba63b6892022f8ade6baa80e0857f388b7";
    static final String REQ_RELEASE = "050000002102000000f17c591668c6f026b44b1ad67d12e3ce0652957e1b313e8783ea6733e58b2564";
    static final String REQ_SHOT = "050000003001000000e1bfdbf2681e240d8bd3ef47eb736cabb1a46c20bf92b2f63f35118906526e30";
    static final String RESP_OK = "3300000000010000003c3f786d6c2076657273696f6e3d27312e30273f3e3c68696572617263687920726f746174696f6e3d2230222f3e835d7ce3363b718f5449003854bab1c730d1a84d5952642e1dc8ff363139f306";
    static final String RESP_ERR = "2f00000001020000006e6f5f726f6f740a746865206163746976652077696e646f7720686173206e6f20726f6f74206e6f646521fb0e67956504a0b867dc31766f7c3f4349a73fb38025249492de9ab23a4557";

    public static void main(String[] a) throws Exception {
        // Locale-sensitive formatting (%d, %f, ...) follows the device locale (an A04 printed
        // "1067,22"), so every format call in the helper must name Locale.ROOT. Reads the sources.
        String srcDir = System.getProperty("ui.src");
        if (srcDir == null) throw new AssertionError("run through build.sh test (needs -Dui.src)");
        java.util.regex.Pattern fmt = java.util.regex.Pattern.compile("(\\.format|\\.printf|\\.formatted)\\(\\s*([^,)]*)");
        java.util.regex.Pattern caseMap = java.util.regex.Pattern.compile("\\.(toLowerCase|toUpperCase)\\(\\)|NumberFormat|DecimalFormat|MessageFormat");
        int calls = 0;
        for (java.io.File f : new java.io.File(srcDir).listFiles()) {
            String text = new String(java.nio.file.Files.readAllBytes(f.toPath()), "UTF-8");
            if (caseMap.matcher(text).find()) throw new AssertionError(f.getName() + ": locale-dependent text API");
            java.util.regex.Matcher m = fmt.matcher(text);
            while (m.find()) {
                calls++;
                if (!m.group(2).contains("Locale.ROOT") || m.group(1).equals(".formatted")) {
                    throw new AssertionError(f.getName() + ": '" + m.group() + "' is not Locale.ROOT");
                }
            }
        }
        eq("format calls checked", "true", "" + (calls >= 1));
        // dump requests: idle_ms, optionally the ui TTL
        eq("dump 4 bytes", "[1000, -1]", java.util.Arrays.toString(Session.parseDump(unhex("e8030000"))));
        eq("dump 8 bytes", "[1000, 600]", java.util.Arrays.toString(Session.parseDump(unhex("e803000058020000"))));
        eq("dump 5 bytes refused", "null", "" + Session.parseDump(new byte[5]));
        eq("dump 0xffffffff idle is unsigned", "[4294967295, -1]", java.util.Arrays.toString(Session.parseDump(unhex("ffffffff"))));
        // dump_file: idle_ms, then the path
        Object[] df = Session.parseDumpFile(unhex("e8030000" + hex("/sdcard/x.xml".getBytes())));
        eq("dump_file", "[1000, /sdcard/x.xml]", java.util.Arrays.toString(df));
        eq("dump_file relative path refused", "null", "" + Session.parseDumpFile(unhex("e8030000" + hex("x.xml".getBytes()))));
        eq("dump_file empty path refused", "null", "" + Session.parseDumpFile(unhex("e8030000")));
        eq("dump_file newline refused", "null", "" + Session.parseDumpFile(unhex("e8030000" + hex("/a\nb".getBytes()))));
        // servable(): the helper writes only where `uiautomator dump <path>` in the shell would
        java.nio.file.Path dir = java.nio.file.Files.createTempDirectory("adb2-servable").toRealPath();
        try {
            java.nio.file.Path reg = java.nio.file.Files.createFile(dir.resolve("reg.xml"));
            java.nio.file.Path ln = java.nio.file.Files.createSymbolicLink(dir.resolve("ln.xml"), java.nio.file.Paths.get("/dev/null"));
            java.nio.file.Path dangling = java.nio.file.Files.createSymbolicLink(dir.resolve("dangling.xml"), dir.resolve("nowhere"));
            java.nio.file.Path sub = java.nio.file.Files.createDirectory(dir.resolve("sub"));
            java.nio.file.Path viaDev = java.nio.file.Files.createSymbolicLink(dir.resolve("devlink"), java.nio.file.Paths.get("/dev"));
            eq("servable: missing file", "true", "" + Session.servable(dir.resolve("new.xml").toFile()));
            eq("servable: regular file", "true", "" + Session.servable(reg.toFile()));
            eq("servable: final symlink", "false", "" + Session.servable(ln.toFile()));
            eq("servable: dangling symlink", "false", "" + Session.servable(dangling.toFile()));
            eq("servable: directory", "false", "" + Session.servable(sub.toFile()));
            eq("servable: device node", "false", "" + Session.servable(new File("/dev/null")));
            eq("servable: parent resolving into /dev", "false", "" + Session.servable(viaDev.resolve("zero2").toFile()));
            eq("servable: parent that is a link elsewhere is fine", "true",
                    "" + Session.servable(java.nio.file.Files.createSymbolicLink(dir.resolve("dirlink"), sub).resolve("x.xml").toFile()));
        } finally {
            for (String n : new String[] {"reg.xml", "ln.xml", "dangling.xml", "sub", "devlink", "dirlink"}) {
                new File(dir.toFile(), n).delete();
            }
            dir.toFile().delete();
        }
        eq("busy marker", "41324259", hex(Session.BUSY));
        // the two idle clocks: only ui ops keep the UiAutomation slot, every op keeps the process
        Idle idle = new Idle(0);
        idle.begin(true);
        idle.end(true, 0);
        for (long t = 1_000; t <= 3_000; t += 1_000) {
            idle.begin(false); // a non-ui op (the capture service) every second
            eq("ui idle while a non-ui op runs", "" + (t * 1_000_000L / 1_000_000L), "" + idle.uiIdleMs(t * 1_000_000L));
            idle.end(false, t * 1_000_000L);
        }
        long now = 3_000L * 1_000_000L;
        eq("ui clock ignores non-ui ops", "3000", "" + idle.uiIdleMs(now));
        eq("process clock sees them", "0", "" + idle.procIdleMs(now));
        idle.begin(true);
        eq("a running ui op is never idle", "-1", "" + idle.uiIdleMs(now));
        eq("and keeps the process busy", "-1", "" + idle.procIdleMs(now));
        idle.end(true, now);
        eq("ui clock restarts at its own end", "0", "" + idle.uiIdleMs(now));
        eq("recycle: slot given back, no way back in", "true", "" + Idle.recycleDue(false, false, 0, 32, false));
        eq("recycle: slot given back, queues leaked", "true", "" + Idle.recycleDue(false, true, 32, 32, false));
        eq("recycle: not while the slot is held", "false", "" + Idle.recycleDue(true, false, 99, 32, false));
        eq("recycle: not while a request runs", "false", "" + Idle.recycleDue(false, false, 99, 32, true));
        eq("recycle: healthy helper stays", "false", "" + Idle.recycleDue(false, true, 31, 32, false));
        java.util.Locale.setDefault(java.util.Locale.forLanguageTag("ar-EG"));
        eq("hex is plain under ar-EG", "00ff10a5", hex(new byte[] {0, (byte) 0xff, 0x10, (byte) 0xa5}));
        java.util.Locale.setDefault(java.util.Locale.ROOT);
        // RFC 4231 cases 1 and 2
        byte[] k1 = new byte[20];
        java.util.Arrays.fill(k1, (byte) 0x0b);
        eq("hmac rfc4231 #1", "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7",
                hex(Session.hmac(k1, "Hi There".getBytes())));
        eq("hmac rfc4231 #2", "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
                hex(Session.hmac("Jefe".getBytes(), "what do ya ".getBytes(), "want for nothing?".getBytes())));

        Session s = new Session(unhex(SECRET), unhex(NS), unhex(HELLO));
        eq("greeting", GREETING, hex(s.greeting()));
        byte[] reply = s.acceptClient(unhex(CLIENT));
        eq("server reply (hello + proof)", SERVER, hex(reply));

        eq("open dump request", "20/1/e8030000", describe(s.open(new ByteArrayInputStream(unhex(REQ_DUMP)))));
        eq("open release request", "21/2/", describe(s.open(new ByteArrayInputStream(unhex(REQ_RELEASE)))));
        eq("seal ok", RESP_OK, hex(s.seal(0, 1, "<?xml version='1.0'?><hierarchy rotation=\"0\"/>".getBytes())));
        eq("seal err", RESP_ERR, hex(s.seal(1, 2, "no_root\nthe active window has no root node".getBytes())));

        // a bad proof is refused and nothing is answered
        byte[] bad = unhex(CLIENT);
        bad[20] ^= 1;
        Session s2 = new Session(unhex(SECRET), unhex(NS), unhex(HELLO));
        try {
            s2.acceptClient(bad);
            eq("bad proof refused", "refused", "accepted");
        } catch (Session.AuthException e) {
            eq("bad proof refused", "refused", "refused");
        }

        // replay (same frame twice) and a flipped bit fail the MAC
        Session s3 = new Session(unhex(SECRET), unhex(NS), unhex(HELLO));
        s3.acceptClient(unhex(CLIENT));
        s3.open(new ByteArrayInputStream(unhex(REQ_DUMP)));
        try {
            s3.open(new ByteArrayInputStream(unhex(REQ_DUMP)));
            eq("replay refused", "refused", "accepted");
        } catch (Session.AuthException e) {
            eq("replay refused", "refused", "refused");
        }
        Session s4 = new Session(unhex(SECRET), unhex(NS), unhex(HELLO));
        s4.acceptClient(unhex(CLIENT));
        byte[] flipped = unhex(REQ_DUMP);
        flipped[10] ^= 1;
        try {
            s4.open(new ByteArrayInputStream(flipped));
            eq("flipped bit refused", "refused", "accepted");
        } catch (Session.AuthException e) {
            eq("flipped bit refused", "refused", "refused");
        }
        // a frame length below the header size or above the cap is refused before any allocation
        Session s5 = new Session(unhex(SECRET), unhex(NS), unhex(HELLO));
        s5.acceptClient(unhex(CLIENT));
        try {
            s5.open(new ByteArrayInputStream(unhex("ffffffff00000000000000")));
            eq("oversized frame refused", "refused", "accepted");
        } catch (Session.AuthException e) {
            eq("oversized frame refused", "refused", "refused");
        }
        shot();
        if (failed > 0) {
            System.out.println(failed + " failed");
            System.exit(1);
        }
        System.out.println("all ok");
    }

    /** The capture op (crates/adb2-proto/src/shot.rs): its request rule, and the helper's lifetime rules. */
    static void shot() throws Exception {
        eq("shot op", "30", Integer.toHexString(ShotRules.OP_SHOT));
        Session s = new Session(unhex(SECRET), unhex(NS), unhex(HELLO));
        s.acceptClient(unhex(CLIENT));
        // python: struct.pack("<IBI", 5, 0x30, 1) + its HMAC under k_c2s with counter 0
        eq("open shot request", "30/1/", describe(s.open(new ByteArrayInputStream(unhex(REQ_SHOT)))));
        eq("shot request is empty", "true", "" + ShotRules.validRequest(new byte[0]));
        eq("shot request with bytes refused", "false", "" + ShotRules.validRequest(new byte[1]));
        eq("largest png", "16777211", "" + ShotRules.MAX_PNG);
        s.seal(0, 1, new byte[ShotRules.MAX_PNG]); // the frame limit takes exactly this
        eq("fits", "true", "" + ShotRules.fits(ShotRules.MAX_PNG));
        eq("one byte more does not", "false", "" + ShotRules.fits(ShotRules.MAX_PNG + 1));

        lifetimeWithAStuckDump();
        lifetimeAgainstAnExit();
        captureFailures();
        captureLibrary();
        captureWiring(System.getProperty("ui.src"));
    }

    /**
     * That UiHelper and Shot use the rules tested above. Both import android.*, so this reads their
     * sources: it sees a removed call, not a wrong one (shot_proof.py faults runs them on a device).
     */
    static void captureWiring(String srcDir) throws Exception {
        String helper = source(srcDir, "UiHelper.java");
        String shot = source(srcDir, "Shot.java");
        has("a shot reply is sent under the stall limit, and its connection closes when told to", helper,
                "if \\(f\\.kind == ShotRules\\.OP_SHOT\\) \\{\\s*ShotRules\\.withSendTimeout\\(s::setSoTimeout, ShotRules\\.SEND_STALL_MS,"
                        + "\\s*\\(\\) -> done\\[0\\] = handle\\(sess, f, out\\)\\);");
        has("DisplayControl is kept in one static", shot,
                "static final ShotRules\\.Once<Class<\\?>> displayControl = new ShotRules\\.Once<>\\(\\);");
        has("and every token comes through it", shot, "tokenFrom\\(displayControl\\.get\\(");
        eq("no other Once", "1", "" + (shot.split("new ShotRules\\.Once", -1).length - 1));
        has("below API 34 nothing is started", shot, "byte\\[\\] png\\(\\) throws Failure \\{\\s*"
                + "if \\(!ShotRules\\.supportsSdk\\(Build\\.VERSION\\.SDK_INT\\)\\) \\{\\s*throw ");
        has("a capture runs on the bounded worker", shot, "return bounded\\.call\\(Shot::capture, TIMEOUT_MS\\);");
        has("a probe past its limit is temporary", shot,
                "p\\.destroyForcibly\\(\\);\\s*throw new ShotRules\\.Temporary\\(");
        has("so is a killed one", shot, "if \\(ShotRules\\.temporaryExit\\(rc\\)\\) \\{\\s*throw new ShotRules\\.Temporary\\(");
        has("DisplayControl is loaded only after the probe", shot,
                "displayControl\\.get\\(\\(\\) -> \\{\\s*probeDisplayControl\\(\\);\\s*return loadDisplayControl\\(\\);");
        has("and a failed probe stops there", shot, "if \\(rc != 0\\) throw new Failure\\(");
        has("the library's directory is checked against our uid, and a fault stops there", shot,
                "fault = ShotRules\\.dirFault\\(parent\\.st_mode, parent\\.st_uid, Os\\.getuid\\(\\)\\);\\s*"
                        + "if \\(fault != null\\) throw new Failure\\(\"capture_failed\",");
        has("the file's owner is compared with our uid", shot,
                "ShotRules\\.libraryFault\\(st\\.st_mode, st\\.st_uid, Os\\.getuid\\(\\), sha, wanted\\);");
        has("one open, which follows no link and cannot block on a fifo", shot,
                "Os\\.open\\(lib\\.getPath\\(\\),\\s*OsConstants\\.O_RDONLY \\| OsConstants\\.O_NOFOLLOW \\| OsConstants\\.O_NONBLOCK, 0\\)");
        has("and the facts and the bytes are those of what was opened", shot,
                "Os\\.fstat\\(fd\\)[\\s\\S]*ShotRules\\.sha256Hex\\(new FileInputStream\\(fd\\)\\)[\\s\\S]*ShotRules\\.libraryFault\\(");
        has("a fault stops the load, and only a load that returned is remembered", shot,
                "if \\(fault != null\\) throw new Failure\\(\"bad_library\", ask \\+ \" \" \\+ fault\\);\\s*try \\{\\s*System\\.load\\(lib\\.getPath\\(\\)\\);\\s*\\} catch \\(UnsatisfiedLinkError e\\) \\{\\s*"
                        + "throw new Failure\\(\"unsupported\", e\\.toString\\(\\)\\);\\s*\\}\\s*loaded = true;");
        eq("nothing else loads or remembers", "1 1", (shot.split("System\\.load\\(", -1).length - 1) + " "
                + (shot.split("loaded = true", -1).length - 1));
        has("the helper gives Shot its directory", helper, "Shot\\.dir = new File\\(secretPath\\)\\.getParentFile\\(\\);");
        has("the probe does not judge the display count", source(srcDir, "ShotProbe.java"), "Shot\\.probeRoute\\(\\);");
        String probe = source(srcDir, "ShotProbe.java");
        has("a probe that fails says whether it will again", probe,
                "catch \\(Throwable t\\) \\{\\s*System\\.exit\\(ShotRules\\.probeExit\\(t\\)\\);\\s*\\}\\s*System\\.exit\\(0\\);");
        has("a capture answers unsupported only for a proven permanent failure", shot,
                "throw new Failure\\(ShotRules\\.permanent\\(c\\) \\? \"unsupported\" : \"capture_failed\", c\\.toString\\(\\)\\);");
    }

    /** What the helper accepts before it loads the capture library from its own directory. */
    static void captureLibrary() throws Exception {
        // SHA-256 of "abc", FIPS 180-2 appendix B.1; the name is pinned to the same one in shot.rs
        String abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        eq("the file is named by its content", "libadb2shot-ba7816bf8f01.so", ShotRules.libraryName(abc));
        eq("hashed as a stream", abc,
                ShotRules.sha256Hex(new java.io.ByteArrayInputStream(new byte[] {'a', 'b', 'c'})));

        String other = "0" + abc.substring(1);
        eq("ours, not writable by others, the right bytes", "null null",
                ShotRules.libraryFault(0100444, 2000, 2000, abc, abc) + " "
                        + ShotRules.libraryFault(0100755, 2000, 2000, abc, abc));
        eq("group may write it", "is writable by group or others", ShotRules.libraryFault(0100464, 2000, 2000, abc, abc));
        eq("others may write it", "is writable by group or others", ShotRules.libraryFault(0100446, 2000, 2000, abc, abc));
        eq("another user's", "is owned by another user", ShotRules.libraryFault(0100444, 10123, 2000, abc, abc));
        eq("a directory", "is not a regular file", ShotRules.libraryFault(040700, 2000, 2000, abc, abc));
        eq("a fifo", "is not a regular file", ShotRules.libraryFault(010600, 2000, 2000, abc, abc));
        eq("other bytes", "has another SHA-256", ShotRules.libraryFault(0100444, 2000, 2000, other, abc));

        eq("the helper's directory", "null", "" + ShotRules.dirFault(040700, 2000, 2000));
        eq("open to the group", "is writable by group or others", ShotRules.dirFault(040770, 2000, 2000));
        eq("open to others", "is writable by group or others", ShotRules.dirFault(040702, 2000, 2000));
        eq("of another user", "is owned by another user", ShotRules.dirFault(040700, 0, 2000));
        eq("not a directory", "is not a directory", ShotRules.dirFault(0100600, 2000, 2000));
    }

    static String source(String dir, String name) throws Exception {
        return new String(java.nio.file.Files.readAllBytes(new java.io.File(dir, name).toPath()), "UTF-8");
    }

    static void has(String what, String source, String regex) {
        eq(what, "true", "" + java.util.regex.Pattern.compile(regex).matcher(source).find());
    }

    /** What a failed, slow or unread capture leaves behind (#185 review, findings 2 to 6). */
    static void captureFailures() throws Exception {
        eq("no capture route below API 34", "false false true true", ShotRules.supportsSdk(30) + " "
                + ShotRules.supportsSdk(33) + " " + ShotRules.supportsSdk(34) + " " + ShotRules.supportsSdk(37));

        // DisplayControl is loaded once: a second class loader could not open its library again
        final int[] loads = {0};
        ShotRules.Once<String> once = new ShotRules.Once<>();
        java.util.concurrent.Callable<String> load = () -> "class" + ++loads[0];
        eq("loaded once, then kept", "class1 class1 1", once.get(load) + " " + once.get(load) + " " + loads[0]);
        ShotRules.Once<String> dead = new ShotRules.Once<>();
        final int[] probes = {0};
        String seen = "";
        for (int i = 0; i < 4; i++) {
            try {
                dead.get(() -> {
                    throw new IllegalStateException("probe " + ++probes[0]);
                });
            } catch (IllegalStateException e) {
                seen += e.getMessage() + ";";
            }
        }
        eq("a failed load is remembered", "1 probe 1;probe 1;probe 1;probe 1;", probes[0] + " " + seen);

        // a temporary failure is tried again, but not before the pause; a permanent one never
        eq("only the probe's own permanent exit is kept for good: kills, crashes and a plain 1 are not",
                "true true true true false",
                ShotRules.temporaryExit(137) + " " + ShotRules.temporaryExit(1) + " "
                        + ShotRules.temporaryExit(134) + " " + ShotRules.temporaryExit(139) + " "
                        + ShotRules.temporaryExit(ShotRules.PROBE_PERMANENT_EXIT));
        eq("and a probe that passed is not a failure at all", "false", "" + ShotRules.temporaryExit(0));
        probeVerdicts();
        final long[] now = {0};
        eq("temporary: once, held through the pause, then tried again",
                "1:late 1:late 2:class 2:class", retries(now, new ShotRules.Temporary("late")));
        eq("out of memory is temporary", "1:oom 1:oom 2:class 2:class", retries(now, new OutOfMemoryError("oom")));
        eq("a probe that could not start is temporary", "1:fork 1:fork 2:class 2:class",
                retries(now, new java.io.IOException("fork")));
        // ART reports an error inside a reflective call, or a class load, wrapped around it
        eq("out of memory inside a reflective call is temporary", "1:null 1:null 2:class 2:class",
                retries(now, new java.lang.reflect.InvocationTargetException(new OutOfMemoryError("oom"))));
        eq("so is one a class load was failed by", "1:cnf 1:cnf 2:class 2:class",
                retries(now, new ClassNotFoundException("cnf", new OutOfMemoryError("oom"))));
        eq("permanent: never tried again", "1:gone 1:gone 1:gone 1:gone", retries(now, new NoSuchMethodException("gone")));

        java.util.concurrent.ExecutorService worker = java.util.concurrent.Executors.newSingleThreadExecutor(r -> {
            Thread t = new Thread(r);
            t.setDaemon(true);
            return t;
        });
        ShotRules.Bounded bounded = new ShotRules.Bounded(worker);
        final java.util.concurrent.CountDownLatch release = new java.util.concurrent.CountDownLatch(1);
        eq("a task that outlives the limit", "TimeoutException", outcome(bounded, () -> {
            await(release);
            return "late";
        }, 100));
        eq("nothing queues behind it", "Busy", outcome(bounded, () -> "queued", 1_000));
        release.countDown();
        Thread.sleep(200);
        eq("and the worker serves again once it returns", "ok", outcome(bounded, () -> "ok", 1_000));

        // the send timeout covers the reply and only the reply: reads wait without limit
        final StringBuilder order = new StringBuilder();
        ShotRules.withSendTimeout(ms -> order.append(ms).append(' '), 15_000, () -> order.append("send "));
        eq("timeout around the send", "15000 send 0 ", order.toString());
        order.setLength(0);
        try {
            ShotRules.withSendTimeout(ms -> order.append(ms).append(' '), 15_000, () -> {
                throw new java.io.IOException("stalled");
            });
        } catch (java.io.IOException e) {
            order.append(e.getMessage());
        }
        eq("restored when the send fails", "15000 0 stalled", order.toString());
    }

    /** Which failures of the token route are proven to come back: the APIs are not there. */
    static void probeVerdicts() {
        Throwable oom = new OutOfMemoryError("oom");
        eq("a missing class, method or library, or a refusal by the platform, is permanent",
                "true true true true true",
                ShotRules.permanent(new ClassNotFoundException("x")) + " "
                        + ShotRules.permanent(new NoSuchMethodException("x")) + " "
                        + ShotRules.permanent(new UnsatisfiedLinkError("x")) + " "
                        + ShotRules.permanent(new UnsupportedOperationException("x")) + " "
                        + ShotRules.permanent(new java.lang.reflect.InvocationTargetException(new NoClassDefFoundError("x"))));
        eq("anything that can pass is not, however it is wrapped", "false false false false false false false",
                ShotRules.permanent(oom) + " "
                        + ShotRules.permanent(new java.lang.reflect.InvocationTargetException(oom)) + " "
                        + ShotRules.permanent(new ClassNotFoundException("x", oom)) + " "
                        + ShotRules.permanent(new NoClassDefFoundError("x").initCause(new java.io.IOException())) + " "
                        + ShotRules.permanent(new java.lang.reflect.InvocationTargetException(new RuntimeException("dead"))) + " "
                        + ShotRules.permanent(new ExceptionInInitializerError(new RuntimeException("dead"))) + " "
                        + ShotRules.permanent(new IllegalStateException("x")));
        eq("the probe's exit says which", ShotRules.PROBE_PERMANENT_EXIT + " 1 1",
                ShotRules.probeExit(new NoSuchMethodException("x")) + " " + ShotRules.probeExit(oom) + " "
                        + ShotRules.probeExit(new RuntimeException("x")));
    }

    /** Gets at 0, 59, 60 and 120 from a loader that fails the first time only, as "calls:answer". */
    static String retries(long[] now, Throwable first) {
        ShotRules.Once<String> once = new ShotRules.Once<>(() -> now[0], 60);
        final int[] calls = {0};
        StringBuilder seen = new StringBuilder();
        for (long t : new long[] {0, 59, 60, 120}) {
            now[0] = t;
            String got;
            try {
                got = once.get(() -> {
                    if (++calls[0] == 1) {
                        if (first instanceof Error) throw (Error) first;
                        throw (Exception) first;
                    }
                    return "class";
                });
            } catch (Throwable e) {
                got = e.getMessage();
            }
            seen.append(seen.length() == 0 ? "" : " ").append(calls[0]).append(':').append(got);
        }
        return seen.toString();
    }

    static String outcome(ShotRules.Bounded b, java.util.concurrent.Callable<String> task, long ms) {
        try {
            return b.call(task, ms);
        } catch (Exception e) {
            return e.getClass().getSimpleName();
        }
    }

    /** Runs `body` on its own thread; false when it has not finished within `ms`. */
    static boolean finishes(long ms, Runnable body) throws InterruptedException {
        Thread t = new Thread(body);
        t.setDaemon(true);
        t.start();
        t.join(ms);
        return !t.isAlive();
    }

    /** A thread holding the UiAutomation lock, as a dump does in waitForIdle, until `done`. */
    static Thread stuckDump(Object uiLock, java.util.concurrent.CountDownLatch done) throws InterruptedException {
        java.util.concurrent.CountDownLatch held = new java.util.concurrent.CountDownLatch(1);
        Thread t = new Thread(() -> {
            synchronized (uiLock) {
                held.countDown();
                await(done);
            }
        });
        t.setDaemon(true);
        t.start();
        held.await();
        return t;
    }

    static void await(java.util.concurrent.CountDownLatch l) {
        try {
            l.await();
        } catch (InterruptedException e) {
            throw new IllegalStateException(e);
        }
    }

    static void lifetimeWithAStuckDump() throws Exception {
        final Object uiLock = new Object();
        final Lifetime life = new Lifetime(uiLock, 0);
        java.util.concurrent.CountDownLatch done = new java.util.concurrent.CountDownLatch(1);
        Thread dump = stuckDump(uiLock, done);
        final String[] seen = {"not run"};
        boolean finished = finishes(2_000, () -> {
            life.begin(false);
            life.capture(() -> seen[0] = life.capturing() + " " + Thread.holdsLock(life));
            life.end(false, 1_000_000L);
        });
        eq("a capture begins, runs and ends while a dump is stuck", "true", "" + finished);
        eq("counted while it runs, no monitor held", "true false", seen[0]);
        done.countDown();
        dump.join(5_000);
        eq("cleared after", "false", "" + life.capturing());
        try {
            life.capture(() -> {
                throw new IllegalStateException("capture failed");
            });
            eq("a throwing capture propagates", "thrown", "returned");
        } catch (IllegalStateException e) {
            eq("a throwing capture propagates", "thrown", "thrown");
        }
        eq("cleared after a throw", "false", "" + life.capturing());
    }

    static void lifetimeAgainstAnExit() throws Exception {
        final long ms = 1_000_000L;
        final Object uiLock = new Object();
        // a release that waits behind a dump, with a capture starting meanwhile
        final Lifetime life = new Lifetime(uiLock, 0);
        java.util.concurrent.CountDownLatch done = new java.util.concurrent.CountDownLatch(1);
        Thread dump = stuckDump(uiLock, done);
        final boolean[] released = {false};
        Thread release = new Thread(() -> released[0] = life.exitForRelease());
        release.setDaemon(true);
        release.start();
        java.util.concurrent.CountDownLatch in = new java.util.concurrent.CountDownLatch(1);
        java.util.concurrent.CountDownLatch out = new java.util.concurrent.CountDownLatch(1);
        Thread capture = new Thread(() -> life.capture(() -> {
            in.countDown();
            await(out);
        }));
        capture.setDaemon(true);
        capture.start();
        eq("the capture starts before the exit is decided", "true",
                "" + in.await(2, java.util.concurrent.TimeUnit.SECONDS));
        done.countDown();
        release.join(5_000);
        eq("so the release does not exit", "false false", released[0] + " " + life.exiting());
        eq("nor does the watchdog", "false", "" + life.exitIfDue(10_000 * ms, 1_000, false, true, 0, 32));
        out.countDown();
        capture.join(5_000);
        dump.join(5_000);

        // the process TTL and the recycle rule
        eq("not before the TTL", "false", "" + life.exitIfDue(999 * ms, 1_000, false, true, 0, 32));
        life.begin(true);
        eq("not while a request runs", "false", "" + life.exitIfDue(10_000 * ms, 1_000, false, false, 0, 32));
        life.end(true, 10_000 * ms);
        eq("a UiAutomation that cannot reconnect ends it at once", "true",
                "" + life.exitIfDue(10_000 * ms, 1_000, false, false, 0, 32));
        final String[] ran = {"not run"};
        eq("no capture after the decision", "false", "" + life.capture(() -> ran[0] = "ran"));
        eq("and nothing ran", "not run", ran[0]);
        eq("no request either", "false", "" + life.begin(false));
        final Lifetime idleOne = new Lifetime(uiLock, 0);
        eq("the TTL exit", "true", "" + idleOne.exitIfDue(1_000 * ms, 1_000, false, true, 0, 32));
        final Lifetime released2 = new Lifetime(uiLock, 0);
        eq("an idle release exits", "true", "" + released2.exitForRelease());
        eq("no capture after a release", "false", "" + released2.capture(() -> ran[0] = "ran"));

        // both exits racing a capture, many times: a capture that runs never sees the decision
        int overtaken = 0;
        for (int i = 0; i < 4_000; i++) {
            final Lifetime l = new Lifetime(uiLock, 0);
            final boolean byTtl = i % 2 == 0;
            final java.util.concurrent.CyclicBarrier go = new java.util.concurrent.CyclicBarrier(2);
            final boolean[] bad = {false};
            Thread c = new Thread(() -> {
                meet(go);
                l.capture(() -> {
                    Thread.yield();
                    bad[0] = l.exiting();
                });
            });
            c.start();
            meet(go);
            if (byTtl) l.exitIfDue(10_000 * ms, 1_000, false, true, 0, 32);
            else l.exitForRelease();
            c.join(5_000);
            if (bad[0]) overtaken++;
        }
        eq("exits racing a capture that was overtaken", "0", "" + overtaken);
    }

    static void meet(java.util.concurrent.CyclicBarrier b) {
        try {
            b.await();
        } catch (InterruptedException | java.util.concurrent.BrokenBarrierException e) {
            throw new IllegalStateException(e);
        }
    }

    static String describe(Session.Frame f) {
        return Integer.toHexString(f.kind) + "/" + f.id + "/" + hex(f.payload);
    }
}
