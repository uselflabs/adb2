//! Opt-in incremental install, the part before stock runs (#69, `docs/research/install-fast.md`).
//!
//! Stock `adb install X.apk` goes incremental by itself when `X.apk.idsig` is beside the APK, and
//! falls back to streaming when that fails (`client/adb_install.cpp:470-525`,
//! `client/incremental.cpp:203`, `:295-315`, android-17.0.0_r2). So nothing here talks to a device:
//! it finds the signature, proves it belongs to this APK, and puts the two side by side.
//! Every error is a [`Reason`] to run plain stock, never a failed install.
//!
//! Not covered: the APK being rewritten after the last [`Staged::unchanged`], also while stock's
//! `inc-server` still reads it, which it may do after `adb install` has returned
//! (`client/incremental.cpp:380-425`). The device verifies the blocks it gets against the root.
//! Without Unix inode numbers and change times, a rewrite that keeps size and modification time is
//! not seen.
//!
//! Both the root hash and the tree stored in the `.idsig` must be the APK's. Stock sends that tree
//! as it is (`client/incremental_server.cpp:165-170`, `:361-394`), so a damaged one under a right
//! root could pass the install and fail reads on the device later.

use std::ffi::OsStr;
use std::fmt::{self, Write as _};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(unix)]
use std::time::Duration;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use adb2_proto::idsig::{self, TreeHasher};

/// Bounds on the search in Gradle's folder. An app's APK is at most two folders down,
/// `<flavors, combined into one name>/<buildType>/`; only test APKs, which Flutter does not copy,
/// are a third (`VariantPathHelper.getDirectorySegments`, Android Gradle plugin 8.11.1).
const MAX_DEPTH: usize = 2;
const MAX_ENTRIES: usize = 256;
const MAX_CANDIDATES: usize = 16;

/// How old a change time must be before it is trusted to move on the next write. Linux stamps files
/// from the coarse clock, which steps once per tick (`current_time`, `fs/inode.c`, v6.12), at most
/// 10 ms apart (`CONFIG_HZ` 100); 6.13 and later give a finer stamp only after a query, and only on
/// some file systems (`Documentation/filesystems/multigrain-ts.rst`). A younger one could survive a
/// rewrite, so it is waited out, as git distrusts an index entry as new as the index
/// (`Documentation/technical/racy-git.txt`).
#[cfg(unix)]
const SETTLE: Duration = Duration::from_millis(100);
/// For a change time without a fraction: the file system may keep whole seconds, or two of them.
#[cfg(unix)]
const SETTLE_WHOLE_SECONDS: Duration = Duration::from_millis(2100);

#[derive(Debug, PartialEq, Eq)]
pub enum Reason {
    NotInstall,
    NotOneApkLast,
    Flag(String),
    FlagValue(String),
    /// The APK is empty or not a regular file.
    NotAFile,
    NoSignature,
    /// Signatures were found in Gradle's folder, none of those tried is for these bytes.
    NoMatch,
    ApkChanged,
    /// Its change time is ahead of this host's clock (a file system with a clock of its own).
    ClockAhead,
    /// The caller's deadline does not cover the wait or the hashing.
    NoTime,
    Io(String),
}

/// One line, for a person: it may carry the user's bytes, so control characters are escaped.
impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Reason::NotInstall => "not an install".into(),
            Reason::NotOneApkLast => "it needs exactly one .apk, as the last argument".into(),
            // every prefix of it from `--incr` on is the same request (`client/adb_install.cpp`)
            Reason::Flag(flag) if flag.len() >= 6 && "--incremental".starts_with(flag.as_str()) => {
                "--incremental was asked for, so it is left to stock".into()
            }
            Reason::Flag(flag) => format!("option {flag} is not covered"),
            Reason::FlagValue(flag) => format!("the value of {flag} is missing or not covered"),
            Reason::NotAFile => "the APK is empty or not a file".into(),
            Reason::NoSignature => {
                "no .idsig found (Gradle writes one with enableV4Signing)".into()
            }
            Reason::NoMatch => "no .idsig of Gradle's matches the APK".into(),
            Reason::ApkChanged => "the APK changed while it was checked".into(),
            Reason::ClockAhead => "the APK's change time is ahead of this computer's clock".into(),
            Reason::NoTime => "the time limit leaves too little time to check the signature".into(),
            Reason::Io(e) => format!("cannot read or stage it: {e}"),
        };
        for c in text.chars() {
            if c.is_control() {
                write!(f, "{}", c.escape_default())?;
            } else {
                f.write_char(c)?;
            }
        }
        Ok(())
    }
}

