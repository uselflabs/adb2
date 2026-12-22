//! The `screencap` raw frame to PNG encoder, shared by `adb2-agent encode png-fast` and the UI
//! helper's native library (`crates/adb2-shot`), so both reproduce stock by the same guards.

use std::io::Read;

/// `w, h, format, dataspace`, four native-endian (little-endian on Android's ABIs) u32 writes
/// before the pixel rows: `saveImage`, `frameworks/base/cmds/screencap/screencap.cpp:246-255`
/// (android-17.0.0_r2). Releases before Android 10 had no dataspace word (12 bytes); they are not
/// accepted, because the length alone cannot prove which layout a short stream has.
pub const HEADER_LEN: usize = 16;

/// `PIXEL_FORMAT_RGBA_8888`, `ui/PixelFormat.h`. RGBX_8888 (2) is not accepted: nothing in this
/// repo shows what stock's PNG holds for its alpha byte, so the host falls back to stock.
const FORMAT_RGBA_8888: u32 = 1;

/// `COLORSPACE_SRGB`, the only dataspace word accepted. The word is `dataSpaceToInt` of the
/// captured dataspace: 1 sRGB, 2 Display-P3, 0 for every other dataspace
/// (`frameworks/base/cmds/screencap/screencap.cpp:46-48,113-121`, android-17.0.0_r2). Stock does not
/// encode from that word: it passes the real dataspace to `ABitmap_compressWithGainmap` (`screencap.cpp:229`),
/// which tags the PNG from it (`frameworks/base/libs/hwui/apex/android_bitmap.cpp:313-332`,
/// android-17.0.0_r2) and rejects `ADATASPACE_UNKNOWN` (`:317`). Only for sRGB is the tag known
/// (sBIT and sRGB, measured), so P3 and the 0 bucket fall back to stock rather than be guessed.
const DATASPACE_SRGB: u32 = 1;

/// A frame larger than this is not a screen: refuse before allocating for it.
const MAX_PIXEL_BYTES: u64 = 256 << 20;

/// Exit status when the byte count is not `w*h*4`: `screencap` failed or was cut short, or the
/// stream has extra bytes.
pub const EXIT_BAD_LENGTH: i32 = 2;
/// Exit status for a frame this encoder is not verified for (format, header, size).
pub const EXIT_UNSUPPORTED: i32 = 3;
/// Exit status for an I/O failure on stdin or stdout.
pub const EXIT_IO: i32 = 4;

#[derive(Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// Fewer or more bytes than the header promises.
    BadLength(String),
    Unsupported(String),
    Io(String),
}

impl EncodeError {
    pub fn exit_code(&self) -> i32 {
        match self {
            EncodeError::BadLength(_) => EXIT_BAD_LENGTH,
            EncodeError::Unsupported(_) => EXIT_UNSUPPORTED,
            EncodeError::Io(_) => EXIT_IO,
        }
    }
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EncodeError::BadLength(m) | EncodeError::Unsupported(m) | EncodeError::Io(m) => {
                f.write_str(m)
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Header {
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub dataspace: u32,
}

impl Header {
    pub fn new(width: u32, height: u32, format: u32, dataspace: u32) -> Header {
        Header {
            width,
            height,
            format,
            dataspace,
        }
    }

    /// Bytes of pixel rows the header promises (`w * 4` per row, `frameworks/base/cmds/screencap/screencap.cpp:258`, android-17.0.0_r2).
    pub fn pixel_bytes(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height) * 4
    }
}

pub fn parse_header(b: &[u8; HEADER_LEN]) -> Result<Header, EncodeError> {
    let word = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().expect("4 bytes"));
    let h = Header::new(word(0), word(1), word(2), word(3));
    check_header(&h)?;
    Ok(h)
}

/// Refuse a frame this encoder is not verified for.
pub fn check_header(h: &Header) -> Result<(), EncodeError> {
    if h.format != FORMAT_RGBA_8888 {
        return Err(EncodeError::Unsupported(format!(
            "pixel format {} is not RGBA_8888 (1)",
            h.format
        )));
    }
    if h.dataspace != DATASPACE_SRGB {
        return Err(EncodeError::Unsupported(format!(
            "dataspace {} is not sRGB (1)",
            h.dataspace
        )));
    }
    if h.width == 0 || h.height == 0 || h.pixel_bytes() > MAX_PIXEL_BYTES {
        return Err(EncodeError::Unsupported(format!(
            "implausible frame size {}x{}",
            h.width, h.height
        )));
    }
    Ok(())
}

