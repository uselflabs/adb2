//! `libadb2shot.so`, pushed to the helper's directory: `dev.adb2.ui.Shot.encode` locks the captured
//! `HardwareBuffer` for CPU reads and encodes it png-fast with [`adb2_png`].
//!
//! The library shares the helper's process with the ui service, so nothing here may end it: a panic
//! is caught (this needs `panic = "unwind"`, the `shot` profile) and becomes a Java exception.

use std::panic::{AssertUnwindSafe, catch_unwind};

#[cfg(all(target_os = "android", panic = "abort"))]
compile_error!("libadb2shot.so must be built with panic=unwind: cargo build --profile shot");

#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
    /// The frame cannot be reproduced exactly: the host takes the `screencap` route.
    Unsupported(String),
    Failed(String),
}

impl From<adb2_png::EncodeError> for Fail {
    fn from(e: adb2_png::EncodeError) -> Fail {
        match e {
            adb2_png::EncodeError::Unsupported(m) => Fail::Unsupported(m),
            other => Fail::Failed(other.to_string()),
        }
    }
}

/// Run `f`, turning a panic into [`Fail::Failed`] so that none crosses the JNI boundary.
pub fn guarded<T>(f: impl FnOnce() -> Result<T, Fail>) -> Result<T, Fail> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|p| {
        let msg = p
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| p.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown".into());
        Err(Fail::Failed(format!("panic: {msg}")))
    })
}

#[cfg(target_os = "android")]
mod jni;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_becomes_a_typed_failure_and_does_not_unwind_out() {
        let r: Result<(), Fail> = guarded(|| panic!("boom {}", 7));
        assert_eq!(r, Err(Fail::Failed("panic: boom 7".into())));
    }

    #[test]
    fn an_unsupported_frame_stays_apart_from_a_failure() {
        let e = |x: adb2_png::EncodeError| guarded::<()>(|| Err(x.into()));
        assert_eq!(
            e(adb2_png::EncodeError::Unsupported("p3".into())),
            Err(Fail::Unsupported("p3".into()))
        );
        assert_eq!(
            e(adb2_png::EncodeError::BadLength("short".into())),
            Err(Fail::Failed("short".into()))
        );
        assert_eq!(guarded(|| Ok(5)), Ok(5));
    }
}