impl From<io::Error> for Reason {
    fn from(e: io::Error) -> Self {
        Reason::Io(e.to_string())
    }
}

/// The signature for an APK, with the bytes that were checked: staging writes these, so a file
/// rewritten since cannot slip in.
#[derive(Debug, PartialEq, Eq)]
pub enum Signature {
    /// `<apk>.idsig` is there and belongs to the APK: stock would go incremental by itself.
    Beside(Vec<u8>),
    /// `<apk>.idsig` is there and cannot be proven to belong to the APK. Stock checks only the
    /// tree size (`client/incremental.cpp:140-157`) and would use it, so the staged copy of the
    /// APK goes without it.
    BesideMismatch,
    /// Found in Gradle's folder for the copy that Flutter installs.
    Gradle { path: PathBuf, bytes: Vec<u8> },
}

/// What tells that a file is the one that was hashed.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    /// Device, inode and change time: a restored modification time does not restore these.
    #[cfg(unix)]
    id: (u64, u64, i64, i64),
}

impl Stamp {
    fn of(m: &fs::Metadata) -> Stamp {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Stamp {
            len: m.len(),
            modified: m.modified().ok(),
            #[cfg(unix)]
            id: (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()),
        }
    }

    fn check(&self, m: &fs::Metadata) -> Result<(), Reason> {
        if Stamp::of(m) == *self {
            Ok(())
        } else {
            Err(Reason::ApkChanged)
        }
    }
}

pub struct Checked {
    pub signature: Signature,
    /// Absolute, so that a link to it works from the staging folder.
    apk: PathBuf,
    stamp: Stamp,
}

/// A signature whose header fits the APK's size, not yet proven.
struct Candidate {
    path: PathBuf,
    bytes: Vec<u8>,
    root: [u8; 32],
    /// Where the tree starts in `bytes`.
    tree_at: usize,
}

/// `None` unless the whole file is a header and a tree of the size an APK of `apk_len` needs.
fn candidate(path: PathBuf, apk_len: u64) -> io::Result<Option<Candidate>> {
    // A fifo here would block the open for ever.
    if !fs::metadata(&path)?.is_file() {
        return Ok(None);
    }
    let tree = idsig::tree_size_for_file(apk_len);
    // Header, its tree size field, the tree, and one byte to notice a longer file.
    let limit = (idsig::MAX_SIGNATURE as u64 + 5).saturating_add(tree);
    let mut bytes = Vec::new();
    File::open(&path)?.take(limit).read_to_end(&mut bytes)?;
    let Ok(h) = idsig::parse_header(&bytes) else {
        return Ok(None);
    };
    if u64::from(h.tree_size) != tree || (h.header_len as u64 + tree) != bytes.len() as u64 {
        return Ok(None);
    }
    let (root, tree_at) = (h.root, h.header_len);
    Ok(Some(Candidate {
        path,
        bytes,
        root,
        tree_at,
    }))
}

/// The first candidate whose root and tree are the APK's, reading the APK once however many there
/// are.
fn matching(
    apk: &mut File,
    len: u64,
    found: Vec<Candidate>,
    until: Option<Instant>,
) -> Result<Option<Candidate>, Reason> {
    let mut hasher = TreeHasher::new();
    let mut buf = vec![0; 256 * 1024];
    let mut read = 0;
    loop {
        if until.is_some_and(|u| Instant::now() >= u) {
            return Err(Reason::NoTime);
        }
        let n = match apk.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        read += n as u64;
        // A file that keeps growing must not keep us here.
        if read > len {
            return Err(Reason::ApkChanged);
        }
        hasher.update(&buf[..n]);
    }
    if read != len {
        return Err(Reason::ApkChanged);
    }
    Ok(hasher.finish().and_then(|t| {
        found
            .into_iter()
            .find(|c| t.root == c.root && t.tree == c.bytes[c.tree_at..])
    }))
}

