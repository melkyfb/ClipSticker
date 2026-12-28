//! Deduplicação por SHA-256 sobre tipo canônico + NUL + conteúdo.

use crate::types::ContentType;
use sha2::{Digest, Sha256};

pub fn content_hash(content_type: ContentType, bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content_type.as_str().as_bytes());
    hasher.update([0u8]);
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}
