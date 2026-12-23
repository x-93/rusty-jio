//! Persistent encrypted wallet storage for `jio-wallet-core`.

use std::fs;
use std::path::Path;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_addresses::Prefix;
use jio_bip32::Seed;
use jio_consensus_core::tx::{TransactionOutpoint, UtxoEntry};

use crate::{
    EncryptedPayload, WalletAccount, WalletError, decrypt_wallet_secret, encrypt_wallet_secret,
};

pub const WALLET_FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct StoredWallet {
    pub version: u32,
    pub name: String,
    pub network: String,
    pub account_index: u32,
    pub address_index: u32,
    pub encrypted_entropy: EncryptedPayload,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalletMetadata {
    pub name: String,
    pub network: String,
    pub account_index: u32,
    pub address_index: u32,
}

/// Encrypts `entropy` under `password` and writes a Borsh-encoded [`StoredWallet`] to `path`.
#[allow(clippy::too_many_arguments)]
pub fn save_encrypted_wallet(
    path: &Path,
    name: impl Into<String>,
    network: impl Into<String>,
    password: &str,
    salt: [u8; 32],
    entropy: &[u8; 32],
    account_index: u32,
    address_index: u32,
) -> Result<(), WalletError> {
    let encrypted_entropy = encrypt_wallet_secret(password, salt, entropy);
    let stored = StoredWallet {
        version: WALLET_FORMAT_VERSION,
        name: name.into(),
        network: network.into(),
        account_index,
        address_index,
        encrypted_entropy,
    };
    let bytes = borsh::to_vec(&stored).map_err(|e| WalletError::Serialization(e.to_string()))?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| WalletError::Serialization(e.to_string()))?;
    }
    fs::write(path, bytes).map_err(|e| WalletError::Serialization(e.to_string()))
}

/// Reads and decrypts a [`StoredWallet`] from `path`, returning its metadata and 32-byte entropy.
pub fn load_encrypted_wallet(
    path: &Path,
    password: &str,
) -> Result<(WalletMetadata, [u8; 32]), WalletError> {
    let bytes = fs::read(path).map_err(|e| WalletError::Serialization(e.to_string()))?;
    let stored = StoredWallet::try_from_slice(&bytes)
        .map_err(|e| WalletError::Serialization(e.to_string()))?;
    if stored.version != WALLET_FORMAT_VERSION {
        return Err(WalletError::Serialization(format!(
            "unsupported wallet version {}",
            stored.version
        )));
    }
    let plain = decrypt_wallet_secret(password, &stored.encrypted_entropy)?;
    let entropy: [u8; 32] = plain
        .try_into()
        .map_err(|_| WalletError::Serialization("invalid decrypted entropy length".into()))?;
    Ok((
        WalletMetadata {
            name: stored.name,
            network: stored.network,
            account_index: stored.account_index,
            address_index: stored.address_index,
        },
        entropy,
    ))
}

/// Derives a [`WalletAccount`] from raw 32-byte entropy.
pub fn derive_account_from_entropy(
    entropy: &[u8; 32],
    passphrase: &str,
    account_index: u32,
    address_index: u32,
    prefix: Prefix,
) -> Result<WalletAccount, WalletError> {
    let seed = Seed::from_entropy(entropy, passphrase)
        .map_err(|e| WalletError::Key(e.to_string()))?;
    Ok(WalletAccount::from_master_seed(
        seed.as_bytes(),
        account_index,
        address_index,
        prefix,
    ))
}

/// Computes total spendable sompi across `utxos`.
pub fn total_utxo_balance(utxos: &[(TransactionOutpoint, UtxoEntry)]) -> u64 {
    utxos
        .iter()
        .fold(0_u64, |acc, (_, entry)| acc.saturating_add(entry.amount))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_load_encrypted_wallet_roundtrip() {
        let dir = std::env::temp_dir().join("jio_wallet_storage_test");
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("devnet.wallet");
        let entropy = [0x5Au8; 32];
        let salt = [0x11u8; 32];

        save_encrypted_wallet(
            &path,
            "devnet-main",
            "jio-devnet",
            "secret-pass",
            salt,
            &entropy,
            0,
            0,
        )
        .unwrap();

        let (meta, loaded_entropy) = load_encrypted_wallet(&path, "secret-pass").unwrap();
        assert_eq!(meta.name, "devnet-main");
        assert_eq!(meta.network, "jio-devnet");
        assert_eq!(loaded_entropy, entropy);

        assert!(matches!(
            load_encrypted_wallet(&path, "wrong-pass"),
            Err(WalletError::DecryptionFailed)
        ));

        let acct = derive_account_from_entropy(&loaded_entropy, "", 0, 0, Prefix::Testnet).unwrap();
        assert!(acct.address().encode().starts_with("jiotest:"));

        let _ = fs::remove_dir_all(&dir);
    }
}
