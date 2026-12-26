pub mod engine;
pub mod library;
pub mod notes;
pub mod speaker;

/// Lowercase hex, as SHA-256 digests are stored and compared.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
