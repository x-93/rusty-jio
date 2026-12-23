//! Wallet core: encrypted key storage, PQ/hybrid account management, and tx building.

pub mod storage;

use blake3::Hasher;
use borsh::{BorshDeserialize, BorshSerialize};
use jio_addresses::{Address, Prefix};
use jio_consensus_core::constants::TX_VERSION;
use jio_consensus_core::hashing::sighash::{SigHashReusedValues, calc_signature_hash};
use jio_consensus_core::hashing::sighash_type::SigHashType;
use jio_consensus_core::mass::calc_tx_overall_mass;
use jio_consensus_core::subnets::SubnetworkId;
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_consensus_core::tx::{
    PopulatedTransaction, Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
    UtxoEntry,
};
use jio_txscript::script_builder::ScriptBuilder;
use jio_wallet_keys::derivation::gen2_pq::hd::PqExtendedSeed;
use jio_wallet_keys::derivation_path::ChildNumber;
use jio_wallet_keys::privatekey::PrivateKey;
use jio_wallet_keys::publickey::PublicKey;
use jio_wallet_keys::types::KeyAlgorithm;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum WalletError {
    #[error("insufficient funds: need {need}, have {have}")]
    InsufficientFunds { need: u64, have: u64 },
    #[error("invalid wallet cipher or authentication tag")]
    DecryptionFailed,
    #[error("serialization error: {0}")]
    Serialization(String),
    #[error("key derivation error: {0}")]
    Key(String),
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct EncryptedPayload {
    pub salt: [u8; 32],
    pub ciphertext: Vec<u8>,
    pub mac: [u8; 32],
}

/// Encrypts `plaintext` with a BLAKE3 keystream + keyed MAC under `password`.
pub fn encrypt_wallet_secret(password: &str, salt: [u8; 32], plaintext: &[u8]) -> EncryptedPayload {
    let mut kdf = Hasher::new_derive_key("rusty-jio-wallet-enc-v1");
    kdf.update(&salt);
    kdf.update(password.as_bytes());
    let mut keys = [0u8; 64];
    kdf.finalize_xof().fill(&mut keys);
    let enc_key: [u8; 32] = keys[..32].try_into().expect("32 bytes");
    let mac_key: [u8; 32] = keys[32..].try_into().expect("32 bytes");

    let mut stream = vec![0u8; plaintext.len()];
    let mut xof = Hasher::new_keyed(&enc_key);
    xof.update(&salt);
    xof.finalize_xof().fill(&mut stream);

    let ciphertext: Vec<u8> = plaintext
        .iter()
        .zip(stream.iter())
        .map(|(p, k)| p ^ k)
        .collect();

    let mut mac_hasher = Hasher::new_keyed(&mac_key);
    mac_hasher.update(&salt);
    mac_hasher.update(&ciphertext);
    let mac: [u8; 32] = *mac_hasher.finalize().as_bytes();

    EncryptedPayload {
        salt,
        ciphertext,
        mac,
    }
}

/// Decrypts an [`EncryptedPayload`], verifying the MAC.
pub fn decrypt_wallet_secret(
    password: &str,
    payload: &EncryptedPayload,
) -> Result<Vec<u8>, WalletError> {
    let mut kdf = Hasher::new_derive_key("rusty-jio-wallet-enc-v1");
    kdf.update(&payload.salt);
    kdf.update(password.as_bytes());
    let mut keys = [0u8; 64];
    kdf.finalize_xof().fill(&mut keys);
    let enc_key: [u8; 32] = keys[..32].try_into().expect("32 bytes");
    let mac_key: [u8; 32] = keys[32..].try_into().expect("32 bytes");

    let mut mac_hasher = Hasher::new_keyed(&mac_key);
    mac_hasher.update(&payload.salt);
    mac_hasher.update(&payload.ciphertext);
    let expected_mac = mac_hasher.finalize();
    if expected_mac.as_bytes() != &payload.mac {
        return Err(WalletError::DecryptionFailed);
    }

    let mut stream = vec![0u8; payload.ciphertext.len()];
    let mut xof = Hasher::new_keyed(&enc_key);
    xof.update(&payload.salt);
    xof.finalize_xof().fill(&mut stream);

    Ok(payload
        .ciphertext
        .iter()
        .zip(stream.iter())
        .map(|(c, k)| c ^ k)
        .collect())
}

/// PQ/hybrid wallet account backed by [`PrivateKey`] and [`PublicKey`].
pub struct WalletAccount {
    pub private_key: PrivateKey,
    pub public_key: PublicKey,
    pub prefix: Prefix,
}

impl WalletAccount {
    pub fn from_master_seed(
        master_seed: &[u8; 64],
        account_index: u32,
        address_index: u32,
        prefix: Prefix,
    ) -> Self {
        let root = PqExtendedSeed::from_master_seed(master_seed, KeyAlgorithm::HybridSecpMlDsa65);
        let children = [
            ChildNumber {
                index: 44,
                hardened: true,
            },
            ChildNumber {
                index: 111111,
                hardened: true,
            },
            ChildNumber {
                index: account_index,
                hardened: true,
            },
            ChildNumber {
                index: 0,
                hardened: true,
            },
            ChildNumber {
                index: address_index,
                hardened: true,
            },
        ];
        let mut derived = root;
        for child in children {
            derived = derived.derive_child(child).expect("hardened PQ child");
        }
        let private_key = derived.to_private_key();
        let public_key = private_key.public_key().expect("public key");
        Self {
            private_key,
            public_key,
            prefix,
        }
    }

    pub fn address(&self) -> Address {
        Address::from_pq_pubkey(
            self.prefix,
            self.public_key.algorithm() as u8,
            self.public_key.as_bytes(),
        )
    }

    pub fn script_public_key(&self) -> ScriptPublicKey {
        let addr = self.address();
        ScriptPublicKey::new(0, addr.payload)
    }

    /// Builds and hybrid-signs a spend transaction from `utxos` to `recipient` with change.
    pub fn build_and_sign_tx(
        &self,
        utxos: &[(TransactionOutpoint, UtxoEntry)],
        recipient_spk: ScriptPublicKey,
        amount: u64,
        fee: u64,
    ) -> Result<(Transaction, u64), WalletError> {
        let need = amount.saturating_add(fee);
        let mut selected = Vec::new();
        let mut total_in = 0u64;
        for item in utxos {
            selected.push(item.clone());
            total_in = total_in.saturating_add(item.1.amount);
            if total_in >= need {
                break;
            }
        }
        if total_in < need {
            return Err(WalletError::InsufficientFunds {
                need,
                have: total_in,
            });
        }

        let inputs: Vec<TransactionInput> = selected
            .iter()
            .map(|(op, _)| TransactionInput::new(*op, Vec::new(), 0, 1))
            .collect();
        let mut outputs = vec![TransactionOutput::new(amount, recipient_spk)];
        let change = total_in - need;
        if change > 0 {
            outputs.push(TransactionOutput::new(change, self.script_public_key()));
        }

        let mut tx = Transaction::new(
            TX_VERSION,
            inputs,
            outputs,
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );
        let entries: Vec<UtxoEntry> = selected.iter().map(|(_, e)| e.clone()).collect();
        let mut reused = SigHashReusedValues::new();
        let populated = PopulatedTransaction::try_new(&tx, entries.clone())
            .map_err(|e| WalletError::Serialization(e.to_string()))?;

        let mut sigs = Vec::with_capacity(tx.inputs.len());
        for idx in 0..tx.inputs.len() {
            let sighash = calc_signature_hash(&populated, idx, SigHashType::All, &mut reused)
                .map_err(|e| WalletError::Serialization(e.to_string()))?;
            let sig = self
                .private_key
                .sign(&sighash)
                .map_err(|e| WalletError::Key(e.to_string()))?;
            let mut script = ScriptBuilder::new();
            script.add_data(&sig).add_data(self.public_key.as_bytes());
            sigs.push(script.drain());
        }
        for (input, sig_script) in tx.inputs.iter_mut().zip(sigs) {
            input.signature_script = sig_script;
        }
        let populated_signed = PopulatedTransaction::try_new(&tx, entries)
            .map_err(|e| WalletError::Serialization(e.to_string()))?;
        let mass = calc_tx_overall_mass(&populated_signed, &[])
            .map_err(|e| WalletError::Serialization(e.to_string()))?;
        Ok((tx, mass))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jio_bip32::Seed;
    use jio_hashes::Hash;

    #[test]
    fn encrypt_decrypt_and_hybrid_tx_signing_roundtrip() {
        let salt = [7u8; 32];
        let enc = encrypt_wallet_secret("passphrase", salt, b"secret-mnemonic");
        assert_eq!(
            decrypt_wallet_secret("passphrase", &enc).unwrap(),
            b"secret-mnemonic"
        );
        assert!(matches!(
            decrypt_wallet_secret("wrong", &enc),
            Err(WalletError::DecryptionFailed)
        ));

        let seed = Seed::from_entropy(&[9u8; 32], "").unwrap();
        let acct = WalletAccount::from_master_seed(seed.as_bytes(), 0, 0, Prefix::Testnet);
        let utxo = (
            TransactionOutpoint::new(Hash::from_u64_word(1), 0),
            UtxoEntry::new(50_000, acct.script_public_key(), 1, false),
        );
        let (tx, mass) = acct
            .build_and_sign_tx(&[utxo], acct.script_public_key(), 20_000, 1_000)
            .unwrap();
        assert_eq!(tx.outputs.len(), 2);
        assert!(!tx.inputs[0].signature_script.is_empty());
        assert!(mass > 0);
    }
}