/// Gradle's `outputs/apk/`, when `apk` is the copy Flutter puts in `outputs/flutter-apk/`.
fn gradle_dir(apk: &Path) -> Option<PathBuf> {
    let flutter = apk.parent()?;
    let outputs = flutter.parent()?;
    (flutter.file_name()? == "flutter-apk" && outputs.file_name()? == "outputs")
        .then(|| outputs.join("apk"))
}

/// The `.idsig` files under `dir`, within the bounds. Links to folders are not followed.
fn idsig_files(dir: PathBuf) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut dirs = vec![(dir, 0)];
    let mut seen = 0;
    while let Some((dir, depth)) = dirs.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.take(MAX_ENTRIES - seen).flatten() {
            seen += 1;
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if depth < MAX_DEPTH {
                    dirs.push((path, depth + 1));
                }
            } else if path.extension().is_some_and(|e| e == "idsig") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn beside(apk: &Path) -> PathBuf {
    let mut name = apk.as_os_str().to_owned();
    name.push(".idsig");
    name.into()
}

/// How long to wait before a file changed at `changed` (since 1970) can be stamped at `now`.
/// [`Reason::NoTime`] when that wait does not fit into the time `left`.
#[cfg(unix)]
fn settle_wait(
    changed: Duration,
    now: Duration,
    left: Option<Duration>,
) -> Result<Option<Duration>, Reason> {
    let settle = if changed.subsec_nanos() == 0 {
        SETTLE_WHOLE_SECONDS
    } else {
        SETTLE
    };
    // Ahead of this clock: somebody else's, which says nothing about its next step.
    let age = now.checked_sub(changed).ok_or(Reason::ClockAhead)?;
    let wait = settle.checked_sub(age).filter(|wait| !wait.is_zero());
    match (wait, left) {
        (Some(wait), Some(left)) if wait >= left => Err(Reason::NoTime),
        _ => Ok(wait),
    }
}

/// The metadata of `file`, once its change time is old enough for [`Stamp`] to rely on.
fn settled(file: &File, until: Option<Instant>) -> Result<fs::Metadata, Reason> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let wait = |m: &fs::Metadata, left: Option<Duration>| {
            // Before 1970 counts as long ago.
            let changed = u64::try_from(m.ctime())
                .map_or(Duration::ZERO, |s| Duration::new(s, m.ctime_nsec() as u32));
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            settle_wait(changed, now, left)
        };
        let meta = file.metadata()?;
        let left = until.map(|u| u.saturating_duration_since(Instant::now()));
        let Some(pause) = wait(&meta, left)? else {
            return Ok(meta);
        };
        std::thread::sleep(pause);
        let meta = file.metadata()?;
        match wait(&meta, None)? {
            None => Ok(meta),
            // Written to again meanwhile.
            Some(_) => Err(Reason::ApkChanged),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = until;
        Ok(file.metadata()?)
    }
}

/// Finds the signature of `apk` and proves it: beside the APK, else in Gradle's folder.
pub fn lookup(apk: &Path) -> Result<Checked, Reason> {
    lookup_until(apk, None)
}

