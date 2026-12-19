//! Minimal Bech32-style formatting helpers.

/// Encodes a human-readable prefix and payload into a delimited string.
pub fn encode(hrp: &str, payload: &[u8]) -> String {
    let mut out = String::with_capacity(hrp.len() + 1 + payload.len() * 2);
    out.push_str(hrp);
    out.push(':');
    for byte in payload {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}
