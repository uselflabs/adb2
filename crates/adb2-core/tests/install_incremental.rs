use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
#[cfg(unix)]
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use adb2_core::install_incremental::{Reason, Signature, eligible, lookup, lookup_until, stage};

fn run(args: &[&str]) -> Result<usize, Reason> {
    eligible(args)
}

#[test]
fn one_apk_with_mode_preserving_flags_is_eligible() {
    assert_eq!(run(&["install", "app.apk"]), Ok(1));
    // What Flutter runs.
    assert_eq!(run(&["install", "-t", "-r", "/x/app-debug.apk"]), Ok(3));
    assert_eq!(run(&["install", "-R", "-d", "-g", "-f", "APP.APK"]), Ok(5));
    assert_eq!(
        run(&[
            "install",
            "-i",
            "com.example.store",
            "--user",
            "0",
            "--abi",
            "arm64-v8a",
            "a.apk"
        ]),
        Ok(7)
    );
    assert_eq!(
        run(&[
            "install",
            "--install-location",
            "1",
            "--install-reason",
            "4",
            "a.apk"
        ]),
        Ok(5)
    );
}

#[test]
fn a_flag_that_picks_the_mode_or_is_unknown_means_plain_stock() {
    for flag in [
        "--incremental",
        "--no-incremental",
        "--incr",
        "--streaming",
        "--no-streaming",
        "--fastdeploy",
        "--no-fastdeploy",
        "--apex",
        "--wait",
        "--force-agent",
        "-p",
        "-l",
        "-s",
        "-S",
        "--instant",
        "--staged",
        "--enable-rollback",
        "--multi-package",
        "-rt",
        "",
    ] {
        let got = run(&["install", flag, "a.apk"]);
        assert!(got.is_err(), "{flag:?}: {got:?}");
    }
    assert_eq!(
        run(&["install", "--streaming", "a.apk"]),
        Err(Reason::Flag("--streaming".into()))
    );
}

#[test]
fn only_install_with_one_apk_last() {
    assert_eq!(run(&[]), Err(Reason::NotInstall));
    assert_eq!(run(&["install-multiple", "a.apk"]), Err(Reason::NotInstall));
    assert_eq!(run(&["install"]), Err(Reason::NotOneApkLast));
    assert_eq!(run(&["install", "-r"]), Err(Reason::NotOneApkLast));
    assert_eq!(run(&["install", "a.apex"]), Err(Reason::NotOneApkLast));
    assert_eq!(run(&["install", "a.apk", "-r"]), Err(Reason::NotOneApkLast));
    assert_eq!(
        run(&["install", "a.apk", "b.apk"]),
        Err(Reason::NotOneApkLast)
    );
    assert_eq!(
        run(&["install", "extra", "a.apk"]),
        Err(Reason::NotOneApkLast)
    );
    assert_eq!(
        run(&["install", "-x.apk"]),
        Err(Reason::Flag("-x.apk".into()))
    );
}

/// Stock reads some values as something else: a flag of its own (`client/adb_install.cpp:429-445`),
/// a file to install (`:307-309`), or a word it drops (`:314`).
#[test]
fn a_flag_value_that_stock_would_read_differently_means_plain_stock() {
    for value in [
        "--streaming",
        "-1",
        "x.apk",
        "x.APEX",
        "x.dm",
        "x.sdm",
        "x.idsig",
        "installer",
    ] {
        assert_eq!(
            run(&["install", "-i", value, "a.apk"]),
            Err(Reason::FlagValue("-i".into())),
            "{value}"
        );
    }
    // The value is missing: the APK would be taken for it.
    assert_eq!(
        run(&["install", "--user", "a.apk"]),
        Err(Reason::FlagValue("--user".into()))
    );
}

/// `apksigner` output, see `adb2-proto/tests/fixtures/idsig/README.md`.
const APK: &[u8] = include_bytes!("../../adb2-proto/tests/fixtures/idsig/tiny.apk");
const IDSIG: &[u8] = include_bytes!("../../adb2-proto/tests/fixtures/idsig/tiny.apk.idsig");

