//! A fake adb server that also plays the device for `screenshot` tests: a tiny file system for the
//! agent deploy, and a `screencap` whose raw output the test chooses, piped into the real encoder
//! (`adb2_agent::pngenc::run`) exactly as the device shell would. Included with `#[path]` by the
//! core and CLI tests, so it holds no tests of its own.
#![allow(dead_code)]

use adb2_agent::pngenc;
use adb2_proto::shell::{Decoder, ID_CLOSE_STDIN, ID_STDIN, encode_packet};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

pub const BIN: &[u8] = b"pretend this is an ELF";

#[derive(Default)]
pub struct Device {
    pub fs: Mutex<HashMap<String, Vec<u8>>>,
    pub log: Mutex<Vec<String>>,
    /// What `screencap` writes to stdout, and its stderr (a failing screencap writes no frame).
    pub raw: Mutex<Vec<u8>>,
    pub screencap_stderr: Mutex<Vec<u8>>,
    pub abi: Mutex<Option<String>>,
    pub uid0: Mutex<bool>,
    pub no_v2: Mutex<bool>,
    /// The shell ends the pipeline with this status whatever the encoder said (127: no such file).
    pub force_exit: Mutex<Option<u8>>,
}

fn sha_hex(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

fn read_request(s: &mut TcpStream) -> Option<String> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len).ok()?;
    let n = usize::from_str_radix(std::str::from_utf8(&len).ok()?, 16).ok()?;
    let mut b = vec![0u8; n];
    s.read_exact(&mut b).ok()?;
    String::from_utf8(b).ok()
}

fn finish_v2(s: &mut TcpStream, out: &[u8], err: &[u8], code: u8) {
    let mut w = Vec::new();
    for c in out.chunks(60_000) {
        encode_packet(1, c, &mut w);
    }
    if !err.is_empty() {
        encode_packet(2, err, &mut w);
    }
    encode_packet(3, &[code], &mut w);
    s.write_all(&w).unwrap();
}

/// A `shell,v2,raw:` service: read STDIN packets until CLOSE_STDIN, then answer.
fn serve_v2(dev: &Arc<Device>, cmd: &str, mut s: TcpStream) {
    s.write_all(b"OKAY").unwrap();
    let (mut data, mut dec, mut buf, mut closed) = (Vec::new(), Decoder::new(), [0u8; 8192], false);
    while !closed {
        let k = s.read(&mut buf).unwrap();
        if k == 0 {
            return;
        }
        dec.feed(&buf[..k], |id, d| match id {
            ID_STDIN => data.extend_from_slice(d),
            ID_CLOSE_STDIN => closed = true,
            _ => {}
        });
    }
    if let Some(rest) = cmd.strip_prefix("head -c ") {
        // head -c N > PART && chmod 755 PART && mv PART PATH || { rm -f PART; exit 1; }
        let dest = rest.split(" mv ").nth(1).unwrap().split_whitespace().nth(1);
        dev.fs
            .lock()
            .unwrap()
            .insert(dest.unwrap().to_string(), data);
        return finish_v2(&mut s, b"", b"", 0);
    }
    // screencap | PATH encode png-fast
    let path = cmd
        .strip_prefix("screencap | ")
        .and_then(|r| r.strip_suffix(" encode png-fast"))
        .unwrap_or_else(|| panic!("unexpected v2 command {cmd}"));
    let mut raw = dev.raw.lock().unwrap().clone();
    let mut err = Vec::new();
    let mut out = Vec::new();
    let mut code = if dev.fs.lock().unwrap().contains_key(path) {
        let mut e = Vec::new();
        let rc = pngenc::run(&mut raw.as_slice(), &mut out, &mut e);
        err.extend(e);
        rc as u8
    } else {
        err.extend(format!("/system/bin/sh: {path}: not found\n").into_bytes());
        127
    };
    err.splice(0..0, dev.screencap_stderr.lock().unwrap().iter().copied());
    if let Some(c) = *dev.force_exit.lock().unwrap() {
        code = c;
        out.clear();
    }
    raw.clear();
    finish_v2(&mut s, &out, &err, code);
}

fn serve_exec(dev: &Arc<Device>, cmd: &str, mut s: TcpStream) {
    s.write_all(b"OKAY").unwrap();
    if cmd == "getprop ro.product.cpu.abi" {
        let abi = dev.abi.lock().unwrap().clone();
        writeln!(s, "{}", abi.unwrap_or("arm64-v8a".into())).unwrap();
    } else if cmd.starts_with("id -un; id -u;") {
        let path = cmd
            .rsplit("sha256sum ")
            .next()
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap();
        let uid = if *dev.uid0.lock().unwrap() { 0 } else { 2000 };
        write!(s, "shell\n{uid}\ntools\n").unwrap();
        if let Some(d) = dev.fs.lock().unwrap().get(path) {
            write!(s, "{}  {path}\n755 shell\n", sha_hex(d)).unwrap();
        }
    }
    // the stale-part sweep (`find ...`) prints nothing
}

pub struct Fake {
    pub addr: SocketAddr,
    pub dev: Arc<Device>,
}

pub fn start() -> Fake {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let dev = Arc::new(Device::default());
    let d2 = dev.clone();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let (dev, mut s) = (d2.clone(), c.unwrap());
            std::thread::spawn(move || {
                while let Some(req) = read_request(&mut s) {
                    dev.log.lock().unwrap().push(req.clone());
                    if req == "host:version" {
                        s.write_all(b"OKAY00040029").unwrap();
                        return;
                    } else if req.starts_with("host:tport:") {
                        s.write_all(b"OKAY\x01\0\0\0\0\0\0\0").unwrap();
                    } else if req.ends_with(":features") {
                        let f: &[u8] = if *dev.no_v2.lock().unwrap() {
                            b"OKAY0003cmd"
                        } else {
                            b"OKAY000cshell_v2,cmd"
                        };
                        s.write_all(f).unwrap();
                        return;
                    } else if let Some(cmd) = req.strip_prefix("shell,v2,raw:") {
                        return serve_v2(&dev, cmd, s);
                    } else if let Some(cmd) = req.strip_prefix("exec:") {
                        return serve_exec(&dev, cmd, s);
                    } else {
                        panic!("unexpected service {req}");
                    }
                }
            });
        }
    });
    Fake { addr, dev }
}

/// `screencap`'s raw output for a 2x2 frame: the header words are w, h, format, dataspace
/// (`frameworks/base/cmds/screencap/screencap.cpp:246-255`, android-17.0.0_r2).
pub fn frame_2x2() -> Vec<u8> {
    let mut v = vec![2, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
    v.extend([9, 8, 7, 255, 1, 2, 3, 255, 4, 5, 6, 255, 0, 0, 0, 255]);
    v
}
