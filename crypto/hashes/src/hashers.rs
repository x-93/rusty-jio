//! Incremental and domain-separated BLAKE3 hashers.

use crate::Hash;

/// Base streaming input trait for incremental hashers.
pub trait HasherBase {
    /// Feeds additional bytes into the hasher state and returns `&mut Self` for chaining.
    fn update<A: AsRef<[u8]>>(&mut self, data: A) -> &mut Self;
}

/// Abstraction over incremental 256-bit hashers.
pub trait Hasher: HasherBase + Clone + Default {
    /// Consumes the hasher state and produces a 256-bit [`Hash`].
    fn finalize(self) -> Hash;

    /// Resets the hasher back to its initial state.
    fn reset(&mut self);

    /// Convenience helper for hashing a single byte-slice-like input.
    #[inline(always)]
    fn hash<A: AsRef<[u8]>>(data: A) -> Hash {
        let mut hasher = Self::default();
        hasher.update(data);
        hasher.finalize()
    }
}

/// Implements [`Default`], [`HasherBase`], and [`Hasher`] for a concrete hasher type
/// exposing `new()`, `write()`, and `finalize()`.
#[macro_export]
macro_rules! impl_hasher {
    (struct $name:ident) => {
        impl Default for $name {
            #[inline(always)]
            fn default() -> Self {
                Self::new()
            }
        }

        impl $crate::HasherBase for $name {
            #[inline(always)]
            fn update<A: AsRef<[u8]>>(&mut self, data: A) -> &mut Self {
                self.write(data);
                self
            }
        }

        impl $crate::Hasher for $name {
            #[inline(always)]
            fn finalize(self) -> $crate::Hash {
                Self::finalize(self)
            }

            #[inline(always)]
            fn reset(&mut self) {
                *self = Self::new();
            }
        }
    };
}

/// Defines domain-separated keyed BLAKE3 hashers and implements [`Hasher`] for each.
#[macro_export]
macro_rules! blake3_hasher {
    ($(struct $name:ident => $domain_sep:literal),+ $(,)? ) => {$(
        #[derive(Clone)]
        pub struct $name($crate::blake3::Hasher);

        impl $name {
            #[inline(always)]
            pub fn new() -> Self {
                const KEY: [u8; $crate::blake3::KEY_LEN] = {
                    let mut key = [0u8; $crate::blake3::KEY_LEN];
                    let mut i = 0usize;
                    while i < $domain_sep.len() {
                        key[i] = $domain_sep[i];
                        i += 1;
                    }
                    key
                };

                Self($crate::blake3::Hasher::new_keyed(&KEY))
            }

            pub fn write<A: AsRef<[u8]>>(&mut self, data: A) {
                self.0.update(data.as_ref());
            }

            #[inline(always)]
            pub fn finalize(self) -> $crate::Hash {
                let mut out = [0u8; 32];
                out.copy_from_slice(self.0.finalize().as_bytes());
                $crate::Hash::from_bytes(out)
            }

            /// Consumes this hasher and fills `dest` via BLAKE3's Extendable-Output Function (XOF).
            #[inline(always)]
            pub fn finalize_xof_fill(self, dest: &mut [u8]) {
                let mut reader = self.0.finalize_xof();
                reader.fill(dest);
            }

            /// Consumes this hasher and returns the underlying [`blake3::OutputReader`] for streaming XOF reads.
            #[inline(always)]
            pub fn finalize_xof(self) -> $crate::blake3::OutputReader {
                self.0.finalize_xof()
            }
        }
        $crate::impl_hasher!{ struct $name }
    )*};
}

blake3_hasher! {
    struct TransactionHash => b"TransactionHash",
    struct TransactionID => b"TransactionID",
    struct TransactionSigningHash => b"TransactionSigningHash",
    struct BlockHash => b"BlockHash",
    struct ProofOfWorkHash => b"ProofOfWorkHash",
    struct PowScratchpadHash => b"PowScratchpad",
    struct HeavyHash => b"HeavyHash",
    struct MerkleBranchHash => b"MerkleBranchHash",
    struct QuHashElementHash => b"QuHashElement",
    struct QuHashChainHash => b"QuHashChain",
    struct QuHashFinalizeHash => b"QuHashFinalize",
    struct PersonalMessageSigningHash => b"PersonalMessageSigningHash",
    struct AddressPubKeyHash => b"AddressPubKeyHash",
    struct ScriptHash => b"ScriptHash",
    struct CovenantID => b"CovenantID",
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn domain_separation_produces_unique_digests() {
        let input = b"rusty-jio-domain-test";
        let digests = [
            TransactionHash::hash(input),
            TransactionID::hash(input),
            TransactionSigningHash::hash(input),
            BlockHash::hash(input),
            ProofOfWorkHash::hash(input),
            MerkleBranchHash::hash(input),
            QuHashElementHash::hash(input),
            QuHashChainHash::hash(input),
            QuHashFinalizeHash::hash(input),
            PersonalMessageSigningHash::hash(input),
            CovenantID::hash(input),
        ];

        let unique: HashSet<Hash> = digests.into_iter().collect();
        assert_eq!(unique.len(), digests.len());
    }

    #[test]
    fn streaming_write_chaining_clone_and_reset() {
        let expected = BlockHash::hash(b"hello-rusty-jio");

        let mut hasher = BlockHash::new();
        hasher.write(b"hello-");
        let mut forked = hasher.clone();

        hasher.update(b"rusty-").update(b"jio");
        assert_eq!(hasher.clone().finalize(), expected);

        forked.update(b"other");
        assert_ne!(forked.finalize(), expected);

        hasher.reset();
        hasher.update(b"hello-rusty-jio");
        assert_eq!(Hasher::finalize(hasher), expected);
    }

    #[test]
    fn default_matches_new_and_is_deterministic() {
        let mut a = TransactionSigningHash::default();
        let mut b = TransactionSigningHash::new();
        a.update(b"tx-data");
        b.write(b"tx-data");
        assert_eq!(a.finalize(), b.finalize());
    }
}