fn flipped(b: &[u8], at: usize) -> Vec<u8> {
    let mut b = b.to_vec();
    b[at] ^= 1;
    b
}

/// Where `tiny.apk.idsig` has its root hash.
const ROOT_AT: usize = 0x15;

/// Same size as [`APK`], one bit off: what stock's size check cannot tell apart.
fn other_build() -> Vec<u8> {
    flipped(APK, 100)
}

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("adb2-test-inc-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir(&p).unwrap();
        Tmp(p)
    }

    fn put(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, bytes).unwrap();
        p
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const FLUTTER: &str = "outputs/flutter-apk/app-debug.apk";

fn signature(apk: &Path) -> Result<Signature, Reason> {
    lookup(apk).map(|c| c.signature)
}

#[test]
fn a_signature_beside_the_apk_is_verified() {
    let t = Tmp::new();
    let apk = t.put("a.apk", APK);
    t.put("a.apk.idsig", IDSIG);
    assert_eq!(signature(&apk), Ok(Signature::Beside(IDSIG.to_vec())));
}

#[test]
fn a_signature_beside_that_cannot_be_proven_is_a_mismatch() {
    let mut version3 = IDSIG.to_vec();
    version3[0] = 3;
    let long = [IDSIG, b"x"].concat();
    // The header still states the right root: first a leaf digest, then the padding.
    let tree_at = IDSIG.len() - 4096;
    let damaged_digest = flipped(IDSIG, tree_at);
    let damaged_padding = flipped(IDSIG, IDSIG.len() - 1);
    // The tree is the APK's in both; only what the header says is wrong.
    let wrong_root = flipped(IDSIG, ROOT_AT);
    let wrong_tree_size = flipped(IDSIG, tree_at - 4);
    for (what, apk, idsig) in [
        ("another build", other_build(), IDSIG),
        ("version 3", APK.to_vec(), &version3[..]),
        ("cut short", APK.to_vec(), &IDSIG[..IDSIG.len() - 1]),
        ("a byte too long", APK.to_vec(), &long[..]),
        ("empty", APK.to_vec(), b""),
        ("a damaged tree digest", APK.to_vec(), &damaged_digest[..]),
        ("damaged tree padding", APK.to_vec(), &damaged_padding[..]),
        ("a wrong root", APK.to_vec(), &wrong_root[..]),
        (
            "another stated tree size",
            APK.to_vec(),
            &wrong_tree_size[..],
        ),
    ] {
        let t = Tmp::new();
        // A good one in Gradle's folder does not hide the bad one stock would read.
        t.put("outputs/apk/debug/app-debug.apk.idsig", IDSIG);
        t.put("outputs/flutter-apk/app-debug.apk.idsig", idsig);
        let apk = t.put(FLUTTER, &apk);
        assert_eq!(signature(&apk), Ok(Signature::BesideMismatch), "{what}");
    }
}

#[test]
fn flutter_apk_finds_gradles_signature() {
    for rel in [
        "outputs/apk/debug/app-debug.apk.idsig",
        "outputs/apk/free/debug/app-free-debug.apk.idsig",
    ] {
        let t = Tmp::new();
        let apk = t.put(FLUTTER, APK);
        let path = t.put(rel, IDSIG);
        assert_eq!(
            signature(&apk),
            Ok(Signature::Gradle {
                path,
                bytes: IDSIG.to_vec()
            })
        );
    }
}

#[test]
fn only_a_matching_signature_is_taken_from_gradles_folder() {
    let t = Tmp::new();
    let apk = t.put(FLUTTER, &other_build());
    assert_eq!(signature(&apk), Err(Reason::NoSignature));
    t.put("outputs/apk/debug/app-debug.apk.idsig", IDSIG);
    assert_eq!(signature(&apk), Err(Reason::NoMatch));
}

#[test]
fn a_damaged_tree_in_gradles_folder_is_passed_over() {
    let t = Tmp::new();
    let apk = t.put(FLUTTER, APK);
    t.put(
        "outputs/apk/a/app.apk.idsig",
        &flipped(IDSIG, IDSIG.len() - 4096),
    );
    assert_eq!(signature(&apk), Err(Reason::NoMatch));
    let path = t.put("outputs/apk/b/app.apk.idsig", IDSIG);
    assert_eq!(
        signature(&apk),
        Ok(Signature::Gradle {
            path,
            bytes: IDSIG.to_vec()
        })
    );
}

