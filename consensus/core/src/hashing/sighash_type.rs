//! Signature hash flag types.

use std::fmt;

/// Base sighash bit: sign all outputs.
pub const SIG_HASH_ALL: u8 = 0x01;
/// Base sighash bit: sign no outputs.
pub const SIG_HASH_NONE: u8 = 0x02;
/// Base sighash bit: sign only the output at the same index as the input.
pub const SIG_HASH_SINGLE: u8 = 0x04;
/// Modifier bit: sign only the current input rather than all inputs.
pub const SIG_HASH_ANY_ONE_CAN_PAY: u8 = 0x80;

/// Error raised when decoding an unrecognized sighash byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidSigHashType(pub u8);

impl fmt::Display for InvalidSigHashType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid sighash type byte: {:#04x}", self.0)
    }
}

impl std::error::Error for InvalidSigHashType {}

/// Signature hash mode flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SigHashType {
    /// Sign all inputs and all outputs (`0x01`).
    All = SIG_HASH_ALL,
    /// Sign all inputs and no outputs (`0x02`).
    None = SIG_HASH_NONE,
    /// Sign all inputs and the matching-index output (`0x04`).
    Single = SIG_HASH_SINGLE,
    /// Sign only this input and all outputs (`0x81`).
    AllAnyoneCanPay = SIG_HASH_ALL | SIG_HASH_ANY_ONE_CAN_PAY,
    /// Sign only this input and no outputs (`0x82`).
    NoneAnyoneCanPay = SIG_HASH_NONE | SIG_HASH_ANY_ONE_CAN_PAY,
    /// Sign only this input and the matching-index output (`0x84`).
    SingleAnyoneCanPay = SIG_HASH_SINGLE | SIG_HASH_ANY_ONE_CAN_PAY,
}

impl SigHashType {
    /// Parses a [`SigHashType`] from a raw byte, rejecting unknown flag combinations.
    pub const fn from_u8(val: u8) -> Result<Self, InvalidSigHashType> {
        match val {
            0x01 => Ok(Self::All),
            0x02 => Ok(Self::None),
            0x04 => Ok(Self::Single),
            0x81 => Ok(Self::AllAnyoneCanPay),
            0x82 => Ok(Self::NoneAnyoneCanPay),
            0x84 => Ok(Self::SingleAnyoneCanPay),
            _ => Err(InvalidSigHashType(val)),
        }
    }

    /// Returns the raw wire byte for this sighash mode.
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Returns `true` if `ANYONECANPAY` (`0x80`) is set.
    pub const fn is_sighash_anyone_can_pay(self) -> bool {
        (self as u8) & SIG_HASH_ANY_ONE_CAN_PAY != 0
    }

    /// Returns `true` if the base mode is `ALL`.
    pub const fn is_sighash_all(self) -> bool {
        (self as u8) & 0x1f == SIG_HASH_ALL
    }

    /// Returns `true` if the base mode is `NONE`.
    pub const fn is_sighash_none(self) -> bool {
        (self as u8) & 0x1f == SIG_HASH_NONE
    }

    /// Returns `true` if the base mode is `SINGLE`.
    pub const fn is_sighash_single(self) -> bool {
        (self as u8) & 0x1f == SIG_HASH_SINGLE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sighash_type_roundtrip_and_flags() {
        for raw in [0x01, 0x02, 0x04, 0x81, 0x82, 0x84] {
            let parsed = SigHashType::from_u8(raw).expect("valid sighash");
            assert_eq!(parsed.to_u8(), raw);
        }
        assert!(SigHashType::SingleAnyoneCanPay.is_sighash_anyone_can_pay());
        assert!(SigHashType::SingleAnyoneCanPay.is_sighash_single());
        assert!(!SigHashType::All.is_sighash_anyone_can_pay());
        assert_eq!(SigHashType::from_u8(0x03), Err(InvalidSigHashType(0x03)));
    }
}
