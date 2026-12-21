//! Authenticated sessions for the resident agent's `localabstract:` socket. Sans-IO.
//! Wire format and threat model: `docs/agent-protocol.md`, "Resident agent".
//!
//! ```text
//! server -> "A2AL" u16 1 nonce_s[16]                         (greeting, 22 bytes)
//! client -> nonce_c[16] HMAC(secret, "adb2-c" nonce_s nonce_c)   (48 bytes)
//! server -> u16 n  hello[n]  HMAC(secret, "adb2-s" nonce_s nonce_c hello)
//! then   -> frame ‖ HMAC(k_dir, u64 counter ‖ frame) for every frame, both ways
//! ```
//! `k_c2s`/`k_s2c` are `HMAC(secret, "adb2-k1"/"adb2-k2" nonce_s nonce_c)`: one key per direction
//! (a bounced frame never verifies) and an implicit per-direction counter (replay, reorder and
//! drop all fail the tag). Integrity only: nothing is encrypted. Randomness is the caller's.

use crate::agent::{Frame, FrameError, MAX_FRAME, encode_frame};
use sha2::{Digest, Sha256};

pub const AUTH_VERSION: u16 = 1;
pub const GREETING_MAGIC: [u8; 4] = *b"A2AL";
pub const GREETING_LEN: usize = 22;
pub const CLIENT_HELLO_LEN: usize = 48;
pub const TAG_LEN: usize = 32;
/// Largest hello a client accepts: bounds what an unauthenticated peer can make it buffer.
const MAX_HELLO: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    /// The greeting did not start with [`GREETING_MAGIC`]; the first bytes seen.
    BadMagic(Vec<u8>),
    BadVersion(u16),
    /// A proof did not verify (wrong secret, forged or replayed hello).
    BadProof,
    /// The server hello is oversized or does not parse.
    BadHello,
    /// A frame's tag did not verify (forged, replayed, reordered, dropped, reflected).
    BadMac,
    /// [`Client::seal_early`]: not before the greeting, and only for ops that leak nothing.
    NotAllowedEarly,
    Frame(FrameError),
}

impl From<FrameError> for AuthError {
    fn from(e: FrameError) -> Self {
        AuthError::Frame(e)
    }
}

/// HMAC-SHA256 (RFC 2104) over the concatenation of `parts`.
pub fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(k.map(|b| b ^ 0x36));
    for p in parts {
        inner.update(p);
    }
    let mut outer = Sha256::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// What the agent claims about itself; covered by its proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerHello {
    pub version: u16,
    /// SHA-256 of the running executable (`/proc/self/exe`).
    pub sha256: [u8; 32],
    pub boot_id: String,
    pub abi: String,
}

impl ServerHello {
    fn encode(&self) -> Vec<u8> {
        let mut v = self.version.to_le_bytes().to_vec();
        v.extend_from_slice(&self.sha256);
        for s in [&self.boot_id, &self.abi] {
            let b = s.as_bytes();
            v.push(b.len().min(255) as u8);
            v.extend_from_slice(&b[..b.len().min(255)]);
        }
        v
    }

    fn decode(b: &[u8]) -> Option<Self> {
        let version = u16::from_le_bytes(b.get(..2)?.try_into().ok()?);
        let sha256 = b.get(2..34)?.try_into().ok()?;
        let mut at = 34;
        let mut strs = Vec::new();
        for _ in 0..2 {
            let n = *b.get(at)? as usize;
            strs.push(String::from_utf8(b.get(at + 1..at + 1 + n)?.to_vec()).ok()?);
            at += 1 + n;
        }
        if at != b.len() {
            return None;
        }
        let abi = strs.pop()?;
        let boot_id = strs.pop()?;
        Some(ServerHello {
            version,
            sha256,
            boot_id,
            abi,
        })
    }
}

/// A finished handshake: the MAC'd frame channel, and bytes that followed the last handshake
/// message in the same read (already part of the frame stream).
#[derive(Debug)]
pub struct Established {
    pub channel: Channel,
    pub leftover: Vec<u8>,
}