/// Files that cannot be this APK's do not count towards the 16 that are tried, by path.
#[test]
fn the_search_tries_a_bounded_number_of_signatures() {
    let t = Tmp::new();
    let apk = t.put(FLUTTER, APK);
    for i in 0..20 {
        t.put(&format!("outputs/apk/junk{i:02}.idsig"), b"junk");
    }
    // Another build's: the header and the size fit, the root does not.
    let other = flipped(IDSIG, ROOT_AT);
    for i in 0..15 {
        t.put(&format!("outputs/apk/other{i:02}.idsig"), &other);
    }
    t.put("outputs/apk/z.idsig", IDSIG);
    assert!(matches!(signature(&apk), Ok(Signature::Gradle { .. })));
    t.put("outputs/apk/other15.idsig", &other);
    assert_eq!(signature(&apk), Err(Reason::NoMatch));
}

/// A folder is listed before the folders in it, so the count at the boundary does not depend on
/// the order the filesystem returns names in.
#[test]
fn the_search_reads_a_bounded_number_of_entries() {
    let t = Tmp::new();
    let apk = t.put(FLUTTER, APK);
    // With `debug/`, 255 entries at the top: one is left for the folder's content.
    for i in 0..254 {
        t.put(&format!("outputs/apk/{i}.txt"), b"");
    }
    t.put("outputs/apk/debug/app.apk.idsig", IDSIG);
    assert!(matches!(signature(&apk), Ok(Signature::Gradle { .. })));
    t.put("outputs/apk/254.txt", b"");
    assert_eq!(signature(&apk), Err(Reason::NoSignature));
}

#[test]
fn the_gradle_search_is_for_the_flutter_layout_only_and_bounded() {
    let t = Tmp::new();
    t.put("outputs/apk/debug/app-debug.apk.idsig", IDSIG);
    for rel in ["outputs/other/app-debug.apk", "x/flutter-apk/app-debug.apk"] {
        let apk = t.put(rel, APK);
        assert_eq!(signature(&apk), Err(Reason::NoSignature), "{rel}");
    }
    let t = Tmp::new();
    let apk = t.put(FLUTTER, APK);
    t.put("outputs/apk/a/b/c/app.apk.idsig", IDSIG);
    assert_eq!(signature(&apk), Err(Reason::NoSignature));
}

#[test]
fn an_apk_that_cannot_be_hashed() {
    let t = Tmp::new();
    let empty = t.put("a.apk", b"");
    t.put("a.apk.idsig", IDSIG);
    assert_eq!(signature(&empty), Err(Reason::NotAFile));
    assert_eq!(signature(&t.0), Err(Reason::NotAFile));
    assert!(matches!(signature(&t.0.join("no.apk")), Err(Reason::Io(_))));
}

#[test]
fn staged_side_by_side_without_copying_the_apk_and_removed_on_drop() {
    let t = Tmp::new();
    let apk = t.put(FLUTTER, APK);
    t.put("outputs/apk/debug/app-debug.apk.idsig", IDSIG);
    let staged = stage(&lookup(&apk).unwrap()).unwrap();
    let path = staged.apk().to_path_buf();
    let dir = path.parent().unwrap().to_path_buf();
    assert_eq!(path.file_name().unwrap(), "app-debug.apk");
    assert_eq!(fs::read(dir.join("app-debug.apk.idsig")).unwrap(), IDSIG);
    assert_eq!(fs::read(&path).unwrap(), APK);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(fs::read_link(&path).unwrap(), apk);
    }
    assert_eq!(staged.unchanged(), Ok(()));
    drop(staged);
    assert!(!dir.exists());
    assert_eq!(fs::read(&apk).unwrap(), APK);
}

