//! Host-side check: decode two screenshots (PNG, or rawenc's raw/lz4/zstd containers) to RGBA8 and
//! compare every pixel. Prints JSON: {"w","h","identical","diff_pixels","max_channel_diff"}.
//! usage: pixcmp <a> <b>   (format is sniffed: PNG magic, else a .lz4/.zst/.raw extension)
use std::io::Read;

fn load(path: &str) -> (u32, u32, Vec<u8>) {
    let bytes = std::fs::read(path).expect("read");
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
        dec.set_transformations(png::Transformations::EXPAND);
        let mut r = dec.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).unwrap();
        buf.truncate(info.buffer_size());
        let px = match info.color_type {
            png::ColorType::Rgba => buf,
            png::ColorType::Rgb => buf.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            c => panic!("color {c:?}"),
        };
        return (info.width, info.height, px);
    }
    let w = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    let h = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let body = &bytes[16..];
    let px = if path.ends_with(".lz4") {
        lz4_flex::block::decompress_size_prepended(body).unwrap()
    } else if path.ends_with(".zst") {
        let mut v = Vec::new();
        zstd::stream::read::Decoder::new(body).unwrap().read_to_end(&mut v).unwrap();
        v
    } else {
        body.to_vec()
    };
    (w, h, px)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (wa, ha, pa) = load(&a[1]);
    let (wb, hb, pb) = load(&a[2]);
    if (wa, ha) != (wb, hb) || pa.len() != pb.len() {
        println!("{{\"identical\":false,\"reason\":\"size {wa}x{ha} vs {wb}x{hb}, {} vs {} bytes\"}}", pa.len(), pb.len());
        std::process::exit(1);
    }
    let mut diff = 0u64;
    let mut maxd = 0u8;
    for (x, y) in pa.chunks(4).zip(pb.chunks(4)) {
        if x != y {
            diff += 1;
            for i in 0..4 {
                maxd = maxd.max(x[i].abs_diff(y[i]));
            }
        }
    }
    println!("{{\"w\":{wa},\"h\":{ha},\"identical\":{},\"diff_pixels\":{diff},\"max_channel_diff\":{maxd}}}", diff == 0);
    std::process::exit(if diff == 0 { 0 } else { 1 });
}
