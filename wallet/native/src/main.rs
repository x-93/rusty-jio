use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use jio_addresses::Prefix;
use jio_bip32::Seed;
use jio_bip32::mnemonic::{decode_recovery_phrase, encode_recovery_phrase};
use jio_wallet_core::WalletAccount;
use jio_wallet_core::storage::{
    derive_account_from_entropy, load_encrypted_wallet, save_encrypted_wallet,
};
use rand_chacha::ChaCha20Rng;
use rand_chacha::rand_core::{RngCore, SeedableRng};

fn generate_entropy() -> [u8; 32] {
    let mut seed = [0u8; 32];
    for (i, chunk) in seed.chunks_exact_mut(8).enumerate() {
        let mut h = RandomState::new().build_hasher();
        h.write_usize(i);
        h.write_u32(std::process::id());
        if let Ok(d) = SystemTime::now().duration_since(UNIX_EPOCH) {
            h.write_u128(d.as_nanos());
        }
        chunk.copy_from_slice(&h.finish().to_le_bytes());
    }
    let mut entropy = [0u8; 32];
    ChaCha20Rng::from_seed(seed).fill_bytes(&mut entropy);
    entropy
}

fn parse_u32_flag(args: &[String], flag: &str, default: u32) -> Result<u32, String> {
    let Some(pos) = args.iter().position(|a| a == flag) else {
        return Ok(default);
    };
    let val = args
        .get(pos + 1)
        .ok_or_else(|| format!("missing value for {flag}"))?;
    val.parse::<u32>()
        .map_err(|_| format!("invalid integer for {flag}: {val}"))
}

fn parse_string_flag(args: &[String], flag: &str) -> Result<Option<String>, String> {
    let Some(pos) = args.iter().position(|a| a == flag) else {
        return Ok(None);
    };
    let val = args
        .get(pos + 1)
        .ok_or_else(|| format!("missing value for {flag}"))?;
    Ok(Some(val.clone()))
}

fn decode_entropy_hex(hex_str: &str) -> Result<[u8; 32], String> {
    let clean = hex_str.trim();
    if clean.len() != 64 {
        return Err(format!(
            "expected 64-character hex seed entropy, got {} chars",
            clean.len()
        ));
    }
    let mut out = [0u8; 32];
    faster_hex::hex_decode(clean.as_bytes(), &mut out)
        .map_err(|e| format!("invalid hex seed: {e}"))?;
    Ok(out)
}

