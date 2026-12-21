//! Shared by tests/route.rs and tests/serve.rs (`#[path]`).

use serde_json::Value;

/// Top-level object keys, in order, scanned without collapsing duplicates (#93).
pub fn top_level_keys(raw: &[u8]) -> Vec<String> {
    serde_json::from_slice::<Value>(raw).expect("envelope is one JSON object");
    let (mut keys, mut depth, mut i) = (Vec::new(), 0usize, 0usize);
    while i < raw.len() {
        match raw[i] {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth -= 1,
            b'"' => {
                let start = i + 1;
                i += 1;
                while raw[i] != b'"' {
                    i += if raw[i] == b'\\' { 2 } else { 1 };
                }
                if depth == 1 && raw[i + 1] == b':' {
                    keys.push(String::from_utf8_lossy(&raw[start..i]).into_owned());
                }
            }
            _ => {}
        }
        i += 1;
    }
    keys
}

/// Panics when an envelope has a top-level key twice (#93).
pub fn assert_no_duplicate_keys(raw: &[u8], what: &str) {
    let keys = top_level_keys(raw);
    let mut seen = std::collections::HashSet::new();
    for k in &keys {
        assert!(
            seen.insert(k),
            "{what}: duplicate key {k:?} in {keys:?}: {}",
            String::from_utf8_lossy(raw)
        );
    }
}
