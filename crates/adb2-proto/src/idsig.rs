//! APK Signature Scheme v4 (`.idsig`): header parsing and the fs-verity style hash tree.
//!
//! Layout (little-endian, `client/incremental_utils.cpp:140-159`, android-17.0.0_r2): `version`
//! i32, `hashingInfo` (i32 length + bytes), `signingInfo` (same), tree size i32, tree.
//! `hashingInfo` is algorithm i32, log2 block size u8, then salt and root hash, each i32 length +
//! bytes. The root is over SHA-256 of each 4 KiB block (salt first, last block zero-padded), then
//! over those digests in blocks, until one digest is left: the root.
//!
//! The stored tree is those digest levels, each zero-padded to whole blocks, the level under the
//! root first and the digests of the data last: the root is the digest of the tree's first page
//! (`core/java/android/os/incremental/V4Signature.java:55`, frameworks/base), and stock takes the
//! data's digests from the last pages (`client/incremental_server.cpp:361-394`), both
//! android-17.0.0_r2. Data of one block has no tree. Nothing here says who signed: the device
//! checks that.

use sha2::{Digest, Sha256};

/// Block size of the tree; the only one accepted.
pub const BLOCK: usize = 4096;

/// Stock's limit for everything before the tree size (`client/incremental_utils.h:37`,
/// `client/incremental.cpp:142`, android-17.0.0_r2).
pub const MAX_SIGNATURE: usize = 8096;

#[derive(Debug, PartialEq, Eq)]
pub enum IdsigError {
    Truncated,
    /// A length above [`MAX_SIGNATURE`], which includes negative ones read as unsigned.
    TooLong,
    Unsupported(&'static str),
}

#[derive(Debug)]
pub struct Header<'a> {
    pub salt: &'a [u8],
    pub root: [u8; 32],
    pub tree_size: u32,
    /// Offset of the tree: the file is this long plus `tree_size`.
    pub header_len: usize,
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], IdsigError> {
        let end = self.at.checked_add(n).ok_or(IdsigError::TooLong)?;
        let s = self.b.get(self.at..end).ok_or(IdsigError::Truncated)?;
        self.at = end;
        Ok(s)
    }

    fn i32(&mut self) -> Result<i32, IdsigError> {
        let s = self.take(4)?;
        Ok(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn field(&mut self) -> Result<&'a [u8], IdsigError> {
        let n = usize::try_from(self.i32()?).map_err(|_| IdsigError::TooLong)?;
        if n > MAX_SIGNATURE {
            return Err(IdsigError::TooLong);
        }
        self.take(n)
    }
}

/// Accepts version 2, SHA-256, 4 KiB blocks, a 32-byte root and any salt. `b` may be a prefix of
/// the file, as long as it reaches the tree size.
pub fn parse_header(b: &[u8]) -> Result<Header<'_>, IdsigError> {
    let mut r = Reader { b, at: 0 };
    if r.i32()? != 2 {
        return Err(IdsigError::Unsupported("version"));
    }
    let hashing = r.field()?;
    r.field()?; // signingInfo
    if r.at > MAX_SIGNATURE {
        return Err(IdsigError::TooLong);
    }
    let tree_size = u32::try_from(r.i32()?).map_err(|_| IdsigError::Unsupported("tree size"))?;

    let mut h = Reader { b: hashing, at: 0 };
    if h.i32()? != 1 {
        return Err(IdsigError::Unsupported("hash algorithm"));
    }
    if 1usize.checked_shl(h.take(1)?[0].into()) != Some(BLOCK) {
        return Err(IdsigError::Unsupported("block size"));
    }
    let salt = h.field()?;
    let root = h
        .field()?
        .try_into()
        .map_err(|_| IdsigError::Unsupported("root hash length"))?;
    if h.at != hashing.len() {
        return Err(IdsigError::Unsupported("hashingInfo length"));
    }
    Ok(Header {
        salt,
        root,
        tree_size,
        header_len: r.at,
    })
}

/// Size of the tree `len` bytes of APK need (`client/incremental_utils.cpp:46-66`,
/// android-17.0.0_r2). Stock refuses a signature that states another one.
pub fn tree_size_for_file(len: u64) -> u64 {
    let mut n = len.div_ceil(BLOCK as u64);
    let mut blocks = 0;
    while n > 1 {
        n = n.div_ceil((BLOCK / 32) as u64);
        blocks += n;
    }
    blocks.saturating_mul(BLOCK as u64)
}

fn hash_block(salted: &Sha256, block: &[u8]) -> [u8; 32] {
    const ZEROS: [u8; BLOCK] = [0; BLOCK];
    let mut h = salted.clone();
    h.update(block);
    h.update(&ZEROS[block.len()..]);
    h.finalize().into()
}

/// What [`TreeHasher`] computes.
#[derive(Debug, PartialEq, Eq)]
pub struct Tree {
    pub root: [u8; 32],
    /// The bytes an `.idsig` of this data holds after the tree size.
    pub tree: Vec<u8>,
}

/// The hash tree of data fed in chunks of any size. Holds one digest per block (32 bytes per
/// 4 KiB), never the data.
pub struct TreeHasher {
    salted: Sha256,
    partial: Vec<u8>,
    digests: Vec<u8>,
}

impl TreeHasher {
    pub fn new(salt: &[u8]) -> Self {
        let mut salted = Sha256::new();
        salted.update(salt);
        TreeHasher {
            salted,
            partial: Vec::with_capacity(BLOCK),
            digests: Vec::new(),
        }
    }

    pub fn update(&mut self, mut chunk: &[u8]) {
        while !chunk.is_empty() {
            let n = chunk.len().min(BLOCK - self.partial.len());
            self.partial.extend_from_slice(&chunk[..n]);
            chunk = &chunk[n..];
            if self.partial.len() == BLOCK {
                self.digests.extend(hash_block(&self.salted, &self.partial));
                self.partial.clear();
            }
        }
    }

    /// `None` when nothing was fed: an empty file has no tree.
    pub fn finish(mut self) -> Option<Tree> {
        if !self.partial.is_empty() {
            self.digests.extend(hash_block(&self.salted, &self.partial));
        }
        let mut level = self.digests;
        let mut levels = Vec::new();
        while level.len() > 32 {
            level.resize(level.len().next_multiple_of(BLOCK), 0);
            let above = level
                .chunks(BLOCK)
                .flat_map(|b| hash_block(&self.salted, b))
                .collect();
            levels.push(std::mem::replace(&mut level, above));
        }
        let root: [u8; 32] = level.try_into().ok()?;
        levels.reverse();
        Some(Tree {
            root,
            tree: levels.concat(),
        })
    }
}
