//! Bech32m encoding/decoding with 30-bit polymod checksums.

const CHARSET: &[u8; 32] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";
const BECH32M_CONST: u32 = 0x2bc8_30a3;

fn polymod(values: &[u8]) -> u32 {
    const GEN: [u32; 5] = [
        0x3b6a_57b2,
        0x2650_8e6d,
        0x1ea1_19fa,
        0x3d42_33dd,
        0x2a14_62b3,
    ];
    let mut chk: u32 = 1;
    for &v in values {
        let top = chk >> 25;
        chk = ((chk & 0x01ff_ffff) << 5) ^ u32::from(v);
        for (i, &g) in GEN.iter().enumerate() {
            if (top >> i) & 1 != 0 {
                chk ^= g;
            }
        }
    }
    chk
}

fn hrp_expand(hrp: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(hrp.len() * 2 + 1);
    for b in hrp.bytes() {
        out.push(b >> 5);
    }
    out.push(0);
    for b in hrp.bytes() {
        out.push(b & 0x1f);
    }
    out
}

fn convert_bits(data: &[u8], from_bits: u32, to_bits: u32, pad: bool) -> Result<Vec<u8>, String> {
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    let mut ret = Vec::new();
    let maxv: u32 = (1 << to_bits) - 1;
    for &value in data {
        let v = u32::from(value);
        if (v >> from_bits) != 0 {
            return Err("invalid bit group in address".to_string());
        }
        acc = (acc << from_bits) | v;
        bits += from_bits;
        while bits >= to_bits {
            bits -= to_bits;
            ret.push(((acc >> bits) & maxv) as u8);
        }
    }
    if pad {
        if bits > 0 {
            ret.push(((acc << (to_bits - bits)) & maxv) as u8);
        }
    } else if bits >= from_bits || ((acc << (to_bits - bits)) & maxv) != 0 {
        return Err("invalid padding bits in address".to_string());
    }
    Ok(ret)
}

/// Encodes `hrp` and `payload` into `<hrp>:<bech32m_data_with_checksum>`.
pub fn encode(hrp: &str, payload: &[u8]) -> String {
    let data5 = convert_bits(payload, 8, 5, true).expect("8->5 bit conversion never fails");
    let mut chk_input = hrp_expand(hrp);
    chk_input.extend_from_slice(&data5);
    chk_input.extend_from_slice(&[0_u8; 6]);
    let mod_val = polymod(&chk_input) ^ BECH32M_CONST;

    let mut out = String::with_capacity(hrp.len() + 1 + data5.len() + 6);
    out.push_str(hrp);
    out.push(':');
    for v in data5 {
        out.push(CHARSET[usize::from(v)] as char);
    }
    for i in 0..6 {
        let c = ((mod_val >> (5 * (5 - i))) & 0x1f) as usize;
        out.push(CHARSET[c] as char);
    }
    out
}

/// Decodes and checksum-verifies `<hrp>:<bech32m_data_with_checksum>`, returning `(hrp, payload)`.
pub fn decode(encoded: &str) -> Result<(String, Vec<u8>), String> {
    let (hrp, data_part) = encoded
        .split_once(':')
        .ok_or_else(|| "missing ':' prefix separator".to_string())?;
    if hrp.is_empty() || data_part.len() < 6 {
        return Err("address too short".to_string());
    }
    let hrp_lower = hrp.to_ascii_lowercase();
    let mut data5 = Vec::with_capacity(data_part.len());
    for b in data_part.to_ascii_lowercase().bytes() {
        let pos = CHARSET
            .iter()
            .position(|&c| c == b)
            .ok_or_else(|| "invalid bech32m character in address".to_string())?;
        data5.push(pos as u8);
    }
    let mut chk_input = hrp_expand(&hrp_lower);
    chk_input.extend_from_slice(&data5);
    if polymod(&chk_input) != BECH32M_CONST {
        return Err("invalid address checksum".to_string());
    }
    let payload = convert_bits(&data5[..data5.len() - 6], 5, 8, false)?;
    Ok((hrp_lower, payload))
}
