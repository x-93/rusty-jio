//! Transaction stress/benchmark generator (`rothschild`).

use jio_addresses::Prefix;
use jio_bip32::Seed;
use jio_consensus_core::tx::{Transaction, TransactionOutpoint, UtxoEntry};
use jio_hashes::Hash;
use jio_wallet_core::{WalletAccount, WalletError};

/// Generates `count` valid hybrid-signed transactions from synthetic UTXOs.
pub fn generate_signed_batch(count: usize) -> Result<Vec<(Transaction, u64)>, WalletError> {
    let seed =
        Seed::from_entropy(&[0x55u8; 32], "").map_err(|e| WalletError::Key(e.to_string()))?;
    let acct = WalletAccount::from_master_seed(seed.as_bytes(), 0, 0, Prefix::Testnet);
    let spk = acct.script_public_key();
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let utxo = (
            TransactionOutpoint::new(Hash::from_u64_word(i as u64 + 1), 0),
            UtxoEntry::new(100_000, spk.clone(), 1, false),
        );
        out.push(acct.build_and_sign_tx(&[utxo], spk.clone(), 50_000, 1_000)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rothschild_generates_hybrid_signed_transactions() {
        let batch = generate_signed_batch(2).unwrap();
        assert_eq!(batch.len(), 2);
        assert!(batch.iter().all(|(_, mass)| *mass > 0));
    }
}
