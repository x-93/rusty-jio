use std::io::{self, BufRead};
use std::path::Path;

use jio_addresses::{Address, Prefix};
use jio_bip32::Seed;
use jio_bip32::mnemonic::encode_recovery_phrase;
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
use jio_rpc_core::RpcApi;
use jio_rpc_core::model::{
    GetBalancesByAddressesRequest, GetUtxosByAddressesRequest, SubmitTransactionRequest,
};
use jio_wallet_core::WalletAccount;
use jio_wallet_core::storage::{
    derive_account_from_entropy, load_encrypted_wallet, save_encrypted_wallet,
};

fn random_bytes_32() -> Result<[u8; 32], String> {
    let mut out = [0u8; 32];
    getrandom::fill(&mut out).map_err(|e| format!("CSPRNG failure: {e}"))?;
    Ok(out)
}

fn resolve_password(arg: &str) -> Result<String, String> {
    if arg == "-" {
        let mut line = String::new();
        io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(|e| format!("failed to read password from stdin: {e}"))?;
        Ok(line.trim_end_matches(&['\r', '\n'][..]).to_string())
    } else {
        Ok(arg.to_string())
    }
}

pub fn handle_wallet_command(
    cmd: &str,
    rest: &[&str],
    rpc: Option<&dyn RpcApi>,
) -> Option<Result<String, String>> {
    match cmd {
        "address" => {
            let account_idx = rest
                .first()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            let address_idx = rest.get(1).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            let entropy = match random_bytes_32() {
                Ok(e) => e,
                Err(e) => return Some(Err(e)),
            };
            let seed = match Seed::from_entropy(&entropy, "") {
                Ok(s) => s,
                Err(e) => return Some(Err(e.to_string())),
            };
            let acct = WalletAccount::from_master_seed(
                seed.as_bytes(),
                account_idx,
                address_idx,
                Prefix::Testnet,
            );
            Some(Ok(acct.address().encode()))
        }
        "wallet" => Some(handle_wallet_subcommand(rest)),
        "balance" => {
            let Some(&addr) = rest.first() else {
                return Some(Err("usage: balance <ADDRESS>".into()));
            };
            let Some(client) = rpc else {
                return Some(Err("no RPC endpoint connected".into()));
            };
            Some(
                client
                    .get_balances_by_addresses(GetBalancesByAddressesRequest {
                        addresses: vec![addr.to_string()],
                    })
                    .map_err(|e| e.to_string())
                    .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string())),
            )
        }
        "utxos" => {
            let Some(&addr) = rest.first() else {
                return Some(Err("usage: utxos <ADDRESS>".into()));
            };
            let Some(client) = rpc else {
                return Some(Err("no RPC endpoint connected".into()));
            };
            Some(
                client
                    .get_utxos_by_addresses(GetUtxosByAddressesRequest {
                        addresses: vec![addr.to_string()],
                    })
                    .map_err(|e| e.to_string())
                    .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string())),
            )
        }
        "send" => Some(handle_send(rest, rpc)),
        _ => None,
    }
}

fn handle_wallet_subcommand(rest: &[&str]) -> Result<String, String> {
    let Some((&sub, args)) = rest.split_first() else {
        return Err("usage: wallet <create|open> ...".into());
    };
    match sub {
        "create" => {
            if args.len() < 2 {
                return Err(
                    "usage: wallet create <PATH> <PASSWORD> [devnet|testnet|mainnet]".into(),
                );
            }
            let path = Path::new(args[0]);
            let password = resolve_password(args[1])?;
            let network = args.get(2).copied().unwrap_or("devnet");
            let prefix = if network == "mainnet" {
                Prefix::Mainnet
            } else {
                Prefix::Testnet
            };
            let entropy = random_bytes_32()?;
            let salt = random_bytes_32()?;
            save_encrypted_wallet(path, "default", network, &password, salt, &entropy, 0, 0)
                .map_err(|e| e.to_string())?;
            let acct = derive_account_from_entropy(&entropy, "", 0, 0, prefix)
                .map_err(|e| e.to_string())?;
            let phrase = encode_recovery_phrase(&entropy);
            Ok(format!(
                "Created wallet at {}\nNetwork: {}\nAddress: {}\nPhrase:  {}",
                path.display(),
                network,
                acct.address().encode(),
                phrase
            ))
        }
        "open" => {
            if args.len() < 2 {
                return Err("usage: wallet open <PATH> <PASSWORD>".into());
            }
            let path = Path::new(args[0]);
            let password = resolve_password(args[1])?;
            let (meta, entropy) =
                load_encrypted_wallet(path, &password).map_err(|e| e.to_string())?;
            let prefix = if meta.network == "mainnet" {
                Prefix::Mainnet
            } else {
                Prefix::Testnet
            };
            let acct = derive_account_from_entropy(
                &entropy,
                "",
                meta.account_index,
                meta.address_index,
                prefix,
            )
            .map_err(|e| e.to_string())?;
            Ok(format!(
                "Name:    {}\nNetwork: {}\nAddress: {}",
                meta.name,
                meta.network,
                acct.address().encode()
            ))
        }
        other => Err(format!("unknown wallet subcommand: {other}")),
    }
}

fn handle_send(rest: &[&str], rpc: Option<&dyn RpcApi>) -> Result<String, String> {
    if rest.len() < 4 {
        return Err(
            "usage: send <WALLET_PATH> <PASSWORD> <TO_ADDR> <AMOUNT_SOMPI> [FEE_SOMPI]".into(),
        );
    }
    let client = rpc.ok_or("no RPC endpoint connected")?;
    let wallet_path = Path::new(rest[0]);
    let password = resolve_password(rest[1])?;
    let to_addr = rest[2];
    let amount: u64 = rest[3]
        .parse()
        .map_err(|_| format!("invalid amount: {}", rest[3]))?;
    let fee: u64 = rest
        .get(4)
        .map(|s| s.parse::<u64>())
        .transpose()
        .map_err(|_| "invalid fee".to_string())?
        .unwrap_or(1_000);

    let (meta, entropy) =
        load_encrypted_wallet(wallet_path, &password).map_err(|e| e.to_string())?;
    let prefix = if meta.network == "mainnet" {
        Prefix::Mainnet
    } else {
        Prefix::Testnet
    };
    let acct =
        derive_account_from_entropy(&entropy, "", meta.account_index, meta.address_index, prefix)
            .map_err(|e| e.to_string())?;

    let from_addr = acct.address().encode();
    let utxo_resp = client
        .get_utxos_by_addresses(GetUtxosByAddressesRequest {
            addresses: vec![from_addr],
        })
        .map_err(|e| e.to_string())?;

    let utxos: Vec<(TransactionOutpoint, UtxoEntry)> = utxo_resp
        .entries
        .into_iter()
        .map(|e| {
            (
                e.outpoint,
                UtxoEntry::new(
                    e.utxo_entry.amount,
                    ScriptPublicKey::new(0, e.utxo_entry.script_public_key),
                    e.utxo_entry.block_daa_score,
                    e.utxo_entry.is_coinbase,
                ),
            )
        })
        .collect();

    let recipient = Address::decode(to_addr)?;
    let recipient_spk = ScriptPublicKey::new(0, recipient.payload);
    let (tx, mass) = acct
        .build_and_sign_tx(&utxos, recipient_spk, amount, fee)
        .map_err(|e| e.to_string())?;
    let submit_resp = client
        .submit_transaction(SubmitTransactionRequest {
            transaction: tx,
            allow_orphan: false,
        })
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "Submitted tx {} (mass={mass})",
        submit_resp.transaction_id
    ))
}
