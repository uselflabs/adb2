//! `adb2-agent encode png-fast`: raw `screencap` output on a reader, a PNG on a writer.
//!
//! The host runs `screencap | adb2-agent encode png-fast` because stock's `screencap -p` spends
//! ~90% of its time in Skia's quality-100 PNG encode (`docs/research/screen-ui.md` section 2 B).
//! A pipe hides `screencap`'s own failure, so this encoder is the check: it writes nothing unless
//! the input is exactly one complete frame of a format it has been verified to reproduce.

use std::io::{Read, Write};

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
    /// Bytes of pixel rows the header promises (`w * 4` per row, `frameworks/base/cmds/screencap/screencap.cpp:258`, android-17.0.0_r2).
    pub fn pixel_bytes(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height) * 4
    }
}

pub fn parse_header(b: &[u8; HEADER_LEN]) -> Result<Header, EncodeError> {
    let word = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().expect("4 bytes"));
    let h = Header {
        width: word(0),
        height: word(1),
        format: word(2),
        dataspace: word(3),
    };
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
    Ok(h)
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
    // Stock marks the buffer premultiplied and Skia un-premultiplies on encode
    // (`frameworks/base/cmds/screencap/screencap.cpp:223`, android-17.0.0_r2); with every alpha at 255 that is the identity, otherwise the raw bytes
    // would differ from stock's PNG. A display capture is opaque in practice, so this is a guard.
    if px.chunks_exact(4).any(|p| p[3] != 255) {
        return Err(EncodeError::Unsupported(
            "a pixel has alpha below 255 (stock un-premultiplies)".into(),
        ));
    }
    encode_rgba(h.width, h.height, &px)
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