/// [`lookup`], giving up with [`Reason::NoTime`] rather than waiting or hashing past `until`.
pub fn lookup_until(apk: &Path, until: Option<Instant>) -> Result<Checked, Reason> {
    let apk = std::path::absolute(apk)?;
    let meta = fs::metadata(&apk)?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(Reason::NotAFile);
    }
    let len = meta.len();

    // Signatures of the right size first: without one there is nothing to wait for or to hash.
    let beside = beside(&apk);
    let is_beside = fs::symlink_metadata(&beside).is_ok();
    let found: Vec<Candidate> = if is_beside {
        // Unreadable counts as unproven: it is there, and stock would open it.
        candidate(beside, len).ok().flatten().into_iter().collect()
    } else {
        let paths = gradle_dir(&apk).map(idsig_files).unwrap_or_default();
        if paths.is_empty() {
            return Err(Reason::NoSignature);
        }
        // The limit counts files that could be this APK's, so others do not use it up.
        paths
            .into_iter()
            .filter_map(|p| candidate(p, len).ok().flatten())
            .take(MAX_CANDIDATES)
            .collect()
    };
    if found.is_empty() {
        if !is_beside {
            return Err(Reason::NoMatch);
        }
        // Nothing was proven, so the stamp only has to name the file that gets staged.
        return Ok(Checked {
            signature: Signature::BesideMismatch,
            apk,
            stamp: Stamp::of(&meta),
        });
    }

    let mut file = File::open(&apk)?;
    let meta = settled(&file, until)?;
    if meta.len() != len {
        return Err(Reason::ApkChanged);
    }
    let stamp = Stamp::of(&meta);
    let proven = matching(&mut file, len, found, until)?;
    let signature = match proven {
        Some(c) if is_beside => Signature::Beside(c.bytes),
        Some(c) => Signature::Gradle {
            path: c.path,
            bytes: c.bytes,
        },
        None if is_beside => Signature::BesideMismatch,
        None => return Err(Reason::NoMatch),
    };
    // Both: the open file was not written to, and the path still names it.
    stamp.check(&file.metadata()?)?;
    stamp.check(&fs::metadata(&apk)?)?;
    Ok(Checked {
        signature,
        apk,
        stamp,
    })
}

/// A private folder with the APK (a link, not a copy) and its `.idsig`, removed on drop.
pub struct Staged {
    dir: PathBuf,
    apk: PathBuf,
    source: PathBuf,
    stamp: Stamp,
}

impl Staged {
    /// The path to hand to stock in place of the user's.
    pub fn apk(&self) -> &Path {
        &self.apk
    }