/// One side of an authenticated frame stream.
pub struct Channel {
    send_key: [u8; 32],
    recv_key: [u8; 32],
    send_ctr: u64,
    recv_ctr: u64,
    buf: Vec<u8>,
    poisoned: bool,
}

impl std::fmt::Debug for Channel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Channel(..)") // never print key material
    }
}

impl Channel {
    fn new(send_key: [u8; 32], recv_key: [u8; 32], send_ctr: u64, leftover: &[u8]) -> Self {
        Channel {
            send_key,
            recv_key,
            send_ctr,
            recv_ctr: 0,
            buf: leftover.to_vec(),
            poisoned: false,
        }
    }

    /// Append `frame ‖ tag` for one frame (same layout as [`encode_frame`]).
    pub fn seal(
        &mut self,
        kind: u8,
        id: u32,
        payload: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<(), FrameError> {
        let start = out.len();
        encode_frame(kind, id, payload, out)?;
        let tag = hmac_sha256(
            &self.send_key,
            &[&self.send_ctr.to_le_bytes(), &out[start..]],
        );
        self.send_ctr += 1;
        out.extend_from_slice(&tag);
        Ok(())
    }

    /// Call `f` for every whole, authentic frame in the bytes seen so far. After an error the
    /// channel is dead: end the session.
    pub fn feed(&mut self, input: &[u8], mut f: impl FnMut(Frame)) -> Result<(), AuthError> {
        if self.poisoned {
            return Err(AuthError::BadMac);
        }
        self.buf.extend_from_slice(input);
        let mut at = 0;
        let r = loop {
            let rest = &self.buf[at..];
            if rest.len() < 4 {
                break Ok(());
            }
            let len = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
            if !(5..=MAX_FRAME).contains(&len) {
                break Err(AuthError::Frame(FrameError::BadLength(len)));
            }
            let total = 4 + len as usize;
            if rest.len() < total + TAG_LEN {
                break Ok(());
            }
            let want = hmac_sha256(
                &self.recv_key,
                &[&self.recv_ctr.to_le_bytes(), &rest[..total]],
            );
            if !ct_eq(&want, &rest[total..total + TAG_LEN]) {
                break Err(AuthError::BadMac);
            }
            self.recv_ctr += 1;
            f(Frame {
                kind: rest[4],
                id: u32::from_le_bytes([rest[5], rest[6], rest[7], rest[8]]),
                payload: rest[9..total].to_vec(),
            });
            at += total + TAG_LEN;
        };
        self.buf.drain(..at);
        if r.is_err() {
            self.poisoned = true;
            self.buf.clear();
        }
        r
    }
}

fn keys(secret: &[u8; 32], ns: &[u8; 16], nc: &[u8; 16]) -> ([u8; 32], [u8; 32]) {
    (
        hmac_sha256(secret, &[b"adb2-k1", ns, nc]),
        hmac_sha256(secret, &[b"adb2-k2", ns, nc]),
    )
}

/// Agent side.
pub struct Server {
    secret: [u8; 32],
    ns: [u8; 16],
    hello: Vec<u8>,
    buf: Vec<u8>,
}

impl Server {
    pub fn new(secret: [u8; 32], nonce_s: [u8; 16], hello: &ServerHello) -> Self {
        Server {
            secret,
            ns: nonce_s,
            hello: hello.encode(),
            buf: Vec::new(),
        }
    }

    pub fn greeting(&self) -> [u8; GREETING_LEN] {
        let mut g = [0u8; GREETING_LEN];
        g[..4].copy_from_slice(&GREETING_MAGIC);
        g[4..6].copy_from_slice(&AUTH_VERSION.to_le_bytes());
        g[6..].copy_from_slice(&self.ns);
        g
    }