/// The `encode png-fast` command: its exit status. Nothing reaches `output` on a failure, and the
/// reason goes to `err` (one line).
pub fn run(input: &mut impl Read, output: &mut impl Write, err: &mut impl Write) -> i32 {
    let png = match encode_stream(input) {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "adb2-agent encode png-fast: {e}");
            return e.exit_code();
        }
    };
    match output.write_all(&png).and_then(|()| output.flush()) {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "adb2-agent encode png-fast: writing stdout: {e}");
            EXIT_IO
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `screencap` header for a 2x2 RGBA_8888 frame, little-endian words w=2 h=2 f=1 dataspace=1
    /// (`dataSpaceToInt` maps an sRGB capture to 1, `frameworks/base/cmds/screencap/screencap.cpp:113-121`, android-17.0.0_r2; the encoder accepts only 1).
    const HDR_2X2: [u8; 16] = [2, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
    const PX_2X2: [u8; 16] = [
        255, 0, 0, 255, 0, 255, 0, 255, //
        0, 0, 255, 255, 1, 2, 3, 255,
    ];

    fn frame(hdr: &[u8], px: &[u8]) -> Vec<u8> {
        [hdr, px].concat()
    }

    fn decode(png_bytes: &[u8]) -> (u32, u32, png::ColorType, Vec<u8>) {
        let mut r = png::Decoder::new(std::io::Cursor::new(png_bytes))
            .read_info()
            .expect("valid png");
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).expect("frame");
        buf.truncate(info.buffer_size());
        (info.width, info.height, info.color_type, buf)
    }

    #[test]
    fn round_trip_returns_the_input_pixels() {
        let png = encode_stream(&mut frame(&HDR_2X2, &PX_2X2).as_slice()).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let (w, h, ct, px) = decode(&png);
        assert_eq!((w, h, ct), (2, 2, png::ColorType::Rgba));
        assert_eq!(px, PX_2X2);
    }

    #[test]
    fn round_trip_on_a_frame_larger_than_one_deflate_block() {
        let (w, h) = (300u32, 200u32);
        let px: Vec<u8> = (0..w * h * 4)
            .map(|i| {
                if i % 4 == 3 {
                    255
                } else {
                    (i * 7 + i / 301) as u8
                }
            })
            .collect();
        let mut hdr = Vec::new();
        for v in [w, h, 1, 1] {
            hdr.extend(v.to_le_bytes());
        }
        let png = encode_stream(&mut frame(&hdr, &px).as_slice()).unwrap();
        let (dw, dh, _, dpx) = decode(&png);
        assert_eq!((dw, dh), (w, h));
        assert_eq!(dpx, px);
    }

    /// `(type, data)` of every chunk, in file order.
    fn chunks(b: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut i = 8;
        let mut v = Vec::new();
        while i < b.len() {
            let n = u32::from_be_bytes(b[i..i + 4].try_into().unwrap()) as usize;
            let t = String::from_utf8(b[i + 4..i + 8].to_vec()).unwrap();
            v.push((t, b[i + 8..i + 8 + n].to_vec()));
            i += 12 + n;
        }
        v
    }

    fn with_hdr(dataspace: u32, px: &[u8]) -> Vec<u8> {
        let mut h = vec![2, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0];
        h.extend(dataspace.to_le_bytes());
        frame(&h, px)
    }

    #[test]
    fn colour_chunks_match_stocks_for_an_srgb_frame() {
        // Stock's PNG of an sRGB frame (emulator, 1080x2424, `screencap -p`) holds, in order, IHDR,
        // sBIT 08 08 08 08, sRGB 00 (perceptual), IDAT..., IEND, and no gAMA/cHRM/iCCP.
        let png = encode_stream(&mut frame(&HDR_2X2, &PX_2X2).as_slice()).unwrap();
        let c = chunks(&png);
        let names: Vec<&str> = c.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(&names[..3], ["IHDR", "sBIT", "sRGB"]);
        assert!(names[3..names.len() - 1].iter().all(|n| *n == "IDAT"));
        assert_eq!(names.last(), Some(&"IEND"));
        assert_eq!(c[1].1, [8, 8, 8, 8]);
        assert_eq!(c[2].1, [0]);
        // the chunk CRCs must be right: the decoder rejects a bad one
        decode(&png);
    }

    #[test]
    fn a_dataspace_other_than_srgb_is_unsupported_not_guessed() {
        // 2 = Display-P3, 0 = any other dataspace (`dataSpaceToInt`, `frameworks/base/cmds/screencap/screencap.cpp:113-121`, android-17.0.0_r2): stock tags
        // from the real dataspace, which is not known here
        for ds in [0u32, 2, 7] {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let rc = run(&mut with_hdr(ds, &PX_2X2).as_slice(), &mut out, &mut err);
            assert_eq!(rc, EXIT_UNSUPPORTED, "dataspace {ds}");
            assert!(out.is_empty());
        }
    }

    #[test]
    fn any_pixel_with_alpha_below_255_is_unsupported() {
        // stock un-premultiplies (`frameworks/base/cmds/screencap/screencap.cpp:223`, android-17.0.0_r2); the raw bytes would not match its PNG
        for at in [3usize, 7, 15] {
            let mut px = PX_2X2;
            px[at] = 254;
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let rc = run(&mut with_hdr(1, &px).as_slice(), &mut out, &mut err);
            assert_eq!(rc, EXIT_UNSUPPORTED, "alpha byte at {at}");
            assert!(out.is_empty());
        }
    }

    #[test]
    fn header_words_are_width_height_format_dataspace() {
        let h = parse_header(&[0x38, 4, 0, 0, 0x78, 9, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]).unwrap();
        assert_eq!(
            h,
            Header {
                width: 1080,
                height: 2424,
                format: 1,
                dataspace: 1
            }
        );
        assert_eq!(h.pixel_bytes(), 1080 * 2424 * 4);
    }

    #[test]
    fn short_input_is_rejected_and_writes_nothing() {
        let short = frame(&HDR_2X2, &PX_2X2[..15]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let rc = run(&mut short.as_slice(), &mut out, &mut err);
        assert_eq!(rc, EXIT_BAD_LENGTH);
        assert!(out.is_empty(), "a truncated frame must not produce a PNG");
        assert!(String::from_utf8_lossy(&err).contains("needs 16 pixel bytes, input has 15"));
    }

    #[test]
    fn long_input_is_rejected_and_writes_nothing() {
        let long = frame(&HDR_2X2, &[PX_2X2.as_slice(), &[0]].concat());
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            run(&mut long.as_slice(), &mut out, &mut err),
            EXIT_BAD_LENGTH
        );
        assert!(out.is_empty());
    }

    #[test]
    fn empty_and_partial_header_input_is_rejected() {
        for n in [0usize, 5, 15] {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let rc = run(&mut &HDR_2X2[..n], &mut out, &mut err);
            assert_eq!(rc, EXIT_BAD_LENGTH, "{n} header bytes");
            assert!(out.is_empty());
        }
    }

    #[test]
    fn other_formats_and_implausible_sizes_are_unsupported() {
        for (w, h, f) in [
            (2u32, 2u32, 2u32),
            (2, 2, 43),
            (0, 2, 1),
            (2, 0, 1),
            (60000, 60000, 1),
        ] {
            let mut hdr = Vec::new();
            for v in [w, h, f, 1] {
                hdr.extend(v.to_le_bytes());
            }
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let rc = run(&mut hdr.as_slice(), &mut out, &mut err);
            assert_eq!(rc, EXIT_UNSUPPORTED, "{w}x{h} format {f}");
            assert!(out.is_empty());
        }
    }

    #[test]
    fn a_failing_writer_is_an_io_error() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let input = frame(&HDR_2X2, &PX_2X2);
        let mut err = Vec::new();
        assert_eq!(run(&mut input.as_slice(), &mut Broken, &mut err), EXIT_IO);
    }
}
