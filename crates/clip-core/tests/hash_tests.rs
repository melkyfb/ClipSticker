use clip_core::hash::content_hash;
use clip_core::types::ContentType;
use sha2::{Digest, Sha256};

fn expected(ctype: &str, bytes: &[u8]) -> String {
    let mut input = Vec::with_capacity(ctype.len() + 1 + bytes.len());
    input.extend_from_slice(ctype.as_bytes());
    input.push(0);
    input.extend_from_slice(bytes);
    format!("{:x}", Sha256::digest(input))
}

#[test]
fn hash_matches_sha256_of_canonical_type_nul_bytes() {
    let bytes = b"Hello, mundo!";
    assert_eq!(
        content_hash(ContentType::Text, bytes),
        expected("text", bytes)
    );
    assert_eq!(
        content_hash(ContentType::Image, b"\x89PNG\r\n\x1a\n"),
        expected("image", b"\x89PNG\r\n\x1a\n")
    );
}

#[test]
fn hash_distinguishes_content_type_for_identical_bytes() {
    assert_ne!(
        content_hash(ContentType::Text, b"abc"),
        content_hash(ContentType::Image, b"abc")
    );
}

#[test]
fn hash_preserves_spaces_and_line_breaks() {
    assert_ne!(
        content_hash(ContentType::Text, b"a "),
        content_hash(ContentType::Text, b"a")
    );
    assert_ne!(
        content_hash(ContentType::Text, b"a\nb"),
        content_hash(ContentType::Text, b"a b")
    );
}

#[test]
fn hash_is_lowercase_64_char_hex() {
    let hash = content_hash(ContentType::Text, b"");
    assert_eq!(hash.len(), 64);
    assert!(hash
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
}
