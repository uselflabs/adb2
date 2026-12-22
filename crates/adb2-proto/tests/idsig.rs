use adb2_proto::idsig::{self, IdsigError, Tree, TreeHasher};
use sha2::{Digest, Sha256};

const APK: &[u8] = include_bytes!("fixtures/idsig/tiny.apk");
const IDSIG: &[u8] = include_bytes!("fixtures/idsig/tiny.apk.idsig");

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Read off `xxd tiny.apk.idsig`: the 32 bytes after the root length at 0x15.
const APK_ROOT: &str = "d95ce424bcbedc687de85d6b6be5eca46e64215319d25b79728f721921781f5a";

#[test]
fn header_of_an_apksigner_signature() {
    let h = idsig::parse_header(IDSIG).unwrap();
    assert_eq!(hex(&h.root), APK_ROOT);
    assert_eq!(h.salt, b"");
    assert_eq!(h.tree_size, 4096);
    assert_eq!(h.header_len + h.tree_size as usize, IDSIG.len());
}

/// A header built field by field from the layout in `client/incremental_utils.cpp:140-159`
/// (android-17.0.0_r2), so each rejection case can change one field.
struct Raw {
    version: i32,
    algorithm: i32,
    log2_block: u8,
    salt: Vec<u8>,
    root: Vec<u8>,
    signing: Vec<u8>,
    tree_size: i32,
}

impl Default for Raw {
    fn default() -> Self {
        Raw {
            version: 2,
            algorithm: 1,
            log2_block: 12,
            salt: b"salt".to_vec(),
            root: vec![7; 32],
            signing: vec![9; 3],
            tree_size: 0,
        }
    }
}

fn field(out: &mut Vec<u8>, b: &[u8]) {
    out.extend((b.len() as i32).to_le_bytes());
    out.extend(b);
}

impl Raw {
    fn bytes(&self) -> Vec<u8> {
        let mut hashing = self.algorithm.to_le_bytes().to_vec();
        hashing.push(self.log2_block);
        field(&mut hashing, &self.salt);
        field(&mut hashing, &self.root);
        let mut out = self.version.to_le_bytes().to_vec();
        field(&mut out, &hashing);
        field(&mut out, &self.signing);
        out.extend(self.tree_size.to_le_bytes());
        out
    }
}

fn err(b: &[u8]) -> IdsigError {
    match idsig::parse_header(b) {
        Ok(_) => panic!("accepted"),
        Err(e) => e,
    }
}

#[test]
fn any_salt_is_accepted() {
    let b = Raw::default().bytes();
    assert_eq!(idsig::parse_header(&b).unwrap().salt, b"salt");
}

#[test]
fn every_truncation_is_an_error() {
    let b = Raw::default().bytes();
    for n in 0..b.len() {
        assert_eq!(err(&b[..n]), IdsigError::Truncated, "{n} bytes");
    }
}

#[test]
fn unsupported_parameters_are_named() {
    let d = Raw::default;
    for (raw, what) in [
        (Raw { version: 3, ..d() }, "version"),
        (
            Raw {
                algorithm: 2,
                ..d()
            },
            "hash algorithm",
        ),
        (
            Raw {
                log2_block: 16,
                ..d()
            },
            "block size",
        ),
        (
            Raw {
                root: vec![7; 31],
                ..d()
            },
            "root hash length",
        ),
        (
            Raw {
                root: vec![7; 64],
                ..d()
            },
            "root hash length",
        ),
        (
            Raw {
                tree_size: -1,
                ..d()
            },
            "tree size",
        ),
    ] {
        assert_eq!(err(&raw.bytes()), IdsigError::Unsupported(what));
    }
}

#[test]
fn hostile_lengths() {
    // hashingInfo length of -1, then of 2 GiB.
    assert_eq!(err(&[2, 0, 0, 0, 255, 255, 255, 255]), IdsigError::TooLong);
    assert_eq!(err(&[2, 0, 0, 0, 255, 255, 255, 127]), IdsigError::TooLong);
    // Stock refuses more than kMaxSignatureSize = 8096 (client/incremental_utils.h:37).
    let big = Raw {
        signing: vec![0; 8096],
        ..Raw::default()
    };
    assert_eq!(err(&big.bytes()), IdsigError::TooLong);
    // Bytes left over inside hashingInfo.
    let mut b = Raw::default().bytes();
    b[4] += 1;
    b.insert(b.len() - 11, 0);
    assert_eq!(err(&b), IdsigError::Unsupported("hashingInfo length"));
}

fn tree_of(data: &[u8], salt: &[u8], chunk: usize) -> Tree {
    let mut h = TreeHasher::new(salt);
    data.chunks(chunk).for_each(|c| h.update(c));
    h.finish().unwrap()
}

