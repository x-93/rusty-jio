//! Wallet core: encrypted key storage, PQ/hybrid account management, and tx building.

pub mod storage;

use blake3::Hasher;
use borsh::{BorshDeserialize, BorshSerialize};
use jio_addresses::{Address, Prefix};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};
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

/// Memory-hard key stretching (4 MiB working set) + domain-separated key expansion.
fn derive_wallet_keys(
    password: &str,
    salt: &[u8; 32],
) -> (Zeroizing<[u8; 32]>, Zeroizing<[u8; 32]>) {
    const BLOCKS: usize = 65_536; // 65,536 * 64B = 4 MiB
    let mut mem: Zeroizing<Vec<[u8; 64]>> = Zeroizing::new(vec![[0u8; 64]; BLOCKS]);

    let mut init = Hasher::new_derive_key("rusty-jio-wallet-kdf-init-v2");
    init.update(salt);
    init.update(password.as_bytes());
    let mut state = Zeroizing::new([0u8; 64]);
    init.finalize_xof().fill(&mut *state);
    mem[0] = *state;

    for i in 1..BLOCKS {
        let prev = mem[i - 1];
        let mut h = Hasher::new_derive_key("rusty-jio-wallet-kdf-fill-v2");
        h.update(&(i as u64).to_le_bytes());
        h.update(&prev);
        h.finalize_xof().fill(&mut mem[i]);
    }

    for round in 0..BLOCKS {
        let idx = u64::from_le_bytes(state[..8].try_into().expect("8 bytes")) as usize % BLOCKS;
        let mut h = Hasher::new_derive_key("rusty-jio-wallet-kdf-mix-v2");
        h.update(&(round as u64).to_le_bytes());
        h.update(&*state);
        h.update(&mem[idx]);
        h.finalize_xof().fill(&mut *state);
    }

    let mut enc_key = Zeroizing::new([0u8; 32]);
    let mut mac_key = Zeroizing::new([0u8; 32]);
    enc_key.copy_from_slice(&state[..32]);
    mac_key.copy_from_slice(&state[32..]);
    (enc_key, mac_key)
}

fn xor_keystream(enc_key: &[u8; 32], salt: &[u8; 32], input: &[u8]) -> Zeroizing<Vec<u8>> {
    let mut stream = Zeroizing::new(vec![0u8; input.len()]);
    let mut xof = Hasher::new_keyed(enc_key);
    xof.update(b"rusty-jio-wallet-stream-v2");
    xof.update(salt);
    xof.finalize_xof().fill(&mut stream);
    let out: Vec<u8> = input
        .iter()
        .zip(stream.iter())
        .map(|(b, k)| b ^ k)
        .collect();
    Zeroizing::new(out)
}

/// Encrypts `plaintext` with a memory-hard KDF, BLAKE3 keystream, and keyed MAC under `password`.
pub fn encrypt_wallet_secret(password: &str, salt: [u8; 32], plaintext: &[u8]) -> EncryptedPayload {
    let (enc_key, mac_key) = derive_wallet_keys(password, &salt);
    let ciphertext = xor_keystream(&enc_key, &salt, plaintext).to_vec();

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

/// Decrypts an [`EncryptedPayload`], verifying the MAC in constant time.
pub fn decrypt_wallet_secret(
    password: &str,
    payload: &EncryptedPayload,
) -> Result<Vec<u8>, WalletError> {
    let (enc_key, mac_key) = derive_wallet_keys(password, &payload.salt);

    let mut mac_hasher = Hasher::new_keyed(&mac_key);
    mac_hasher.update(&payload.salt);
    mac_hasher.update(&payload.ciphertext);
    let expected_mac = mac_hasher.finalize();
    if !bool::from(expected_mac.as_bytes().ct_eq(&payload.mac)) {
        return Err(WalletError::DecryptionFailed);
    }

    let mut plain = xor_keystream(&enc_key, &payload.salt, &payload.ciphertext);
    let out = std::mem::take(&mut *plain);
    plain.zeroize();
    Ok(out)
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
