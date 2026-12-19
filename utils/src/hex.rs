//! Hexadecimal encoding and decoding helpers.

use std::fmt;

/// Errors returned by hex utility helpers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UtilsError {
    /// Hex input has an odd number of characters.
    OddHexLength(usize),
    /// Hex input contains an invalid character at the given byte offset.
    InvalidHexChar {
        /// Byte offset of the invalid character.
        index: usize,
        /// The offending character.
        ch: char,
    },
}

impl fmt::Display for UtilsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OddHexLength(len) => write!(f, "hex string has odd length: {len}"),
            Self::InvalidHexChar { index, ch } => {
                write!(f, "invalid hex character '{ch}' at index {index}")
            }
        }
    }
}

impl std::error::Error for UtilsError {}

/// Encodes a byte slice as a lowercase hexadecimal string.
pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

/// Decodes a hexadecimal string (with optional `0x` prefix) into bytes.
pub fn decode_hex(input: &str) -> Result<Vec<u8>, UtilsError> {
    let hex = input.strip_prefix("0x").unwrap_or(input);
    if hex.len() % 2 != 0 {
        return Err(UtilsError::OddHexLength(hex.len()));
    }

    let mut out = Vec::with_capacity(hex.len() / 2);
    let mut chars = hex.char_indices();
    while let Some((i, hi_ch)) = chars.next() {
        let Some((j, lo_ch)) = chars.next() else {
            return Err(UtilsError::OddHexLength(hex.len()));
        };
        let hi = decode_nibble(i, hi_ch)?;
        let lo = decode_nibble(j, lo_ch)?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn decode_nibble(index: usize, ch: char) -> Result<u8, UtilsError> {
    match ch {
        '0'..='9' => Ok(ch as u8 - b'0'),
        'a'..='f' => Ok(ch as u8 - b'a' + 10),
        'A'..='F' => Ok(ch as u8 - b'A' + 10),
        _ => Err(UtilsError::InvalidHexChar { index, ch }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip() {
        let data = [0x00_u8, 0x1a, 0xfe, 0x42];
        let encoded = encode_hex(&data);
        assert_eq!(encoded, "001afe42");
        assert_eq!(decode_hex(&encoded), Ok(data.to_vec()));
        assert_eq!(decode_hex("0x001AFE42"), Ok(data.to_vec()));
    }

    #[test]
    fn hex_rejects_invalid_inputs() {
        assert_eq!(decode_hex("abc"), Err(UtilsError::OddHexLength(3)));
        assert_eq!(
            decode_hex("0z"),
            Err(UtilsError::InvalidHexChar { index: 1, ch: 'z' })
        );
    }
}
