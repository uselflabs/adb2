//! adb2-agent: started by adb2 over `exec:`, speaks `docs/agent-protocol.md` on stdin/stdout.

#[cfg(unix)]
mod unix_main {
    use adb2_agent::{Backend, serve};
    use adb2_proto::agent::ExecOutput;
    use std::io::Read;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;

    const MAX_READ_FILE: u64 = 1024 * 1024;

    #[cfg(target_os = "android")]
    mod props {
        use std::ffi::{CString, c_char, c_void};

        unsafe extern "C" {
            fn __system_property_find(name: *const c_char) -> *const c_void;
            fn __system_property_read_callback(
                pi: *const c_void,
                cb: extern "C" fn(*mut c_void, *const c_char, *const c_char, u32),
                cookie: *mut c_void,
            );
        }

        extern "C" fn collect(
            cookie: *mut c_void,
            _n: *const c_char,
            value: *const c_char,
            _s: u32,
        ) {
            // SAFETY: cookie is the &mut Vec<u8> passed below; value is a NUL-terminated string
            // valid for the duration of the callback (bionic sys/system_properties.h).
            unsafe {
                let out = &mut *(cookie as *mut Vec<u8>);
                out.extend_from_slice(std::ffi::CStr::from_ptr(value).to_bytes());
            }
        }

        /// Read in the property area (mmap), no fork and no socket. Unset reads as empty, like getprop.
        pub fn get(name: &str) -> Result<Vec<u8>, String> {
            let c = CString::new(name).map_err(|_| "NUL in name".to_string())?;
            let mut out = Vec::new();
            // SAFETY: c outlives both calls; the callback only touches `out`.
            unsafe {
                let pi = __system_property_find(c.as_ptr());
                if !pi.is_null() {
                    __system_property_read_callback(
                        pi,
                        collect,
                        &mut out as *mut Vec<u8> as *mut c_void,
                    );
                }
            }
            Ok(out)
        }
    }

    #[cfg(not(target_os = "android"))]
    mod props {
        pub fn get(_name: &str) -> Result<Vec<u8>, String> {
            Err("properties are only available on Android".into())
        }
    }

    struct Sys;

    impl Backend for Sys {
        fn abi(&self) -> &str {
            if cfg!(target_arch = "aarch64") {
                "aarch64-linux-android"
            } else if cfg!(target_arch = "x86_64") {
                "x86_64-linux-android"
            } else {
                "unknown"
            }
        }

        fn getprop(&mut self, name: &str) -> Result<Vec<u8>, String> {
            props::get(name)
        }

        fn exec(&mut self, argv: &[Vec<u8>]) -> Result<ExecOutput, String> {
            let prog = std::ffi::OsStr::from_bytes(&argv[0]);
            let out = std::process::Command::new(prog)
                .args(argv[1..].iter().map(|a| std::ffi::OsStr::from_bytes(a)))
                .stdin(std::process::Stdio::null())
                .output()
                .map_err(|e| e.to_string())?;
            Ok(ExecOutput {
                code: out.status.code().unwrap_or(-1),
                stdout: out.stdout,
                stderr: out.stderr,
            })
        }

        fn stat(&mut self, path: &str) -> Result<(u32, u64, i64), String> {
            let m = std::fs::metadata(path).map_err(|e| e.to_string())?;
            Ok((m.mode(), m.size(), m.mtime()))
        }

        fn read_file(&mut self, path: &str) -> Result<Vec<u8>, String> {
            let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
            let mut v = Vec::new();
            f.take(MAX_READ_FILE + 1)
                .read_to_end(&mut v)
                .map_err(|e| e.to_string())?;
            if v.len() as u64 > MAX_READ_FILE {
                return Err("file larger than 1 MiB".into());
            }
            Ok(v)
        }
    }

    pub fn main() {
        let r = serve(std::io::stdin().lock(), std::io::stdout().lock(), &mut Sys);
        std::process::exit(if r.is_ok() { 0 } else { 1 });
    }
}

#[cfg(unix)]
fn main() {
    unix_main::main();
}

#[cfg(not(unix))]
fn main() {
    eprintln!("adb2-agent runs on Android only");
    std::process::exit(1);
}
