//! `Read`/`Write` adapters that turn an authenticated, MAC'd frame stream (`adb2_proto::auth`)
//! into the plain frame stream the request loop speaks. They share one [`Channel`].

use adb2_proto::auth::Channel;
use std::cell::RefCell;
use std::io::{Read, Write};
use std::rc::Rc;

fn inval(e: impl std::fmt::Debug) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{e:?}"))
}

/// Yields the plain bytes of every authentic frame; a forged frame is an error.
pub struct SecureReader<R> {
    inner: R,
    chan: Rc<RefCell<Channel>>,
    plain: Vec<u8>,
    at: usize,
}

/// Takes plain frames (the request loop's output) and writes each one sealed.
pub struct SecureWriter<W> {
    inner: W,
    chan: Rc<RefCell<Channel>>,
    pending: Vec<u8>,
}

/// `pre`: bytes that arrived with the handshake (its leftover); they are part of the frame stream.
pub fn split<R: Read, W: Write>(
    r: R,
    w: W,
    chan: Channel,
    pre: &[u8],
) -> std::io::Result<(SecureReader<R>, SecureWriter<W>)> {
    let chan = Rc::new(RefCell::new(chan));
    let mut rd = SecureReader {
        inner: r,
        chan: chan.clone(),
        plain: Vec::new(),
        at: 0,
    };
    if !pre.is_empty() {
        // `Channel::new` already holds the leftover; an empty feed drains it
        rd.absorb(&[])?;
    }
    Ok((
        rd,
        SecureWriter {
            inner: w,
            chan,
            pending: Vec::new(),
        },
    ))
}

impl<R> SecureReader<R> {
    fn absorb(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let plain = &mut self.plain;
        self.chan
            .borrow_mut()
            .feed(bytes, |f| {
                // re-encode as a plain frame for the request loop
                let _ = adb2_proto::agent::encode_frame(f.kind, f.id, &f.payload, plain);
            })
            .map_err(inval)
    }
}

impl<R: Read> Read for SecureReader<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let mut buf = [0u8; 16 * 1024];
        while self.at == self.plain.len() {
            self.plain.clear();
            self.at = 0;
            let n = self.inner.read(&mut buf)?;
            if n == 0 {
                return Ok(0);
            }
            self.absorb(&buf[..n])?;
        }
        let n = out.len().min(self.plain.len() - self.at);
        out[..n].copy_from_slice(&self.plain[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl<W: Write> Write for SecureWriter<W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.pending.extend_from_slice(data);
        let mut sealed = Vec::new();
        let mut at = 0;
        loop {
            let rest = &self.pending[at..];
            if rest.len() < 4 {
                break;
            }
            let len = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
            if !(5..=adb2_proto::agent::MAX_FRAME as usize).contains(&len) {
                return Err(inval("bad frame length from the request loop"));
            }
            if rest.len() < 4 + len {
                break;
            }
            let id = u32::from_le_bytes([rest[5], rest[6], rest[7], rest[8]]);
            self.chan
                .borrow_mut()
                .seal(rest[4], id, &rest[9..4 + len], &mut sealed)
                .map_err(inval)?;
            at += 4 + len;
        }
        self.pending.drain(..at);
        self.inner.write_all(&sealed)?;
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}
