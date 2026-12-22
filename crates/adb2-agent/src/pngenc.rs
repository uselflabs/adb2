//! `adb2-agent encode png-fast`: raw `screencap` output on a reader, a PNG on a writer.
//!
//! The host runs `screencap | adb2-agent encode png-fast` because stock's `screencap -p` spends
//! ~90% of its time in Skia's quality-100 PNG encode (`docs/research/screen-ui.md` section 2 B).
//! A pipe hides `screencap`'s own failure, so this encoder is the check: it writes nothing unless
//! the input is exactly one complete frame of a format it has been verified to reproduce.

use std::io::{Read, Write};

pub use adb2_png::*;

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