    /// Feed what the peer sent. On the client's proof: verify it, append the reply to `out` and
    /// return the channel. A bad proof appends nothing.
    pub fn feed(
        &mut self,
        input: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<Option<Established>, AuthError> {
        self.buf.extend_from_slice(input);
        if self.buf.len() < CLIENT_HELLO_LEN {
            return Ok(None);
        }
        let nc: [u8; 16] = self.buf[..16].try_into().expect("16 bytes");
        let want = hmac_sha256(&self.secret, &[b"adb2-c", &self.ns, &nc]);
        if !ct_eq(&want, &self.buf[16..CLIENT_HELLO_LEN]) {
            return Err(AuthError::BadProof);
        }
        out.extend_from_slice(&(self.hello.len() as u16).to_le_bytes());
        out.extend_from_slice(&self.hello);
        out.extend_from_slice(&hmac_sha256(
            &self.secret,
            &[b"adb2-s", &self.ns, &nc, &self.hello],
        ));
        let (k1, k2) = keys(&self.secret, &self.ns, &nc);
        let leftover = self.buf.split_off(CLIENT_HELLO_LEN);
        Ok(Some(Established {
            channel: Channel::new(k2, k1, 0, &leftover),
            leftover,
        }))
    }
}

enum CState {
    Greeting,
    Proof { ns: [u8; 16] },
}

/// Host side. Until the server's proof verified there is no [`Channel`], so no request can be
/// sealed: a squatter reads nothing the client sends after the handshake.
pub struct Client {
    secret: [u8; 32],
    nc: [u8; 16],
    state: CState,
    buf: Vec<u8>,
    /// Frames sealed before the server's proof (see [`Client::seal_early`]).
    early: u64,
}

impl Client {
    pub fn new(secret: [u8; 32], nonce_c: [u8; 16]) -> Self {
        Client {
            secret,
            nc: nonce_c,
            state: CState::Greeting,
            buf: Vec::new(),
            early: 0,
        }
    }

