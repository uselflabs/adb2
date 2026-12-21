// Probe (bench/probes/screen-ui/spawn, #74): CPU-read a capture HardwareBuffer from the resident
// Java helper without hwui's GPU readback, and lay it out exactly like `screencap` raw output
// (16-byte header w,h,format,dataspace then packed rows; frameworks/base/cmds/screencap/screencap.cpp
// saveImage raw branch, android-17.0.0_r2). Bitmap.copy() on a HARDWARE bitmap is a GPU draw, which
// is the suspect for the +-1 diffs seen with UiAutomation.takeScreenshot (docs/research/screen-ui.md A).
#include <android/hardware_buffer_jni.h>
#include <jni.h>
#include <stdint.h>
#include <string.h>

JNIEXPORT jlong JNICALL Java_ShotSrv_lockCopy(JNIEnv* env, jclass cls, jobject hb, jobject dst,
                                              jint dataspace) {
    (void)cls;
    AHardwareBuffer* b = AHardwareBuffer_fromHardwareBuffer(env, hb);
    if (!b) return -1;
    AHardwareBuffer_Desc d;
    AHardwareBuffer_describe(b, &d);
    // 4 bytes per pixel only: RGBA_8888 = 1, RGBX_8888 = 2 (same codes as ui/PixelFormat.h).
    if (d.format != 1 && d.format != 2) return -2;
    uint8_t* out = (*env)->GetDirectBufferAddress(env, dst);
    jlong cap = (*env)->GetDirectBufferCapacity(env, dst);
    size_t row = (size_t)d.width * 4;
    jlong need = 16 + (jlong)row * d.height;
    if (!out || cap < need) return -3;
    void* p = NULL;
    int r = AHardwareBuffer_lock(b, AHARDWAREBUFFER_USAGE_CPU_READ_OFTEN, -1, NULL, &p);
    if (r != 0 || !p) return -4;
    uint32_t hdr[4] = {d.width, d.height, d.format, (uint32_t)dataspace};
    memcpy(out, hdr, 16);
    const uint8_t* src = p;
    for (uint32_t y = 0; y < d.height; y++) memcpy(out + 16 + y * row, src + (size_t)y * d.stride * 4, row);
    AHardwareBuffer_unlock(b, NULL);
    return need;
}
