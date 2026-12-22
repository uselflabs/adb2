//! The Android half: `AHardwareBuffer` (API 26+) and raw JNI. Proven only on a device.

use std::ffi::{CString, c_char, c_void};

use jni_sys::{JNIEnv, jbyte, jbyteArray, jclass, jint, jobject, jsize};

use crate::{Fail, guarded};

/// `AHardwareBuffer_Desc`, `android/hardware_buffer.h`.
#[repr(C)]
#[derive(Default)]
struct Desc {
    width: u32,
    height: u32,
    layers: u32,
    format: u32,
    usage: u64,
    stride: u32,
    rfu0: u32,
    rfu1: u64,
}

/// `AHARDWAREBUFFER_USAGE_CPU_READ_OFTEN`, `android/hardware_buffer.h`.
const CPU_READ_OFTEN: u64 = 3;

// the JNI bridge (`hardware_buffer_jni.h`) is exported by libandroid only, not libnativewindow
#[link(name = "android")]
unsafe extern "C" {
    fn AHardwareBuffer_fromHardwareBuffer(env: *mut JNIEnv, buffer: jobject) -> *mut c_void;
}

#[link(name = "nativewindow")]
unsafe extern "C" {
    fn AHardwareBuffer_describe(buffer: *const c_void, out: *mut Desc);
    fn AHardwareBuffer_lock(
        buffer: *mut c_void,
        usage: u64,
        fence: i32,
        rect: *const c_void,
        out: *mut *mut c_void,
    ) -> i32;
    fn AHardwareBuffer_unlock(buffer: *mut c_void, fence: *mut i32) -> i32;
}

/// Unlocks on every path, a panic included.
struct Locked(*mut c_void);

impl Drop for Locked {
    fn drop(&mut self) {
        // SAFETY: constructed only after a successful lock of this buffer
        unsafe {
            AHardwareBuffer_unlock(self.0, std::ptr::null_mut());
        }
    }
}

/// # Safety
/// `env` and `hardware_buffer` are the live JNI arguments of the calling native method.
unsafe fn encode(
    env: *mut JNIEnv,
    hardware_buffer: jobject,
    dataspace: u32,
) -> Result<Vec<u8>, Fail> {
    // SAFETY: see above; the returned pointer is borrowed from the Java object, which outlives this call
    let buffer = unsafe { AHardwareBuffer_fromHardwareBuffer(env, hardware_buffer) };
    if buffer.is_null() {
        return Err(Fail::Failed("no AHardwareBuffer".into()));
    }
    let mut d = Desc::default();
    // SAFETY: `buffer` is non-null and `d` has the header's layout
    unsafe { AHardwareBuffer_describe(buffer, &mut d) };
    let header = adb2_png::Header::new(d.width, d.height, d.format, dataspace);
    // before the lock: a format with another pixel size would make the length below wrong
    adb2_png::check_header(&header)?;
    if d.layers != 1 || d.stride < d.width {
        return Err(Fail::Unsupported(format!(
            "{} layers, stride {} for width {}",
            d.layers, d.stride, d.width
        )));
    }
    let mut pixels = std::ptr::null_mut();
    // SAFETY: a CPU read lock of the whole buffer; fence -1 means "already signalled"
    let rc =
        unsafe { AHardwareBuffer_lock(buffer, CPU_READ_OFTEN, -1, std::ptr::null(), &mut pixels) };
    if rc != 0 || pixels.is_null() {
        return Err(Fail::Failed(format!("AHardwareBuffer_lock: {rc}")));
    }
    let _locked = Locked(buffer);
    let len = (d.height as usize - 1) * d.stride as usize * 4 + d.width as usize * 4;
    // SAFETY: a locked RGBA_8888 buffer holds `stride * 4` bytes per row, `height` rows
    let src = unsafe { std::slice::from_raw_parts(pixels.cast::<u8>(), len) };
    Ok(adb2_png::encode_rows(&header, d.stride, src)?)
}

/// # Safety
/// `env` is the live JNI environment of this thread.
unsafe fn throw(env: *mut JNIEnv, fail: &Fail) {
    let (class, msg) = match fail {
        Fail::Unsupported(m) => (c"java/lang/UnsupportedOperationException", m),
        Fail::Failed(m) => (c"java/lang/IllegalStateException", m),
    };
    let msg = CString::new(msg.replace('\0', " ")).unwrap_or_default();
    // SAFETY: a JNI function table has these entries in every version
    unsafe {
        let t = &**env;
        if let (Some(find), Some(throw)) = (t.FindClass, t.ThrowNew) {
            let c = find(env, class.as_ptr());
            if !c.is_null() {
                throw(env, c, msg.as_ptr().cast::<c_char>());
            }
        }
    }
}

/// `static native byte[] encode(HardwareBuffer buffer, int dataspace)` of `dev.adb2.ui.Shot`:
/// the PNG, or null with a Java exception pending. `dataspace` is the `screencap` header word.
///
/// # Safety
/// Called by the JVM with the arguments of that declaration.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_dev_adb2_ui_Shot_encode(
    env: *mut JNIEnv,
    _class: jclass,
    buffer: jobject,
    dataspace: jint,
) -> jbyteArray {
    // SAFETY: the JVM's own arguments
    match guarded(|| unsafe { encode(env, buffer, dataspace as u32) }) {
        Ok(png) => {
            // SAFETY: `env` is live; the copy stays within the array just allocated
            unsafe {
                let t = &**env;
                let (Some(new), Some(set)) = (t.NewByteArray, t.SetByteArrayRegion) else {
                    return std::ptr::null_mut();
                };
                // check_header bounds the frame to 256 MiB, so the PNG length fits a jsize
                let array = new(env, png.len() as jsize);
                if !array.is_null() {
                    set(
                        env,
                        array,
                        0,
                        png.len() as jsize,
                        png.as_ptr().cast::<jbyte>(),
                    );
                }
                array
            }
        }
        Err(fail) => {
            // SAFETY: `env` is live
            unsafe { throw(env, &fail) };
            std::ptr::null_mut()
        }
    }
}