    /// Append a request to go out in the same write as the client hello, before the server has
    /// proved itself (one round trip less). Only ops whose content is not sensitive are allowed
    /// (ECHO, GETPROP, GETPROP_MANY): a squatter on the name reads this frame. EXEC, file ops and
    /// SHUTDOWN need the proof first, which only [`Established::channel`] can seal.
    pub fn seal_early(
        &mut self,
        kind: u8,
        id: u32,
        payload: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<(), AuthError> {
        use crate::agent::{OP_ECHO, OP_GETPROP, OP_GETPROP_MANY};
        let CState::Proof { ns } = self.state else {
            return Err(AuthError::NotAllowedEarly);
        };
        if ![OP_ECHO, OP_GETPROP, OP_GETPROP_MANY].contains(&kind) {
            return Err(AuthError::NotAllowedEarly);
        }
        let (k1, _) = keys(&self.secret, &ns, &self.nc);
        let start = out.len();
        encode_frame(kind, id, payload, out)?;
        let tag = hmac_sha256(&k1, &[&self.early.to_le_bytes(), &out[start..]]);
        self.early += 1;
        out.extend_from_slice(&tag);
        Ok(())
    }

    /// Feed what the server sent. After the greeting, the answer to send is appended to `out`.
    /// After the server's proof: its (now authentic) hello and the channel.
    pub fn feed(
        &mut self,
        input: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<Option<(ServerHello, Established)>, AuthError> {
        self.buf.extend_from_slice(input);
        if let CState::Greeting = self.state {
            let n = self.buf.len().min(4);
            if self.buf[..n] != GREETING_MAGIC[..n] {
                return Err(AuthError::BadMagic(
                    self.buf[..self.buf.len().min(64)].to_vec(),
                ));
            }
            if self.buf.len() < GREETING_LEN {
                return Ok(None);
            }
            let v = u16::from_le_bytes([self.buf[4], self.buf[5]]);
            if v != AUTH_VERSION {
                return Err(AuthError::BadVersion(v));
            }
            let ns: [u8; 16] = self.buf[6..GREETING_LEN].try_into().expect("16 bytes");
            self.buf.drain(..GREETING_LEN);
            out.extend_from_slice(&self.nc);
            out.extend_from_slice(&hmac_sha256(&self.secret, &[b"adb2-c", &ns, &self.nc]));
            self.state = CState::Proof { ns };
        }
        let CState::Proof { ns } = self.state else {
            unreachable!("set above")
        };
        if self.buf.len() < 2 {
            return Ok(None);
        }
        let n = u16::from_le_bytes([self.buf[0], self.buf[1]]) as usize;
        if n > MAX_HELLO {
            return Err(AuthError::BadHello);
        }
        if self.buf.len() < 2 + n + TAG_LEN {
            return Ok(None);
        }
        let hello = &self.buf[2..2 + n];
        let want = hmac_sha256(&self.secret, &[b"adb2-s", &ns, &self.nc, hello]);
        if !ct_eq(&want, &self.buf[2 + n..2 + n + TAG_LEN]) {
            return Err(AuthError::BadProof);
        }
        // authentic: a hello that does not parse is a broken agent, not an attacker
        let h = ServerHello::decode(hello).ok_or(AuthError::BadHello)?;
        let leftover = self.buf.split_off(2 + n + TAG_LEN);
        let (k1, k2) = keys(&self.secret, &ns, &self.nc);
        Ok(Some((
            h,
            Established {
                channel: Channel::new(k1, k2, self.early, &leftover),
                leftover,
            },
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }
    fn arr<const N: usize>(s: &str) -> [u8; N] {
        unhex(s).try_into().unwrap()
    }

    // All literals below come from python3 `hmac`/`hashlib`/`struct` (scratch script
    // bench/probes/resident-agent/vectors.py), not from this module's encoder.
    const SECRET: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    const NS: &str = "a0a1a2a3a4a5a6a7a8a9aaabacadaeaf";
    const NC: &str = "b0b1b2b3b4b5b6b7b8b9babbbcbdbebf";
    const GREETING: &str = "4132414c0100a0a1a2a3a4a5a6a7a8a9aaabacadaeaf";
    const CLIENT: &str = "b0b1b2b3b4b5b6b7b8b9babbbcbdbebf3b64222a1d382dea14b067d1a33adfc1149b79ca3ddff15da432f09e0b9d008e";
    const SERVER: &str = "5c000200cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc24303132333435363738396162636465663031323334353637383961626364656630313233147838365f36342d6c696e75782d616e64726f69643e922f67520b4d74fd9ca0a3a1ef67bbb22a3fa7d398e92a221a4f2985376d64";
    const REQ0: &str = "100000000207000000726f2e6275696c642e6964ed351ddc7ae47e762b8723e439fc7f66d96a5538c405e59fdf426cbfe57a51b8";
    const RESP0: &str =
        "0700000000070000006f6b253927b5c126ad3383138361fe63df048c8206ce771d6ee34670b54ec7d2ef7f";
    const RESP1: &str =
        "0800000000080000006f6b32c92d14d71b71634e4772733eb7bd414080fce8bcfe05aeaf2f2d332b295a8015";

    fn hello() -> ServerHello {
        ServerHello {
            version: 2,
            sha256: [0xcc; 32],
            boot_id: "0123456789abcdef0123456789abcdef0123".into(),
            abi: "x86_64-linux-android".into(),
        }
    }

    #[test]
    fn hmac_matches_rfc_4231_cases_1_and_2() {
        assert_eq!(
            hmac_sha256(&[0x0b; 20], &[b"Hi There"]).to_vec(),
            unhex("b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7")
        );
        assert_eq!(
            hmac_sha256(b"Jefe", &[b"what do ya ", b"want for nothing?"]).to_vec(),
            unhex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843")
        );
    }

    #[test]
    fn server_greeting_is_magic_version_and_nonce() {
        let s = Server::new(arr(SECRET), arr(NS), &hello());
        assert_eq!(s.greeting().to_vec(), unhex(GREETING));
    }

    #[test]
    fn client_answers_the_greeting_with_its_nonce_and_proof() {
        let mut c = Client::new(arr(SECRET), arr(NC));
        let mut out = Vec::new();
        assert!(c.feed(&unhex(GREETING), &mut out).unwrap().is_none());
        assert_eq!(out, unhex(CLIENT));
    }

    #[test]
    fn server_accepts_the_client_proof_and_replies_with_hello_and_its_proof() {
        let mut s = Server::new(arr(SECRET), arr(NS), &hello());
        let mut out = Vec::new();
        let est = s
            .feed(&unhex(CLIENT), &mut out)
            .unwrap()
            .expect("established");
        assert_eq!(out, unhex(SERVER));
        assert!(est.leftover.is_empty());
    }

    #[test]
    fn client_verifies_the_server_proof_and_yields_hello() {
        let mut c = Client::new(arr(SECRET), arr(NC));
        let mut out = Vec::new();
        c.feed(&unhex(GREETING), &mut out).unwrap();
        let (h, est) = c
            .feed(&unhex(SERVER), &mut out)
            .unwrap()
            .expect("established");
        assert_eq!(h, hello());
        assert!(est.leftover.is_empty());
    }

    #[test]
    fn frames_are_macd_with_the_independent_vectors() {
        // client side seals REQ0, server side opens it, and the server's replies open on the client
        let mut c = Client::new(arr(SECRET), arr(NC));
        let mut out = Vec::new();
        c.feed(&unhex(GREETING), &mut out).unwrap();
        let (_, est) = c.feed(&unhex(SERVER), &mut out).unwrap().unwrap();
        let mut cc = est.channel;
        let mut sealed = Vec::new();
        cc.seal(OP_GETPROP, 7, b"ro.build.id", &mut sealed).unwrap();
        assert_eq!(sealed, unhex(REQ0));

        let mut got = Vec::new();
        cc.feed(&unhex(RESP0), |f| got.push(f)).unwrap();
        cc.feed(&unhex(RESP1), |f| got.push(f)).unwrap();
        assert_eq!(
            got,
            vec![
                Frame {
                    kind: 0,
                    id: 7,
                    payload: b"ok".to_vec()
                },
                Frame {
                    kind: 0,
                    id: 8,
                    payload: b"ok2".to_vec()
                },
            ]
        );
    }

    fn pair() -> (Channel, Channel) {
        let mut s = Server::new(arr(SECRET), arr(NS), &hello());
        let mut c = Client::new(arr(SECRET), arr(NC));
        let (mut a, mut b) = (Vec::new(), Vec::new());
        s.feed(&unhex(CLIENT), &mut a).unwrap();
        c.feed(&unhex(GREETING), &mut b).unwrap();
        let (_, est) = c.feed(&a, &mut b).unwrap().unwrap();
        let cc = est.channel;
        let sc = s_est(&mut Server::new(arr(SECRET), arr(NS), &hello()));
        (cc, sc)
    }
    fn s_est(s: &mut Server) -> Channel {
        let mut out = Vec::new();
        s.feed(&unhex(CLIENT), &mut out).unwrap().unwrap().channel
    }

    #[test]
    fn server_channel_opens_what_the_client_sealed_and_chunking_does_not_matter() {
        let (mut cc, mut sc) = pair();
        let mut wire = Vec::new();
        cc.seal(OP_ECHO, 1, b"hi", &mut wire).unwrap();
        cc.seal(OP_ECHO, 2, b"there", &mut wire).unwrap();
        let mut got = Vec::new();
        for b in &wire {
            sc.feed(std::slice::from_ref(b), |f| got.push(f.id))
                .unwrap();
        }
        assert_eq!(got, vec![1, 2]);
    }

    #[test]
    fn a_wrong_secret_fails_the_client_proof() {
        let mut s = Server::new([9; 32], arr(NS), &hello());
        let mut out = Vec::new();
        assert_eq!(
            s.feed(&unhex(CLIENT), &mut out).unwrap_err(),
            AuthError::BadProof
        );
        assert!(out.is_empty(), "nothing is answered to a bad proof");
    }

    #[test]
    fn two_hosts_with_different_secrets_refuse_each_other() {
        // client holds SECRET, the server (another host's agent) holds another one
        let mut s = Server::new([7; 32], arr(NS), &hello());
        let mut c = Client::new(arr(SECRET), arr(NC));
        let mut out = Vec::new();
        c.feed(&s.greeting(), &mut out).unwrap();
        assert_eq!(
            s.feed(&out, &mut Vec::new()).unwrap_err(),
            AuthError::BadProof
        );
    }

    #[test]
    fn a_squatter_without_the_secret_cannot_make_a_client_accept_it() {
        let mut c = Client::new(arr(SECRET), arr(NC));
        let mut out = Vec::new();
        c.feed(&unhex(GREETING), &mut out).unwrap();
        // a squatter that guesses: the right layout with a zero proof
        let mut fake = unhex(SERVER);
        let n = fake.len();
        fake[n - 32..].fill(0);
        assert_eq!(c.feed(&fake, &mut out).unwrap_err(), AuthError::BadProof);
    }

    #[test]
    fn a_squatter_cannot_change_the_claimed_hello_under_a_valid_proof() {
        let mut c = Client::new(arr(SECRET), arr(NC));
        let mut out = Vec::new();
        c.feed(&unhex(GREETING), &mut out).unwrap();
        let mut forged = unhex(SERVER);
        forged[4] ^= 1; // a bit of the claimed executable hash
        assert_eq!(c.feed(&forged, &mut out).unwrap_err(), AuthError::BadProof);
    }

    #[test]
    fn a_replayed_client_hello_fails_against_a_fresh_server_nonce() {
        let mut s = Server::new(arr(SECRET), [0x55; 16], &hello());
        assert_eq!(
            s.feed(&unhex(CLIENT), &mut Vec::new()).unwrap_err(),
            AuthError::BadProof
        );
    }

    #[test]
    fn a_replayed_frame_is_rejected() {
        let (_, mut sc) = pair();
        sc.feed(&unhex(REQ0), |_| {}).unwrap();
        assert_eq!(
            sc.feed(&unhex(REQ0), |_| {}).unwrap_err(),
            AuthError::BadMac
        );
    }

    #[test]
    fn reordered_or_dropped_frames_are_rejected() {
        let (mut cc, mut sc) = pair();
        let (mut a, mut b) = (Vec::new(), Vec::new());
        cc.seal(OP_ECHO, 1, b"a", &mut a).unwrap();
        cc.seal(OP_ECHO, 2, b"b", &mut b).unwrap();
        // the second frame first (the first was dropped or delayed)
        assert_eq!(sc.feed(&b, |_| {}).unwrap_err(), AuthError::BadMac);
    }

    #[test]
    fn a_flipped_payload_bit_or_tag_bit_is_rejected() {
        for at in [9, 12, REQ0.len() / 2 - 1] {
            let (_, mut sc) = pair();
            let mut w = unhex(REQ0);
            w[at] ^= 0x01;
            assert_eq!(
                sc.feed(&w, |_| {}).unwrap_err(),
                AuthError::BadMac,
                "byte {at}"
            );
        }
    }

    #[test]
    fn a_frame_from_the_other_direction_is_rejected_reflection() {
        // the client's own request bounced back at the client must not verify
        let (mut cc, _) = pair();
        assert_eq!(
            cc.feed(&unhex(REQ0), |_| {}).unwrap_err(),
            AuthError::BadMac
        );
    }

    #[test]
    fn a_truncated_frame_yields_nothing_until_the_rest_arrives() {
        let (_, mut sc) = pair();
        let w = unhex(REQ0);
        let mut n = 0;
        sc.feed(&w[..w.len() - 1], |_| n += 1).unwrap();
        assert_eq!(n, 0);
        sc.feed(&w[w.len() - 1..], |_| n += 1).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn an_out_of_range_length_is_refused_before_buffering_it() {
        let (_, mut sc) = pair();
        assert_eq!(
            sc.feed(&[0xff, 0xff, 0xff, 0x7f], |_| {}).unwrap_err(),
            AuthError::Frame(FrameError::BadLength(0x7fff_ffff))
        );
    }

    #[test]
    fn handshake_input_with_the_wrong_magic_or_version_is_refused() {
        let mut c = Client::new(arr(SECRET), arr(NC));
        let mut g = unhex(GREETING);
        g[0] = b'X';
        assert!(matches!(
            c.feed(&g, &mut Vec::new()),
            Err(AuthError::BadMagic(_))
        ));
        let mut c = Client::new(arr(SECRET), arr(NC));
        let mut g = unhex(GREETING);
        g[4] = 9;
        assert_eq!(
            c.feed(&g, &mut Vec::new()).unwrap_err(),
            AuthError::BadVersion(9)
        );
    }

    #[test]
    fn a_server_hello_longer_than_the_cap_is_refused() {
        let mut c = Client::new(arr(SECRET), arr(NC));
        c.feed(&unhex(GREETING), &mut Vec::new()).unwrap();
        assert_eq!(
            c.feed(&[0xff, 0xff], &mut Vec::new()).unwrap_err(),
            AuthError::BadHello
        );
    }

    #[test]
    fn bytes_after_the_server_proof_are_returned_as_leftover() {
        let mut c = Client::new(arr(SECRET), arr(NC));
        let mut out = Vec::new();
        c.feed(&unhex(GREETING), &mut out).unwrap();
        let mut w = unhex(SERVER);
        w.extend_from_slice(&unhex(RESP0));
        let (_, est) = c.feed(&w, &mut out).unwrap().unwrap();
        assert_eq!(est.leftover, unhex(RESP0));
    }

    // python3: f = len|kind 0x01|id 9|"x"; f + HMAC(k1, u64le(1) + f)  (k1 from the vectors above)
    const ECHO_CTR1: &str =
        "06000000010900000078cad516550c48c20099fef7c21de08d6810f89e5c26baa16f6712a7ce1d675a5f";

    #[test]
    fn a_getprop_can_ride_with_the_client_hello_and_the_counter_carries_on() {
        let mut c = Client::new(arr(SECRET), arr(NC));
        let mut out = Vec::new();
        c.feed(&unhex(GREETING), &mut out).unwrap();
        // same bytes as the first sealed request in `frames_are_macd_with_the_independent_vectors`
        c.seal_early(OP_GETPROP, 7, b"ro.build.id", &mut out)
            .unwrap();
        assert_eq!(out, [unhex(CLIENT), unhex(REQ0)].concat());
        let (_, est) = c.feed(&unhex(SERVER), &mut Vec::new()).unwrap().unwrap();
        let mut cc = est.channel;
        let mut next = Vec::new();
        cc.seal(OP_ECHO, 9, b"x", &mut next).unwrap();
        assert_eq!(
            next,
            unhex(ECHO_CTR1),
            "counter 1: the early frame was counter 0"
        );
    }

    #[test]
    fn only_requests_that_leak_nothing_may_be_sent_before_the_server_proof() {
        let mut c = Client::new(arr(SECRET), arr(NC));
        let mut out = Vec::new();
        // before the greeting there is no key
        assert_eq!(
            c.seal_early(OP_GETPROP, 1, b"a", &mut out).unwrap_err(),
            AuthError::NotAllowedEarly
        );
        c.feed(&unhex(GREETING), &mut out).unwrap();
        for op in [OP_EXEC, OP_READ_FILE, OP_STAT, OP_SHUTDOWN, 0x7f] {
            assert_eq!(
                c.seal_early(op, 1, b"a", &mut out).unwrap_err(),
                AuthError::NotAllowedEarly,
                "op {op:#x}"
            );
        }
        assert_eq!(out.len(), CLIENT_HELLO_LEN, "nothing was appended");
        for op in [OP_ECHO, OP_GETPROP, OP_GETPROP_MANY] {
            c.seal_early(op, 1, b"a", &mut out).unwrap();
        }
    }
}