    /// Call right before starting stock: refuses an APK rewritten since it was hashed.
    pub fn unchanged(&self) -> Result<(), Reason> {
        self.stamp.check(&fs::metadata(&self.source)?)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        // Removes the link, never what it points to. A failure (Windows, while `inc-server`
        // holds a file) leaves the folder behind.
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn private_dir() -> io::Result<PathBuf> {
    static N: AtomicUsize = AtomicUsize::new(0);
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    let mut tries = 0;
    loop {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("adb2-inc-{}-{nanos}-{n}", std::process::id()));
        // `create` fails on anything already there, so nobody else's folder or link is used.
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tries < 8 => tries += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Stock names the file it sends after the path it is given, so the link keeps the APK's name.
fn link(original: &Path, link: &Path) -> io::Result<()> {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(original, link);
    // Windows lets few users make symlinks. A hard link needs the same volume.
    #[cfg(not(unix))]
    return fs::hard_link(original, link);
}

pub fn stage(checked: &Checked) -> Result<Staged, Reason> {
    let name = checked.apk.file_name().ok_or(Reason::NotAFile)?;
    // Before the folder exists: nothing would remove it if this returned early.
    checked.stamp.check(&fs::metadata(&checked.apk)?)?;
    let dir = private_dir()?;
    let staged = Staged {
        apk: dir.join(name),
        dir,
        source: checked.apk.clone(),
        stamp: checked.stamp,
    };
    link(&staged.source, &staged.apk)?;
    match &checked.signature {
        Signature::Beside(bytes) | Signature::Gradle { bytes, .. } => {
            File::create_new(beside(&staged.apk))?.write_all(bytes)?;
        }
        Signature::BesideMismatch => {}
    }
    Ok(staged)
}

/// Flags that change what is installed but not how stock sends it. Each is a case of
/// `makeInstallParams` (`PackageManagerShellCommand.java:3665-3688`, android-17.0.0_r2).
const SWITCHES: [&str; 6] = ["-r", "-R", "-t", "-d", "-g", "-f"];

/// The same, for flags that take the next argument as a value (`:3670`, `:3722-3744`).
const WITH_VALUE: [&str; 5] = [
    "-i",
    "--abi",
    "--user",
    "--install-location",
    "--install-reason",
];

fn has_suffix(arg: &OsStr, suffix: &str) -> bool {
    let a = arg.as_encoded_bytes();
    a.len() >= suffix.len() && a[a.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

/// Stock finds its mode flags, files and dropped words by the text alone, wherever they stand
/// (`client/adb_install.cpp:307-319`, `:429-445`), so a value that looks like one is not a value.
fn plain_value(v: &OsStr) -> bool {
    let b = v.as_encoded_bytes();
    !b.starts_with(b"-")
        && !b.starts_with(b"install")
        && ![".apk", ".apex", ".dm", ".sdm", ".idsig"]
            .iter()
            .any(|s| has_suffix(v, s))
}

/// Whether `args` (starting at `install`) may take the fast path, and where the APK is in it.
/// Allowlist only: whatever is not known to leave the install mode alone goes to plain stock.
pub fn eligible<S: AsRef<OsStr>>(args: &[S]) -> Result<usize, Reason> {
    let mut args = args.iter().map(AsRef::as_ref).enumerate();
    if args.next().is_none_or(|(_, a)| a != "install") {
        return Err(Reason::NotInstall);
    }
    let mut apk = None;
    while let Some((i, arg)) = args.next() {
        if apk.is_some() {
            // Anything after the APK: stock streams only the last argument (`:165`).
            return Err(Reason::NotOneApkLast);
        }
        if SWITCHES.iter().any(|f| arg == *f) {
            continue;
        }
        if let Some(flag) = WITH_VALUE.iter().find(|f| arg == **f) {
            match args.next() {
                Some((_, v)) if plain_value(v) => continue,
                _ => return Err(Reason::FlagValue((*flag).into())),
            }
        }
        if arg.is_empty() || arg.as_encoded_bytes().starts_with(b"-") {
            return Err(Reason::Flag(arg.to_string_lossy().into_owned()));
        }
        if !has_suffix(arg, ".apk") {
            return Err(Reason::NotOneApkLast);
        }
        apk = Some(i);
    }
    apk.ok_or(Reason::NotOneApkLast)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// No test can set a file's change time, so the two cases that need one are here.
    #[test]
    fn a_change_time_is_waited_out_only_as_far_as_it_makes_sense() {
        let at = Duration::from_millis;
        assert_eq!(settle_wait(at(5_001), at(5_001), None), Ok(Some(at(100))));
        assert_eq!(settle_wait(at(5_001), at(5_071), None), Ok(Some(at(30))));
        assert_eq!(settle_wait(at(5_001), at(5_101), None), Ok(None));
        assert_eq!(settle_wait(at(5_001), at(9_000), None), Ok(None));
        // a wait that does not fit into the time left is not started
        let left = |ms| Some(at(ms));
        assert_eq!(
            settle_wait(at(5_001), at(5_001), left(100)),
            Err(Reason::NoTime)
        );
        assert_eq!(
            settle_wait(at(5_001), at(5_001), left(101)),
            Ok(Some(at(100)))
        );
        assert_eq!(settle_wait(at(5_001), at(5_101), left(0)), Ok(None));
        // whole seconds: the file system may not keep more
        assert_eq!(settle_wait(at(5_000), at(5_101), None), Ok(Some(at(1_999))));
        assert_eq!(settle_wait(at(5_000), at(7_100), None), Ok(None));
        // another clock, ahead of ours by however little: never waited for
        assert_eq!(
            settle_wait(at(5_101), at(5_100), None),
            Err(Reason::ClockAhead)
        );
        assert_eq!(
            settle_wait(at(7_000), at(5_001), None),
            Err(Reason::ClockAhead)
        );
        assert_eq!(
            settle_wait(at(9_000), at(1_000), None),
            Err(Reason::ClockAhead)
        );
    }
}