#[test]
fn a_mismatched_signature_is_left_out_of_the_staged_folder() {
    let t = Tmp::new();
    let apk = t.put("a.apk", &other_build());
    t.put("a.apk.idsig", IDSIG);
    let staged = stage(&lookup(&apk).unwrap()).unwrap();
    let dir = staged.apk().parent().unwrap();
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
}

/// The new file has the old size and modification time, as a restoring copy would leave it.
#[cfg(unix)]
fn replace(apk: &Path) {
    let time = fs::metadata(apk).unwrap().modified().unwrap();
    let new = apk.with_extension("new");
    fs::write(&new, other_build()).unwrap();
    let f = fs::File::options().write(true).open(&new).unwrap();
    f.set_modified(time).unwrap();
    drop(f);
    fs::rename(new, apk).unwrap();
}

#[test]
#[cfg(unix)]
fn an_apk_rewritten_after_the_check_is_refused() {
    let t = Tmp::new();
    let apk = t.put("a.apk", APK);
    t.put("a.apk.idsig", IDSIG);
    let checked = lookup(&apk).unwrap();
    let staged = stage(&checked).unwrap();
    replace(&apk);
    assert_eq!(staged.unchanged(), Err(Reason::ApkChanged));
    assert_eq!(stage(&checked).err(), Some(Reason::ApkChanged));
}