/// Read one frame from `input` and return its PNG. Reads at most one byte past the promised end,
/// so a long stream is detected without buffering it.
pub fn encode_stream(input: &mut impl Read) -> Result<Vec<u8>, EncodeError> {
    let mut hdr = [0u8; HEADER_LEN];
    let got = read_up_to(input, &mut hdr)?;
    if got < HEADER_LEN {
        return Err(EncodeError::BadLength(format!(
            "input ended after {got} bytes, inside the {HEADER_LEN}-byte header"
        )));
    }
    let h = parse_header(&hdr)?;
    let want = h.pixel_bytes() as usize;
    let mut px = vec![0u8; want + 1];
    let n = read_up_to(input, &mut px)?;
    if n != want {
        return Err(EncodeError::BadLength(format!(
            "{}x{} needs {want} pixel bytes, input has {}{}",
            h.width,
            h.height,
            n,
            if n > want { " or more" } else { "" }
        )));
    }
    px.truncate(want);
    encode_packed(&h, &px)
}

/// The guards on the pixels, then the encode. `px` is `w*h*4` bytes and `h` passed `check_header`.
fn encode_packed(h: &Header, px: &[u8]) -> Result<Vec<u8>, EncodeError> {
    // Stock marks the buffer premultiplied and Skia un-premultiplies on encode
    // (`frameworks/base/cmds/screencap/screencap.cpp:223`, android-17.0.0_r2); with every alpha at 255 that is the identity, otherwise the raw bytes
    // would differ from stock's PNG. A display capture is opaque in practice, so this is a guard.
    if px.chunks_exact(4).any(|p| p[3] != 255) {
        return Err(EncodeError::Unsupported(
            "a pixel has alpha below 255 (stock un-premultiplies)".into(),
        ));
    }
    encode_rgba(h.width, h.height, px)
}

/// Encode a frame whose rows start `stride_px` pixels apart, as a locked gralloc buffer lays them
/// out. The last row needs only its `width` pixels. Same guards as [`encode_stream`].
pub fn encode_rows(h: &Header, stride_px: u32, src: &[u8]) -> Result<Vec<u8>, EncodeError> {
    check_header(h)?;
    let row = h.width as usize * 4;
    let step = stride_px as usize * 4;
    let need = (h.height as usize - 1)
        .checked_mul(step)
        .and_then(|n| n.checked_add(row));
    if step < row || need.is_none_or(|n| src.len() < n) {
        return Err(EncodeError::BadLength(format!(
            "{}x{} at stride {stride_px} does not fit {} bytes",
            h.width,
            h.height,
            src.len()
        )));
    }
    let mut px = Vec::new();
    // check_header bounds this by MAX_PIXEL_BYTES; a failed allocation aborts otherwise
    px.try_reserve_exact(row * h.height as usize)
        .map_err(|e| EncodeError::Io(format!("out of memory: {e}")))?;
    for y in 0..h.height as usize {
        px.extend_from_slice(&src[y * step..y * step + row]);
    }
    encode_packed(h, &px)
}

/// Fill `buf` as far as the stream goes; the count is less than `buf.len()` only at EOF.
fn read_up_to(r: &mut impl Read, buf: &mut [u8]) -> Result<usize, EncodeError> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(EncodeError::Io(format!("reading stdin: {e}"))),
        }
    }
    Ok(n)
}

/// Fast deflate with the Up filter: the setting measured at ~15 ms for a 1080x2424 frame
/// (`bench/probes/screen-ui/rawenc`). Lossless: a decoder returns exactly `px`.
fn encode_rgba(w: u32, h: u32, px: &[u8]) -> Result<Vec<u8>, EncodeError> {
    let mut out = Vec::with_capacity(px.len() / 4);
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    e.set_filter(png::FilterType::Up);
    e.set_adaptive_filter(png::AdaptiveFilterType::NonAdaptive);
    let enc_err = |e: png::EncodingError| EncodeError::Io(format!("png encode: {e}"));
    e.write_header()
        .map_err(enc_err)?
        .write_image_data(px)
        .map_err(enc_err)?;
    Ok(add_srgb_chunks(&out))
}