fn print_usage() {
    println!(
        "jio-wallet-native {}\n\
         Usage:\n  \
         jio-wallet-native keygen [--devnet|--testnet|--mainnet] [--account <N>] [--index <N>] [--seed <64-HEX> | --phrase \"<33-WORDS>\"] [--password <PASS>] [--out <FILE>]\n  \
         jio-wallet-native open --wallet <FILE> --password <PASS> [--account <N>] [--index <N>]\n  \
         jio-wallet-native --version",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("jio-wallet-native {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_usage();
        return;
    }

    if args.iter().any(|a| a == "open") {
        let wallet_path = parse_string_flag(&args, "--wallet")
            .unwrap_or(None)
            .unwrap_or_else(|| {
                eprintln!("error: missing --wallet <FILE>");
                std::process::exit(1);
            });
        let password = parse_string_flag(&args, "--password")
            .unwrap_or(None)
            .unwrap_or_else(|| {
                eprintln!("error: missing --password <PASS>");
                std::process::exit(1);
            });
        let (meta, entropy) = match load_encrypted_wallet(&PathBuf::from(&wallet_path), &password) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("error unlocking wallet: {e}");
                std::process::exit(1);
            }
        };
        let account_index = parse_u32_flag(&args, "--account", meta.account_index).unwrap_or(meta.account_index);
        let address_index = parse_u32_flag(&args, "--index", meta.address_index).unwrap_or(meta.address_index);
        let prefix = if meta.network == "mainnet" {
            Prefix::Mainnet
        } else {
            Prefix::Testnet
        };
        let acct = derive_account_from_entropy(&entropy, "", account_index, address_index, prefix)
            .expect("derive account");
        println!("Name:    {}", meta.name);
        println!("Network: {}", meta.network);
        println!("Address: {}", acct.address().encode());
        return;
    }

    if args.iter().any(|a| a == "keygen" || a == "new") {
        let prefix = if args.iter().any(|a| a == "--mainnet") {
            Prefix::Mainnet
        } else {
            // Devnet and testnet both use the `jiotest:` address prefix.
            Prefix::Testnet
        };
        let network_label = if args.iter().any(|a| a == "--mainnet") {
            "mainnet"
        } else if args.iter().any(|a| a == "--testnet") {
            "testnet"
        } else {
            "devnet"
        };

        let account_index = match parse_u32_flag(&args, "--account", 0) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        };
        let address_index = match parse_u32_flag(&args, "--index", 0) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        };
        let entropy = match parse_string_flag(&args, "--phrase") {
            Ok(Some(phrase)) => match decode_recovery_phrase(&phrase) {
                Ok(bytes) => bytes,
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            },
            Ok(None) => match parse_string_flag(&args, "--seed") {
                Ok(Some(hex_str)) => match decode_entropy_hex(&hex_str) {
                    Ok(bytes) => bytes,
                    Err(e) => {
                        eprintln!("error: {e}");
                        std::process::exit(1);
                    }
                },
                Ok(None) => generate_entropy(),
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            },
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        };

        let seed = Seed::from_entropy(&entropy, "").expect("valid 32-byte seed");
        let acct = WalletAccount::from_master_seed(
            seed.as_bytes(),
            account_index,
            address_index,
            prefix,
        );
        let address = acct.address().encode();
        let entropy_hex = faster_hex::hex_string(&entropy);
        let phrase = encode_recovery_phrase(&entropy);

        if let Ok(Some(out_path)) = parse_string_flag(&args, "--out") {
            let path = PathBuf::from(&out_path);
            if let Ok(Some(password)) = parse_string_flag(&args, "--password") {
                let salt = generate_entropy();
                if let Err(e) = save_encrypted_wallet(
                    &path,
                    "default",
                    network_label,
                    &password,
                    salt,
                    &entropy,
                    account_index,
                    address_index,
                ) {
                    eprintln!("error saving encrypted wallet {}: {e}", path.display());
                    std::process::exit(1);
                }
            } else {
                let json = format!(
                    "{{\n  \"network\": \"{network_label}\",\n  \"address\": \"{address}\",\n  \"entropy_hex\": \"{entropy_hex}\",\n  \"phrase\": \"{phrase}\",\n  \"account_index\": {account_index},\n  \"address_index\": {address_index}\n}}\n"
                );
                if let Err(e) = fs::write(&path, json) {
                    eprintln!("error writing {}: {e}", path.display());
                    std::process::exit(1);
                }
            }
        }

        println!("Network: {network_label}");
        println!("Address: {address}");
        println!("Seed:    {entropy_hex}");
        println!("Phrase:  {phrase}");
        return;
    }

    print_usage();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keygen_generates_unique_entropy_and_devnet_address() {
        let e1 = generate_entropy();
        let e2 = generate_entropy();
        assert_ne!(e1, e2);

        let s1 = Seed::from_entropy(&e1, "").unwrap();
        let a1 = WalletAccount::from_master_seed(s1.as_bytes(), 0, 0, Prefix::Testnet);
        let addr1 = a1.address().encode();
        assert!(addr1.starts_with("jiotest:"));

        let a1_again = WalletAccount::from_master_seed(s1.as_bytes(), 0, 0, Prefix::Testnet);
        assert_eq!(addr1, a1_again.address().encode());
    }

    #[test]
    fn keygen_supports_mainnet_prefix() {
        let e = [0x24u8; 32];
        let s = Seed::from_entropy(&e, "").unwrap();
        let acct = WalletAccount::from_master_seed(s.as_bytes(), 0, 0, Prefix::Mainnet);
        assert!(acct.address().encode().starts_with("jio:"));
    }
}