/// `stage` makes its folder in the process's temporary directory, which the other tests here use
/// at the same time, so this looks for a leftover in a process with a directory of its own.
#[test]
fn a_refused_staging_leaves_no_folder() {
    const CHILD: &str = "ADB2_TEST_LEAK";
    if std::env::var_os(CHILD).is_some() {
        let t = Tmp::new();
        let apk = t.put("a.apk", APK);
        t.put("a.apk.idsig", IDSIG);
        let checked = lookup(&apk).unwrap();
        fs::remove_file(&apk).unwrap();
        assert!(matches!(stage(&checked), Err(Reason::Io(_))));
        let left: Vec<_> = fs::read_dir(std::env::temp_dir())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .filter(|n| n.to_string_lossy().starts_with("adb2-inc-"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        println!("looked for a leftover");
        return;
    }
    let tmp = Tmp::new();
    // guard: no-adb (runs this test binary again, for this one test)
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "a_refused_staging_leaves_no_folder",
            "--nocapture",
        ])
        .env(CHILD, "1")
        // `temp_dir` reads the first on Unix, the others on Windows.
        .envs(["TMPDIR", "TMP", "TEMP"].map(|k| (k, &tmp.0)))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && text.contains("looked for a leftover"),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
#[cfg(unix)]
fn a_dangling_link_beside_the_apk_is_a_mismatch() {
    let t = Tmp::new();
    let apk = t.put("a.apk", APK);
    std::os::unix::fs::symlink(t.0.join("gone"), t.0.join("a.apk.idsig")).unwrap();
    assert_eq!(signature(&apk), Ok(Signature::BesideMismatch));
}

/// Opening a fifo waits for a writer that never comes, so the lookup gets a time limit.
#[test]
#[cfg(unix)]
fn a_fifo_for_a_signature_is_not_opened() {
    use std::os::unix::ffi::OsStrExt;
    let t = Tmp::new();
    let apk = t.put("a.apk", APK);
    let fifo = std::ffi::CString::new(t.0.join("a.apk.idsig").as_os_str().as_bytes()).unwrap();
    // SAFETY: a NUL-terminated path that lives across the call.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let (send, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || send.send(signature(&apk)));
    let got = done
        .recv_timeout(Duration::from_secs(10))
        .expect("lookup is stuck on the fifo");
    assert_eq!(got, Ok(Signature::BesideMismatch));
}

/// Same file, size and modification time: only the change time tells.
#[test]
#[cfg(unix)]
fn an_apk_rewritten_in_place_with_its_time_restored_is_refused() {
    let t = Tmp::new();
    let apk = t.put("a.apk", APK);
    t.put("a.apk.idsig", IDSIG);
    let checked = lookup(&apk).unwrap();
    let time = fs::metadata(&apk).unwrap().modified().unwrap();
    // Linux moves the change time once per clock tick.
    std::thread::sleep(Duration::from_millis(50));
    fs::write(&apk, other_build()).unwrap();
    let f = fs::File::options().write(true).open(&apk).unwrap();
    f.set_modified(time).unwrap();
    drop(f);
    assert_eq!(stage(&checked).err(), Some(Reason::ApkChanged));
}

/// Linux stamps a file from a clock that steps once per tick, so a stamp taken straight after a
/// write may stay the same through the next one. `lookup` must not take such a stamp.
#[test]
#[cfg(unix)]
fn lookup_does_not_trust_a_change_time_younger_than_a_clock_tick() {
    use std::os::unix::fs::MetadataExt;
    let t = Tmp::new();
    let apk = t.put("a.apk", APK);
    t.put("a.apk.idsig", IDSIG);
    lookup(&apk).unwrap();
    let m = fs::metadata(&apk).unwrap();
    let changed = UNIX_EPOCH + Duration::new(m.ctime() as u64, m.ctime_nsec() as u32);
    let age = SystemTime::now().duration_since(changed).unwrap();
    assert!(age >= Duration::from_millis(100), "{age:?}");
}

/// The same from outside, with no wait between `lookup` and a rewrite that keeps size and
/// modification time.
#[test]
#[cfg(unix)]
fn a_rewrite_right_after_the_lookup_is_never_missed() {
    use std::io::{Seek, SeekFrom, Write};
    let t = Tmp::new();
    t.put("a.apk.idsig", IDSIG);
    for i in 0..20 {
        let apk = t.put("a.apk", APK);
        let time = fs::metadata(&apk).unwrap().modified().unwrap();
        let checked = lookup(&apk).unwrap();
        let mut f = fs::File::options().write(true).open(&apk).unwrap();
        f.seek(SeekFrom::Start(100)).unwrap();
        f.write_all(&[APK[100] ^ 1]).unwrap();
        f.set_modified(time).unwrap();
        drop(f);
        assert_eq!(
            stage(&checked).and_then(|s| s.unchanged()),
            Err(Reason::ApkChanged),
            "round {i}"
        );
    }
}

/// An APK with no signature of its size pays neither the wait nor the hash, so a deadline that has
/// already passed changes nothing.
#[test]
fn without_a_signature_of_the_right_size_there_is_nothing_to_wait_for() {
    let now = Some(Instant::now());
    let t = Tmp::new();
    let apk = t.put("a.apk", APK);
    assert_eq!(lookup_until(&apk, now).err(), Some(Reason::NoSignature));
    t.put("a.apk.idsig", &IDSIG[..IDSIG.len() - 1]);
    let got = lookup_until(&apk, now).map(|c| c.signature);
    assert_eq!(got, Ok(Signature::BesideMismatch));
    let apk = t.put(FLUTTER, APK);
    t.put("outputs/apk/debug/app-debug.apk.idsig", b"short");
    assert_eq!(lookup_until(&apk, now).err(), Some(Reason::NoMatch));
}

/// Only the time tells the wait apart from a later refusal by the hashing, so the quickest of a
/// few tries counts.
#[test]
#[cfg(unix)]
fn a_deadline_covers_the_wait() {
    let t = Tmp::new();
    t.put("a.apk.idsig", IDSIG);
    let quickest = (0..5)
        .map(|_| {
            // just written, so a wait of 100 ms is due, which does not fit
            let apk = t.put("a.apk", APK);
            let start = Instant::now();
            let got = lookup_until(&apk, Some(start + Duration::from_millis(1)));
            assert_eq!(got.err(), Some(Reason::NoTime));
            start.elapsed()
        })
        .min()
        .unwrap();
    assert!(quickest < Duration::from_millis(60), "{quickest:?}");
}

#[test]
fn a_deadline_covers_the_hashing() {
    let t = Tmp::new();
    let apk = t.put("a.apk", APK);
    t.put("a.apk.idsig", IDSIG);
    // old enough that no wait is due
    std::thread::sleep(std::time::Duration::from_millis(150));
    let got = lookup_until(&apk, Some(Instant::now()));
    assert_eq!(got.err(), Some(Reason::NoTime));
}
