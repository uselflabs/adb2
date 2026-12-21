//! Probe (bench/probes/screen-ui): read `screencap` raw output (16-byte header w,h,format,dataspace
//! then w*h*4 RGBA rows, see frameworks/base/cmds/screencap/screencap.cpp saveImage) from stdin or
//! capture it by running `screencap`, encode it with one codec, write the result to stdout, and
//! print stage timings to stderr.
//!
//! usage: rawenc <png-fast|png-default|lz4|zstd1|zstd3|raw> [--self-capture] [--in lz4|zstd]
//! `--in` decodes a container written by this tool first (host side: device lz4 -> host PNG).
//! `--loop` (#74 resident probe): read raw frames from stdin back to back until EOF and write each
//! encoded frame as a u32 little-endian length plus the bytes, flushed per frame.
use std::io::{Read, Write};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--loop") {
        return encode_loop();
    }
    let codec = args.get(1).map(String::as_str).unwrap_or("png-fast").to_string();
    let self_capture = args.iter().any(|a| a == "--self-capture");
    let t0 = Instant::now();
    let mut buf = Vec::with_capacity(16 << 20);
    if self_capture {
        let out = std::process::Command::new("/system/bin/screencap")
            .output()
            .expect("run screencap");
        buf = out.stdout;
    } else {
        std::io::stdin().read_to_end(&mut buf).expect("read stdin");
    }
    let t_cap = t0.elapsed();
    if let Some(i) = args.iter().position(|a| a == "--in") {
        let px = match args[i + 1].as_str() {
            "lz4" => lz4_flex::block::decompress_size_prepended(&buf[16..]).expect("lz4"),
            "zstd" => zstd::bulk::decompress(&buf[16..], 64 << 20).expect("zstd"),
            o => panic!("--in {o}"),
        };
        buf.truncate(16);
        buf.extend(px);
    }
    assert!(buf.len() >= 16, "short input");
    let w = u32::from_le_bytes(buf[0..4].try_into().unwrap());
    let h = u32::from_le_bytes(buf[4..8].try_into().unwrap());
    let fmt = u32::from_le_bytes(buf[8..12].try_into().unwrap());
    // PIXEL_FORMAT_RGBA_8888 = 1, RGBX_8888 = 2 (ui/PixelFormat.h); both 4 bytes per pixel.
    assert!(fmt == 1 || fmt == 2, "unsupported pixel format {fmt}");
    assert_eq!(buf.len() - 16, (w * h * 4) as usize, "size mismatch");
    let t1 = Instant::now();
    // --half: 2x2 box downscale on device (agent-facing `--max-width`), before encoding.
    let (w, h) = if args.iter().any(|a| a == "--half") {
        let (nw, nh) = (w / 2, h / 2);
        let src = &buf[16..];
        let mut dst = Vec::with_capacity((nw * nh * 4) as usize);
        for y in 0..nh as usize {
            let r0 = &src[(2 * y) * w as usize * 4..];
            let r1 = &src[(2 * y + 1) * w as usize * 4..];
            for x in 0..nw as usize {
                for c in 0..4 {
                    let s = r0[8 * x + c] as u32 + r0[8 * x + 4 + c] as u32
                        + r1[8 * x + c] as u32 + r1[8 * x + 4 + c] as u32;
                    dst.push(((s + 2) / 4) as u8);
                }
            }
        }
        buf.truncate(16);
        buf[0..4].copy_from_slice(&nw.to_le_bytes());
        buf[4..8].copy_from_slice(&nh.to_le_bytes());
        buf.extend(dst);
        (nw, nh)
    } else {
        (w, h)
    };
    let px = &buf[16..];
    let out: Vec<u8> = match codec.as_str() {
        "raw" => buf.clone(),
        "png-fast" | "png-default" => {
            let mut v = Vec::with_capacity(4 << 20);
            {
                let mut e = png::Encoder::new(&mut v, w, h);
                e.set_color(png::ColorType::Rgba);
                e.set_depth(png::BitDepth::Eight);
                if codec == "png-fast" {
                    e.set_compression(png::Compression::Fast);
                    e.set_filter(png::FilterType::Up);
                    e.set_adaptive_filter(png::AdaptiveFilterType::NonAdaptive);
                }
                let mut wr = e.write_header().unwrap();
                wr.write_image_data(px).unwrap();
            }
            v
        }
        "lz4" => {
            let mut v = buf[..16].to_vec();
            v.extend(lz4_flex::block::compress_prepend_size(px));
            v
        }
        "zstd1" | "zstd3" => {
            let lvl = if codec == "zstd1" { 1 } else { 3 };
            let mut v = buf[..16].to_vec();
            v.extend(zstd::bulk::compress(px, lvl).unwrap());
            v
        }
        other => panic!("unknown codec {other}"),
    };
    let t_enc = t1.elapsed();
    let t2 = Instant::now();
    std::io::stdout().write_all(&out).unwrap();
    std::io::stdout().flush().unwrap();
    eprintln!(
        "codec={codec} w={w} h={h} in={} out={} capture_ms={:.1} encode_ms={:.1} write_ms={:.1}",
        buf.len(),
        out.len(),
        t_cap.as_secs_f64() * 1e3,
        t_enc.as_secs_f64() * 1e3,
        t2.elapsed().as_secs_f64() * 1e3
    );
}

fn encode_loop() {
    let mut stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    let mut hdr = [0u8; 16];
    let mut px = Vec::new();
    while stdin.read_exact(&mut hdr).is_ok() {
        let w = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
        let h = u32::from_le_bytes(hdr[4..8].try_into().unwrap());
        px.resize((w * h * 4) as usize, 0);
        stdin.read_exact(&mut px).expect("short frame");
        let t = Instant::now();
        let mut v = Vec::with_capacity(4 << 20);
        {
            let mut e = png::Encoder::new(&mut v, w, h);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            e.set_compression(png::Compression::Fast);
            e.set_filter(png::FilterType::Up);
            e.set_adaptive_filter(png::AdaptiveFilterType::NonAdaptive);
            e.write_header().unwrap().write_image_data(&px).unwrap();
        }
        stdout.write_all(&(v.len() as u32).to_le_bytes()).unwrap();
        stdout.write_all(&v).unwrap();
        stdout.flush().unwrap();
        eprintln!("loop w={w} h={h} out={} encode_ms={:.1}", v.len(), t.elapsed().as_secs_f64() * 1e3);
    }
}