/// Insert `sBIT 08 08 08 08` and `sRGB 00` (perceptual) after IHDR, as stock's PNG of an sRGB
/// frame has them (measured on an emulator capture; chunk order IHDR, sBIT, sRGB, IDAT).
fn add_srgb_chunks(png: &[u8]) -> Vec<u8> {
    // signature (8) + IHDR chunk (4 length + 4 type + 13 data + 4 crc)
    const AFTER_IHDR: usize = 8 + 25;
    let mut v = Vec::with_capacity(png.len() + 25);
    v.extend_from_slice(&png[..AFTER_IHDR]);
    for (ty, data) in [(b"sBIT", &[8u8, 8, 8, 8][..]), (b"sRGB", &[0u8][..])] {
        v.extend((data.len() as u32).to_be_bytes());
        v.extend_from_slice(ty);
        v.extend_from_slice(data);
        let mut crc = crc32fast::Hasher::new();
        crc.update(ty);
        crc.update(data);
        v.extend(crc.finalize().to_be_bytes());
    }
    v.extend_from_slice(&png[AFTER_IHDR..]);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2x2 RGBA frame as gralloc may lay it out: stride 3 pixels, so 4 junk bytes end each row.
    const STRIDED: [u8; 24] = [
        255, 0, 0, 255, 0, 255, 0, 255, 9, 9, 9, 9, //
        0, 0, 255, 255, 1, 2, 3, 255, 9, 9, 9, 9,
    ];
    const PACKED: [u8; 16] = [
        255, 0, 0, 255, 0, 255, 0, 255, //
        0, 0, 255, 255, 1, 2, 3, 255,
    ];
    /// The `screencap` header of that frame: w=2 h=2 format=1 dataspace=1.
    const HDR: [u8; 16] = [2, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];

    fn decode(png_bytes: &[u8]) -> Vec<u8> {
        let mut r = png::Decoder::new(std::io::Cursor::new(png_bytes))
            .read_info()
            .expect("valid png");
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).expect("frame");
        buf.truncate(info.buffer_size());
        buf
    }

    #[test]
    fn strided_rows_are_packed_and_encode_to_the_same_png_as_the_stream() {
        let got = encode_rows(&Header::new(2, 2, 1, 1), 3, &STRIDED).unwrap();
        assert_eq!(decode(&got), PACKED);
        let stream = [&HDR[..], &PACKED[..]].concat();
        assert_eq!(got, encode_stream(&mut stream.as_slice()).unwrap());
    }

    #[test]
    fn the_last_row_need_not_carry_its_padding() {
        let got = encode_rows(&Header::new(2, 2, 1, 1), 3, &STRIDED[..20]).unwrap();
        assert_eq!(decode(&got), PACKED);
    }

    #[test]
    fn a_frame_the_stream_refuses_is_refused_here_too() {
        for h in [
            Header::new(2, 2, 2, 1),
            Header::new(2, 2, 1, 2),
            Header::new(2, 2, 1, 0),
            Header::new(0, 2, 1, 1),
        ] {
            let e = encode_rows(&h, 3, &STRIDED).unwrap_err();
            assert!(matches!(e, EncodeError::Unsupported(_)), "{h:?}: {e:?}");
        }
        let mut px = STRIDED;
        px[7] = 254;
        let e = encode_rows(&Header::new(2, 2, 1, 1), 3, &px).unwrap_err();
        assert!(matches!(e, EncodeError::Unsupported(_)), "{e:?}");
        // junk alpha in the padding is not a pixel
        let mut px = STRIDED;
        px[11] = 0;
        assert!(encode_rows(&Header::new(2, 2, 1, 1), 3, &px).is_ok());
    }

    #[test]
    fn a_short_buffer_or_a_stride_below_the_width_is_refused_not_read_past() {
        for (stride, len) in [(3u32, 19usize), (1, 24), (0, 24)] {
            let e = encode_rows(&Header::new(2, 2, 1, 1), stride, &STRIDED[..len]).unwrap_err();
            assert!(
                matches!(e, EncodeError::BadLength(_)),
                "{stride} {len}: {e:?}"
            );
        }
    }
}