fn root_of(data: &[u8], salt: &[u8], chunk: usize) -> String {
    hex(&tree_of(data, salt, chunk).root)
}

/// `data[i] = i % 251`, the input of the Python vectors.
fn counting(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

#[test]
fn root_of_the_apksigner_fixture_in_any_chunking() {
    for chunk in [1, 7, 4095, 4096, 4097, APK.len()] {
        assert_eq!(root_of(APK, b"", chunk), APK_ROOT, "chunk {chunk}");
    }
}

/// Roots of `data[i] = i % 251`, computed with the two loops of
/// `bench/probes/install-fast/idsig_check.py` (Python `hashlib`), not with this crate. The
/// 4096-byte unsalted one also equals plain `shasum -a 256` of the data. The smallest APK got
/// from `apksigner` is 3 blocks (the fixture), so the one-block rows have no Google-signed vector.
#[test]
fn roots_at_block_and_level_boundaries() {
    #[rustfmt::skip]
    let vectors = [
        (1, "ad7facb2586fc6e966c004d7d1d16b024f5805ff7cb47c7a85dabd8b48892ca7", "02c7d121869b589993de67261b43b1dbdb761c952946eba8f8ba02baf98fdced"),
        (4096, "d67c656e01756650d77717b0839985a056ec28ffe174601d690fc407a2ceffca", "bee332fde39b2e0757eee0f2877f917ee6311838b60b9ac917e75fd9b49fd8e4"),
        (4097, "9281fce0c40dfec63487b986806368f10224370b496de24d42498a1db0a660f1", "7fa0fe8b1fe728bcf48a9b4bbdc866c71b78021ba579d0ba9f0e5a8c580f01f8"),
        (128 * 4096, "16bf19cdcf03688f4c8b71ca58b73047f9cdbbc083ee15089b2b556d5980b7ee", "d002972cf37fcb37256316e771ecf08099ad231315b2843fd5aba04afc3fe66a"),
        (129 * 4096 - 1, "dd071a19488ad072b230a8e8c129937bfa1a160a23258ba54998f7f5ebd4f84a", "b47ef1537b3f49da3ecc00e51903304f11fa182b98154174983cf1fc00fa59ec"),
        (129 * 4096, "6febabcdf0b08f8ebb0583e06d1747ec3cd63a99efb0437efef8fe54223c7760", "54a575b0a9cdff3e2f4f98684a75781d5279ec86c310c3e355cbe9511d73152c"),
    ];
    for (len, plain, salted) in vectors {
        let data = counting(len);
        assert_eq!(root_of(&data, b"", 65536), plain, "{len} bytes");
        assert_eq!(root_of(&data, b"salt", 1000), salted, "{len} bytes, salted");
    }
}

#[test]
fn an_empty_file_has_no_root() {
    assert_eq!(TreeHasher::new(b"").finish(), None);
}

/// `verity_tree_blocks_for_file`, `client/incremental_utils.cpp:46-66` (android-17.0.0_r2).
#[test]
fn tree_size_for_file() {
    for (len, blocks) in [
        (0, 0),
        (1, 0),
        (4096, 0),
        (4097, 1),
        (128 * 4096, 1),
        (128 * 4096 + 1, 3),
    ] {
        assert_eq!(idsig::tree_size_for_file(len), blocks * 4096, "{len} bytes");
    }
    assert_eq!(idsig::tree_size_for_file(APK.len() as u64), 4096);
    assert!(idsig::tree_size_for_file(u64::MAX) > 0);
}

#[test]
fn tree_of_the_apksigner_fixture_is_the_stored_one() {
    let header = idsig::parse_header(IDSIG).unwrap();
    assert_eq!(tree_of(APK, b"", 4096).tree, IDSIG[header.header_len..]);
}

/// 129 blocks need two levels: one page over two pages of data digests. The SHA-256 of the whole
/// tree comes from `bench/probes/install-fast/idsig_tree.py vectors`, laid out as
/// `V4Signature.java:55` and `client/incremental_server.cpp:361-394` (android-17.0.0_r2) read it.
/// Its `layout` mode found the same in three-level trees of `apksigner`, too large to commit.
#[test]
fn a_two_level_tree_has_the_upper_level_first() {
    let tree = tree_of(&counting(129 * 4096), b"", 65536).tree;
    assert_eq!(tree.len(), 3 * 4096);
    // The first digest in the first page is that of the second page, not the other way round.
    assert_eq!(tree[..32], tree_of(&tree[4096..8192], b"", 4096).root);
    assert_eq!(
        hex(&Sha256::digest(&tree)),
        "8a688c6f74388af0071b1098f38591d4750883923ee91bfb4c8b44f73fad6f1f"
    );
}

#[test]
fn one_block_has_no_tree() {
    assert_eq!(tree_of(&counting(4096), b"", 4096).tree, b"");
}
