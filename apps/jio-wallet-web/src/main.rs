//! User-friendly Web Wallet UI + HTTP/wRPC server for `rusty-jio`.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use jio_addresses::{Address, Prefix};
use jio_bip32::mnemonic::{decode_recovery_phrase, encode_recovery_phrase};
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
use jio_rpc_core::RpcApi;
use jio_rpc_core::model::{
    GetBalancesByAddressesRequest, GetBlocksRequest, GetTransactionRequest,
    GetTransactionsByAddressesRequest, GetUtxosByAddressesRequest, SubmitTransactionRequest,
};
use jio_wallet_core::storage::{
    derive_account_from_entropy, load_encrypted_wallet, save_encrypted_wallet,
};
use jio_wrpc_client::WrpcClient;
use jio_wrpc_server::WrpcEncoding;
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

const INDEX_HTML: &str = include_str!("index.html");

#[derive(Clone, Default)]
struct ActiveWallet {
    name: String,
    network: String,
    entropy: [u8; 32],
    account_index: u32,
    address_index: u32,
    address: String,
}

impl Drop for ActiveWallet {
    fn drop(&mut self) {
        self.entropy.zeroize();
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RdSchedule {
    id: u64,
    name: String,
    to_address: String,
    amount_sompi: u64,
    interval_secs: u64,
    max_installments: u64,
    completed_count: u64,
    active: bool,
    last_run_ms: u64,
    next_run_ms: u64,
    last_tx_id: Option<String>,
    last_error: Option<String>,
}

struct AppState {
    rpc_addr: SocketAddr,
    explorer_url: String,
    active: RwLock<Option<ActiveWallet>>,
    recent_sent: RwLock<Vec<TxHistoryView>>,
    tx_cache: RwLock<std::collections::HashMap<String, std::collections::HashMap<String, TxHistoryView>>>,
    rd_schedules: RwLock<Vec<RdSchedule>>,
    next_rd_id: RwLock<u64>,
    pending_spent: RwLock<std::collections::HashSet<(String, u32)>>,
}

impl AppState {
    fn client(&self) -> WrpcClient {
        WrpcClient::new(self.rpc_addr, WrpcEncoding::Json)
    }
}

fn generate_entropy() -> [u8; 32] {
    let mut out = [0u8; 32];
    for (i, chunk) in out.chunks_exact_mut(8).enumerate() {
        let mut h = RandomState::new().build_hasher();
        h.write_usize(i);
        h.write_u32(std::process::id());
        if let Ok(d) = SystemTime::now().duration_since(UNIX_EPOCH) {
            h.write_u128(d.as_nanos());
        }
        chunk.copy_from_slice(&h.finish().to_le_bytes());
    }
    out
}

fn prefix_for_network(network: &str) -> Prefix {
    if network.eq_ignore_ascii_case("mainnet") || network.eq_ignore_ascii_case("jio-mainnet") {
        Prefix::Mainnet
    } else {
        Prefix::Testnet
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateWalletReq {
    name: Option<String>,
    network: Option<String>,
    password: Option<String>,
    save_path: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenWalletReq {
    wallet_path: String,
    password: String,
    account_index: Option<u32>,
    address_index: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportWalletReq {
    phrase: Option<String>,
    seed_hex: Option<String>,
    network: Option<String>,
    account_index: Option<u32>,
    address_index: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeriveReq {
    account_index: u32,
    address_index: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendReq {
    to_address: String,
    amount_sompi: u64,
    fee_sompi: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateRdReq {
    name: Option<String>,
    to_address: String,
    amount_sompi: u64,
    interval_secs: u64,
    max_installments: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToggleRdReq {
    id: u64,
    active: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeleteRdReq {
    id: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunNowRdReq {
    id: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SplitUtxosReq {
    count: usize,
    amount_per_output_sompi: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BulkSendReq {
    to_address: String,
    count: usize,
    amount_per_tx_sompi: u64,
}

fn execute_send(
    state: &AppState,
    to_address: &str,
    amount_sompi: u64,
    fee_sompi: Option<u64>,
) -> Result<(String, u64), (String, String)> {
    let recipient = Address::decode(to_address.trim())
        .map_err(|e| ("400 Bad Request".to_string(), format!("invalid recipient: {e}")))?;
    let (acct, from_addr) = {
        let guard = state.active.read().unwrap();
        let Some(w) = guard.as_ref() else {
            return Err(("401 Unauthorized".to_string(), "no wallet unlocked".to_string()));
        };
        let prefix = prefix_for_network(&w.network);
        let acct = derive_account_from_entropy(
            &w.entropy,
            "",
            w.account_index,
            w.address_index,
            prefix,
        )
        .map_err(|e| ("500 Internal Server Error".to_string(), e.to_string()))?;
        (acct, w.address.clone())
    };

    let client = state.client();
    let utxo_resp = client
        .get_utxos_by_addresses(GetUtxosByAddressesRequest {
            addresses: vec![from_addr],
        })
        .map_err(|e| ("502 Bad Gateway".to_string(), e.to_string()))?;

    let virtual_daa_score = client
        .get_block_dag_info()
        .map(|d| d.virtual_daa_score)
        .unwrap_or(0);
    const COINBASE_MATURITY: u64 = 100;

    let current_outpoints: std::collections::HashSet<(String, u32)> = utxo_resp
        .entries
        .iter()
        .map(|e| (e.outpoint.transaction_id.to_string(), e.outpoint.index))
        .collect();
    // Prune outpoints that are no longer in the confirmed UTXO set.
    {
        let mut ps = state.pending_spent.write().unwrap();
        ps.retain(|op| current_outpoints.contains(op));
    }

    let mut utxos: Vec<(TransactionOutpoint, UtxoEntry)> = {
        let ps = state.pending_spent.read().unwrap();
        utxo_resp
            .entries
            .into_iter()
            .filter(|e| {
                let key = (e.outpoint.transaction_id.to_string(), e.outpoint.index);
                !ps.contains(&key)
                    && (!e.utxo_entry.is_coinbase
                        || virtual_daa_score.saturating_add(1)
                            >= e.utxo_entry.block_daa_score.saturating_add(COINBASE_MATURITY))
            })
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
            .collect()
    };
    if utxos.is_empty() {
        return Err((
            "400 Bad Request".to_string(),
            "no free spendable UTXOs (wait for pending mempool tx or 100-block coinbase maturity)"
                .to_string(),
        ));
    }

    let initial_fee = fee_sompi.unwrap_or(10_000);
    let min_single_need = amount_sompi.saturating_add(initial_fee);
    // Best-fit: if a single UTXO covers amount + fee, pick the smallest such UTXO first
    // so large UTXOs remain available and input count stays 1; otherwise use largest-first.
    if let Some((best_idx, _)) = utxos
        .iter()
        .enumerate()
        .filter(|(_, (_, e))| e.amount >= min_single_need)
        .min_by_key(|(_, (_, e))| e.amount)
    {
        utxos.swap(0, best_idx);
    } else {
        utxos.sort_by(|(_, a), (_, b)| b.amount.cmp(&a.amount));
    }

    let mut fee = fee_sompi.unwrap_or(10_000);
    let recipient_spk = ScriptPublicKey::new(0, recipient.payload);
    let (mut tx, mut mass) = acct
        .build_and_sign_tx(&utxos, recipient_spk.clone(), amount_sompi, fee)
        .map_err(|e| ("400 Bad Request".to_string(), e.to_string()))?;
    if fee_sompi.is_none() {
        for _ in 0..4 {
            let compute_mass = jio_consensus_core::mass::calc_tx_compute_mass(&tx);
            let required_fee = mass.max(compute_mass).saturating_add(100);
            if fee >= required_fee {
                break;
            }
            fee = required_fee;
            let next = acct
                .build_and_sign_tx(&utxos, recipient_spk.clone(), amount_sompi, fee)
                .map_err(|e| ("400 Bad Request".to_string(), e.to_string()))?;
            tx = next.0;
            mass = next.1;
        }
    }

    let used_outpoints: Vec<(String, u32)> = tx
        .inputs
        .iter()
        .map(|inp| {
            (
                inp.previous_outpoint.transaction_id.to_string(),
                inp.previous_outpoint.index,
            )
        })
        .collect();

    let resp = client
        .submit_transaction(SubmitTransactionRequest {
            transaction: tx,
            allow_orphan: false,
        })
        .map_err(|e| ("502 Bad Gateway".to_string(), e.to_string()))?;

    {
        let mut ps = state.pending_spent.write().unwrap();
        for op in used_outpoints {
            ps.insert(op);
        }
    }

    let tx_id = resp.transaction_id.to_string();
    state.recent_sent.write().unwrap().push(TxHistoryView {
        tx_id: tx_id.clone(),
        block_daa_score: 0,
        block_hash: String::new(),
        confirmations: 0,
        kind: "sent".to_string(),
        amount_sompi,
        counterparty: to_address.trim().to_string(),
        status: "pending".to_string(),
    });
    Ok((tx_id, mass))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UtxoView {
    tx_id: String,
    index: u32,
    amount_sompi: u64,
    block_daa_score: u64,
    is_coinbase: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TxHistoryView {
    tx_id: String,
    block_daa_score: u64,
    block_hash: String,
    confirmations: u64,
    kind: String,
    amount_sompi: u64,
    counterparty: String,
    status: String,
}

fn send_http(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn send_json<T: Serialize>(stream: &mut TcpStream, status: &str, val: &T) {
    let body = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    let _ = send_http(stream, status, "application/json; charset=utf-8", &body);
}

fn send_err(stream: &mut TcpStream, status: &str, msg: impl Into<String>) {
    send_json(
        stream,
        status,
        &serde_json::json!({ "error": msg.into() }),
    );
}

fn read_http_request(stream: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut req_line = String::new();
    if reader.read_line(&mut req_line).ok()? == 0 {
        return None;
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();

    let mut content_len: usize = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':')
            && k.eq_ignore_ascii_case("content-length")
        {
            content_len = v.trim().parse::<usize>().unwrap_or(0);
        }
    }

    let mut body = vec![0u8; content_len.min(1024 * 1024)];
    if !body.is_empty() {
        reader.read_exact(&mut body).ok()?;
    }
    Some((method, path, body))
}

fn handle_client(mut stream: TcpStream, state: Arc<AppState>) {
    let Some((method, path, body)) = read_http_request(&mut stream) else {
        return;
    };

    if method == "OPTIONS" {
        let _ = send_http(&mut stream, "204 No Content", "text/plain", b"");
        return;
    }

    if method == "GET" && (path == "/" || path == "/index.html") {
        let _ = send_http(
            &mut stream,
            "200 OK",
            "text/html; charset=utf-8",
            INDEX_HTML.as_bytes(),
        );
        return;
    }

    if method == "GET" && path == "/api/status" {
        let client = state.client();
        let (connected, node_network, virtual_daa_score, is_synced, is_utxo_indexed) =
            match (client.get_info(), client.get_block_dag_info()) {
                (Ok(info), Ok(dag)) => (
                    true,
                    dag.network_name,
                    dag.virtual_daa_score,
                    info.is_synced,
                    info.is_utxo_indexed,
                ),
                _ => (false, String::new(), 0, false, false),
            };
        let guard = state.active.read().unwrap();
        let wallet_json = guard.as_ref().map(|w| {
            serde_json::json!({
                "name": w.name,
                "network": w.network,
                "address": w.address,
                "accountIndex": w.account_index,
                "addressIndex": w.address_index,
            })
        });
        send_json(
            &mut stream,
            "200 OK",
            &serde_json::json!({
                "connected": connected,
                "rpcAddr": state.rpc_addr.to_string(),
                "explorerUrl": state.explorer_url,
                "nodeNetwork": node_network,
                "virtualDaaScore": virtual_daa_score,
                "isSynced": is_synced,
                "isUtxoIndexed": is_utxo_indexed,
                "unlocked": guard.is_some(),
                "wallet": wallet_json,
            }),
        );
        return;
    }

    if method == "POST" && path == "/api/wallet/create" {
        let Ok(req) = serde_json::from_slice::<CreateWalletReq>(&body) else {
            send_err(&mut stream, "400 Bad Request", "invalid JSON body");
            return;
        };
        let name = req
            .name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "default".to_string());
        let network = req
            .network
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "devnet".to_string());
        let prefix = prefix_for_network(&network);
        let entropy = generate_entropy();
        let acct = match derive_account_from_entropy(&entropy, "", 0, 0, prefix) {
            Ok(a) => a,
            Err(e) => {
                send_err(&mut stream, "500 Internal Server Error", e.to_string());
                return;
            }
        };
        let address = acct.address().encode();
        let entropy_hex = faster_hex::hex_string(&entropy);
        let phrase = encode_recovery_phrase(&entropy);

        let mut saved_path: Option<String> = None;
        if let Some(save_path) = req.save_path.filter(|s| !s.trim().is_empty()) {
            let password = req.password.unwrap_or_default();
            if password.is_empty() {
                send_err(
                    &mut stream,
                    "400 Bad Request",
                    "password is required when saving an encrypted wallet file",
                );
                return;
            }
            let salt = generate_entropy();
            if let Err(e) = save_encrypted_wallet(
                &PathBuf::from(&save_path),
                &name,
                &network,
                &password,
                salt,
                &entropy,
                0,
                0,
            ) {
                send_err(&mut stream, "500 Internal Server Error", e.to_string());
                return;
            }
            saved_path = Some(save_path);
        }

        *state.active.write().unwrap() = Some(ActiveWallet {
            name: name.clone(),
            network: network.clone(),
            entropy,
            account_index: 0,
            address_index: 0,
            address: address.clone(),
        });

        send_json(
            &mut stream,
            "200 OK",
            &serde_json::json!({
                "name": name,
                "network": network,
                "address": address,
                "entropyHex": entropy_hex,
                "phrase": phrase,
                "savedPath": saved_path,
            }),
        );
        return;
    }

    if method == "POST" && path == "/api/wallet/open" {
        let Ok(req) = serde_json::from_slice::<OpenWalletReq>(&body) else {
            send_err(&mut stream, "400 Bad Request", "invalid JSON body");
            return;
        };
        let (meta, entropy) =
            match load_encrypted_wallet(&PathBuf::from(req.wallet_path.trim()), &req.password) {
                Ok(v) => v,
                Err(e) => {
                    send_err(&mut stream, "400 Bad Request", e.to_string());
                    return;
                }
            };
        let account_index = req.account_index.unwrap_or(meta.account_index);
        let address_index = req.address_index.unwrap_or(meta.address_index);
        let prefix = prefix_for_network(&meta.network);
        let acct = match derive_account_from_entropy(
            &entropy,
            "",
            account_index,
            address_index,
            prefix,
        ) {
            Ok(a) => a,
            Err(e) => {
                send_err(&mut stream, "500 Internal Server Error", e.to_string());
                return;
            }
        };
        let address = acct.address().encode();
        *state.active.write().unwrap() = Some(ActiveWallet {
            name: meta.name.clone(),
            network: meta.network.clone(),
            entropy,
            account_index,
            address_index,
            address: address.clone(),
        });
        send_json(
            &mut stream,
            "200 OK",
            &serde_json::json!({
                "name": meta.name,
                "network": meta.network,
                "address": address,
                "accountIndex": account_index,
                "addressIndex": address_index,
            }),
        );
        return;
    }

    if method == "POST" && path == "/api/wallet/import" {
        let Ok(req) = serde_json::from_slice::<ImportWalletReq>(&body) else {
            send_err(&mut stream, "400 Bad Request", "invalid JSON body");
            return;
        };
        let entropy: [u8; 32] = if let Some(phrase) = req.phrase.filter(|s| !s.trim().is_empty()) {
            match decode_recovery_phrase(&phrase) {
                Ok(e) => e,
                Err(e) => {
                    send_err(&mut stream, "400 Bad Request", e.to_string());
                    return;
                }
            }
        } else if let Some(seed_hex) = req.seed_hex.filter(|s| !s.trim().is_empty()) {
            let clean = seed_hex.trim();
            if clean.len() != 64 {
                send_err(&mut stream, "400 Bad Request", "seedHex must be 64 hex chars");
                return;
            }
            let mut out = [0u8; 32];
            if let Err(e) = faster_hex::hex_decode(clean.as_bytes(), &mut out) {
                send_err(&mut stream, "400 Bad Request", format!("invalid hex: {e}"));
                return;
            }
            out
        } else {
            send_err(&mut stream, "400 Bad Request", "provide phrase or seedHex");
            return;
        };

        let network = req.network.unwrap_or_else(|| "devnet".to_string());
        let account_index = req.account_index.unwrap_or(0);
        let address_index = req.address_index.unwrap_or(0);
        let prefix = prefix_for_network(&network);
        let acct = match derive_account_from_entropy(
            &entropy,
            "",
            account_index,
            address_index,
            prefix,
        ) {
            Ok(a) => a,
            Err(e) => {
                send_err(&mut stream, "500 Internal Server Error", e.to_string());
                return;
            }
        };
        let address = acct.address().encode();
        let phrase = encode_recovery_phrase(&entropy);
        let entropy_hex = faster_hex::hex_string(&entropy);

        *state.active.write().unwrap() = Some(ActiveWallet {
            name: "imported".to_string(),
            network: network.clone(),
            entropy,
            account_index,
            address_index,
            address: address.clone(),
        });

        send_json(
            &mut stream,
            "200 OK",
            &serde_json::json!({
                "network": network,
                "address": address,
                "entropyHex": entropy_hex,
                "phrase": phrase,
                "accountIndex": account_index,
                "addressIndex": address_index,
            }),
        );
        return;
    }

    if method == "POST" && path == "/api/wallet/derive" {
        let Ok(req) = serde_json::from_slice::<DeriveReq>(&body) else {
            send_err(&mut stream, "400 Bad Request", "invalid JSON body");
            return;
        };
        let mut guard = state.active.write().unwrap();
        let Some(w) = guard.as_mut() else {
            send_err(&mut stream, "401 Unauthorized", "no wallet unlocked");
            return;
        };
        let prefix = prefix_for_network(&w.network);
        let acct = match derive_account_from_entropy(
            &w.entropy,
            "",
            req.account_index,
            req.address_index,
            prefix,
        ) {
            Ok(a) => a,
            Err(e) => {
                send_err(&mut stream, "500 Internal Server Error", e.to_string());
                return;
            }
        };
        w.account_index = req.account_index;
        w.address_index = req.address_index;
        w.address = acct.address().encode();
        send_json(
            &mut stream,
            "200 OK",
            &serde_json::json!({
                "address": w.address,
                "accountIndex": w.account_index,
                "addressIndex": w.address_index,
            }),
        );
        return;
    }

    if method == "POST" && path == "/api/wallet/lock" {
        *state.active.write().unwrap() = None;
        send_json(&mut stream, "200 OK", &serde_json::json!({ "locked": true }));
        return;
    }

    if method == "GET" && path == "/api/wallet/overview" {
        let (address, my_prefix, my_payload) = {
            let guard = state.active.read().unwrap();
            match guard.as_ref() {
                Some(w) => {
                    let decoded = Address::decode(&w.address).ok();
                    let payload = decoded.as_ref().map(|a| a.payload.clone()).unwrap_or_default();
                    (w.address.clone(), prefix_for_network(&w.network), payload)
                }
                None => {
                    send_err(&mut stream, "401 Unauthorized", "no wallet unlocked");
                    return;
                }
            }
        };
        let client = state.client();
        let virtual_daa_score = client
            .get_block_dag_info()
            .map(|d| d.virtual_daa_score)
            .unwrap_or(0);
        let balance_sompi = client
            .get_balances_by_addresses(GetBalancesByAddressesRequest {
                addresses: vec![address.clone()],
            })
            .ok()
            .and_then(|r| r.entries.into_iter().next())
            .map(|e| e.balance)
            .unwrap_or(0);

        const COINBASE_MATURITY: u64 = 100;
        const MAX_INPUTS_PER_TX: usize = 70;
        const EST_MASS_PER_INPUT: u64 = 6_400;
        const BASE_TX_MASS: u64 = 400;
        let mut spendable_sompi = 0_u64;
        let mut immature_sompi = 0_u64;
        let mut mature_amounts: Vec<u64> = Vec::new();
        let utxos: Vec<UtxoView> = client
            .get_utxos_by_addresses(GetUtxosByAddressesRequest {
                addresses: vec![address.clone()],
            })
            .map(|r| {
                r.entries
                    .into_iter()
                    .map(|e| {
                        let is_mature = !e.utxo_entry.is_coinbase
                            || virtual_daa_score.saturating_add(1)
                                >= e.utxo_entry.block_daa_score.saturating_add(COINBASE_MATURITY);
                        if is_mature {
                            spendable_sompi = spendable_sompi.saturating_add(e.utxo_entry.amount);
                            mature_amounts.push(e.utxo_entry.amount);
                        } else {
                            immature_sompi = immature_sompi.saturating_add(e.utxo_entry.amount);
                        }
                        UtxoView {
                            tx_id: e.outpoint.transaction_id.to_string(),
                            index: e.outpoint.index,
                            amount_sompi: e.utxo_entry.amount,
                            block_daa_score: e.utxo_entry.block_daa_score,
                            is_coinbase: e.utxo_entry.is_coinbase,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        mature_amounts.sort_unstable_by(|a, b| b.cmp(a));
        let top_utxos: Vec<u64> = mature_amounts.into_iter().take(MAX_INPUTS_PER_TX).collect();
        let max_tx_gross: u64 = top_utxos.iter().copied().sum();
        let max_tx_est_fee: u64 = BASE_TX_MASS + (top_utxos.len() as u64) * EST_MASS_PER_INPUT;
        let max_single_tx_sompi: u64 = max_tx_gross.saturating_sub(max_tx_est_fee);

        let classify_tx = |tx: &jio_consensus_core::tx::Transaction,
                           tx_id: String,
                           block_daa_score: u64,
                           block_hash: String,
                           status: &str|
         -> Option<TxHistoryView> {
            let mut to_me = 0_u64;
            let mut to_other = 0_u64;
            let mut other_addr = String::new();
            for out in &tx.outputs {
                if out.script_public_key.script() == my_payload.as_slice() {
                    to_me = to_me.saturating_add(out.value);
                } else {
                    to_other = to_other.saturating_add(out.value);
                    if other_addr.is_empty() {
                        other_addr = Address {
                            prefix: my_prefix,
                            version: jio_addresses::Version::PubKeyHashPQ,
                            payload: out.script_public_key.script().to_vec(),
                        }
                        .encode();
                    }
                }
            }
            let confirmations = if status == "confirmed" && virtual_daa_score >= block_daa_score {
                virtual_daa_score.saturating_sub(block_daa_score)
            } else {
                0
            };
            if tx.is_coinbase() {
                if to_me == 0 {
                    return None;
                }
                return Some(TxHistoryView {
                    tx_id,
                    block_daa_score,
                    block_hash,
                    confirmations,
                    kind: "coinbase".to_string(),
                    amount_sompi: to_me,
                    counterparty: "Block Reward".to_string(),
                    status: status.to_string(),
                });
            }
            if to_other > 0 {
                Some(TxHistoryView {
                    tx_id,
                    block_daa_score,
                    block_hash,
                    confirmations,
                    kind: "sent".to_string(),
                    amount_sompi: to_other,
                    counterparty: other_addr,
                    status: status.to_string(),
                })
            } else if to_me > 0 {
                Some(TxHistoryView {
                    tx_id,
                    block_daa_score,
                    block_hash,
                    confirmations,
                    kind: "received".to_string(),
                    amount_sompi: to_me,
                    counterparty: "Incoming Transfer".to_string(),
                    status: status.to_string(),
                })
            } else {
                None
            }
        };

        let mut all_map: std::collections::HashMap<String, TxHistoryView> =
            std::collections::HashMap::new();

        // 0. Seed from per-address confirmed cache and refresh confirmations
        {
            let cache = state.tx_cache.read().unwrap();
            if let Some(addr_cache) = cache.get(&address) {
                for (tx_id, view) in addr_cache {
                    let mut v = view.clone();
                    if v.status == "confirmed" && virtual_daa_score >= v.block_daa_score {
                        v.confirmations = virtual_daa_score.saturating_sub(v.block_daa_score);
                    }
                    all_map.insert(tx_id.clone(), v);
                }
            }
        }

        // 1. Pending mempool transactions
        if let Ok(mp) = client.get_mempool_entries() {
            for entry in mp.entries {
                let tx_id = entry.transaction_id.to_string();
                if let Some(tx) = client
                    .get_transaction(GetTransactionRequest {
                        transaction_id: entry.transaction_id,
                    })
                    .ok()
                    .and_then(|r| r.transaction)
                    && let Some(view) =
                        classify_tx(&tx, tx_id.clone(), 0, String::new(), "pending")
                {
                    all_map.insert(tx_id, view);
                }
            }
        }

        // 2. Recent chain blocks (captures all Sent/Received/Coinbase even without change output)
        if let Ok(blk_resp) = client.get_blocks(GetBlocksRequest {
            low_hash: None,
            include_blocks: true,
            include_transactions: true,
        }) {
            for (b_hash, b_res) in blk_resp
                .block_hashes
                .into_iter()
                .zip(blk_resp.blocks.into_iter())
            {
                if let Some(blk) = b_res.block {
                    let b_hash_str = b_hash.to_string();
                    let daa = blk.header.daa_score;
                    for tx in &blk.transactions {
                        let tx_id = jio_consensus_core::hashing::tx::id(tx).to_string();
                        if !all_map.contains_key(&tx_id)
                            && let Some(view) =
                                classify_tx(tx, tx_id.clone(), daa, b_hash_str.clone(), "confirmed")
                        {
                            all_map.insert(tx_id, view);
                        }
                    }
                }
            }
        }

        // 3. UTXO-indexed address history
        if let Ok(hist) = client.get_transactions_by_addresses(GetTransactionsByAddressesRequest {
            addresses: vec![address.clone()],
            limit: 50,
            offset: 0,
        }) {
            for e in hist.entries {
                let tx_id = e.transaction_id.to_string();
                if all_map.contains_key(&tx_id) {
                    continue;
                }
                if let Ok(gt) = client.get_transaction(GetTransactionRequest {
                    transaction_id: e.transaction_id,
                }) && let Some(tx) = gt.transaction
                {
                    let bh = gt.block_hash.map(|h| h.to_string()).unwrap_or_default();
                    let daa = gt.block_daa_score.unwrap_or(e.block_daa_score);
                    let st = if gt.is_in_mempool { "pending" } else { "confirmed" };
                    if let Some(view) = classify_tx(&tx, tx_id.clone(), daa, bh, st) {
                        all_map.insert(tx_id, view);
                    }
                } else {
                    all_map.insert(
                        tx_id.clone(),
                        TxHistoryView {
                            tx_id,
                            block_daa_score: e.block_daa_score,
                            block_hash: String::new(),
                            confirmations: virtual_daa_score.saturating_sub(e.block_daa_score),
                            kind: "received".to_string(),
                            amount_sompi: 0,
                            counterparty: "Historical".to_string(),
                            status: "confirmed".to_string(),
                        },
                    );
                }
            }
        }

        // 4. Locally recorded sent transactions (check live status via get_transaction)
        {
            let mut sent_list = state.recent_sent.write().unwrap();
            for s in sent_list.iter_mut() {
                if let Some(existing) = all_map.get(&s.tx_id) {
                    *s = existing.clone();
                    continue;
                }
                if let Ok(tx_hash) = s.tx_id.parse()
                    && let Ok(gt) = client.get_transaction(GetTransactionRequest {
                        transaction_id: tx_hash,
                    })
                    && gt.transaction.is_some()
                {
                    if gt.is_in_mempool {
                        s.status = "pending".to_string();
                        s.confirmations = 0;
                    } else {
                        let daa = gt.block_daa_score.unwrap_or(0);
                        s.status = "confirmed".to_string();
                        s.block_daa_score = daa;
                        s.block_hash = gt.block_hash.map(|h| h.to_string()).unwrap_or_default();
                        s.confirmations = virtual_daa_score.saturating_sub(daa);
                    }
                }
                all_map.insert(s.tx_id.clone(), s.clone());
            }
        }

        // Persist confirmed transactions into per-address cache so history never disappears
        {
            let mut cache = state.tx_cache.write().unwrap();
            let addr_cache = cache.entry(address.clone()).or_default();
            for (tx_id, view) in &all_map {
                if view.status == "confirmed" {
                    addr_cache.insert(tx_id.clone(), view.clone());
                }
            }
        }

        let mut all_transactions: Vec<TxHistoryView> = all_map.into_values().collect();
        all_transactions.sort_by(|a, b| {
            let a_pend = a.status == "pending";
            let b_pend = b.status == "pending";
            b_pend
                .cmp(&a_pend)
                .then_with(|| b.block_daa_score.cmp(&a.block_daa_score))
        });

        let user_transactions: Vec<TxHistoryView> = all_transactions
            .iter()
            .filter(|t| t.kind != "coinbase")
            .cloned()
            .collect();
        let coinbase_transactions: Vec<TxHistoryView> = all_transactions
            .iter()
            .filter(|t| t.kind == "coinbase")
            .cloned()
            .collect();

        let normal_feerate = client
            .get_fee_estimate()
            .ok()
            .and_then(|f| f.estimate.normal_buckets.first().map(|b| b.feerate))
            .unwrap_or(1);

        send_json(
            &mut stream,
            "200 OK",
            &serde_json::json!({
                "address": address,
                "balanceSompi": balance_sompi,
                "spendableSompi": spendable_sompi,
                "immatureSompi": immature_sompi,
                "maxSingleTxSompi": max_single_tx_sompi,
                "coinbaseMaturity": COINBASE_MATURITY,
                "virtualDaaScore": virtual_daa_score,
                "utxos": utxos,
                "allTransactions": all_transactions,
                "userTransactions": user_transactions,
                "coinbaseTransactions": coinbase_transactions,
                "normalFeerate": normal_feerate,
            }),
        );
        return;
    }

    if method == "GET" && path == "/api/wallet/rd" {
        let schedules = state.rd_schedules.read().unwrap().clone();
        send_json(
            &mut stream,
            "200 OK",
            &serde_json::json!({
                "nowMs": now_ms(),
                "schedules": schedules,
            }),
        );
        return;
    }

    if method == "POST" && path == "/api/wallet/rd/create" {
        let Ok(req) = serde_json::from_slice::<CreateRdReq>(&body) else {
            send_err(&mut stream, "400 Bad Request", "invalid JSON body");
            return;
        };
        if Address::decode(req.to_address.trim()).is_err() {
            send_err(&mut stream, "400 Bad Request", "invalid recipient address");
            return;
        }
        if req.amount_sompi == 0 || req.interval_secs < 5 {
            send_err(
                &mut stream,
                "400 Bad Request",
                "amount must be > 0 and interval >= 5 seconds",
            );
            return;
        }
        let id = {
            let mut next = state.next_rd_id.write().unwrap();
            let cur = *next;
            *next += 1;
            cur
        };
        let now = now_ms();
        let sched = RdSchedule {
            id,
            name: req
                .name
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("RD Plan #{id}")),
            to_address: req.to_address.trim().to_string(),
            amount_sompi: req.amount_sompi,
            interval_secs: req.interval_secs,
            max_installments: req.max_installments.unwrap_or(0),
            completed_count: 0,
            active: true,
            last_run_ms: 0,
            next_run_ms: now.saturating_add(req.interval_secs.saturating_mul(1000)),
            last_tx_id: None,
            last_error: None,
        };
        state.rd_schedules.write().unwrap().push(sched.clone());
        send_json(&mut stream, "200 OK", &sched);
        return;
    }

    if method == "POST" && path == "/api/wallet/rd/toggle" {
        let Ok(req) = serde_json::from_slice::<ToggleRdReq>(&body) else {
            send_err(&mut stream, "400 Bad Request", "invalid JSON body");
            return;
        };
        let mut guard = state.rd_schedules.write().unwrap();
        let Some(sched) = guard.iter_mut().find(|s| s.id == req.id) else {
            send_err(&mut stream, "404 Not Found", "schedule not found");
            return;
        };
        sched.active = req.active;
        if req.active {
            sched.next_run_ms = now_ms().saturating_add(sched.interval_secs.saturating_mul(1000));
            sched.last_error = None;
        }
        send_json(&mut stream, "200 OK", sched);
        return;
    }

    if method == "POST" && path == "/api/wallet/rd/delete" {
        let Ok(req) = serde_json::from_slice::<DeleteRdReq>(&body) else {
            send_err(&mut stream, "400 Bad Request", "invalid JSON body");
            return;
        };
        let mut guard = state.rd_schedules.write().unwrap();
        guard.retain(|s| s.id != req.id);
        send_json(&mut stream, "200 OK", &serde_json::json!({ "deleted": req.id }));
        return;
    }

    if method == "POST" && path == "/api/wallet/rd/run-now" {
        let Ok(req) = serde_json::from_slice::<RunNowRdReq>(&body) else {
            send_err(&mut stream, "400 Bad Request", "invalid JSON body");
            return;
        };
        let target = {
            let guard = state.rd_schedules.read().unwrap();
            guard
                .iter()
                .find(|s| s.id == req.id)
                .map(|s| (s.to_address.clone(), s.amount_sompi))
        };
        let Some((to_addr, amt)) = target else {
            send_err(&mut stream, "404 Not Found", "schedule not found");
            return;
        };
        let now = now_ms();
        let res = execute_send(&state, &to_addr, amt, None);
        let mut guard = state.rd_schedules.write().unwrap();
        if let Some(sched) = guard.iter_mut().find(|s| s.id == req.id) {
            sched.last_run_ms = now;
            sched.next_run_ms = now.saturating_add(sched.interval_secs.saturating_mul(1000));
            match res {
                Ok((tx_id, _)) => {
                    sched.completed_count += 1;
                    sched.last_tx_id = Some(tx_id);
                    sched.last_error = None;
                    if sched.max_installments > 0 && sched.completed_count >= sched.max_installments
                    {
                        sched.active = false;
                    }
                    send_json(&mut stream, "200 OK", sched);
                }
                Err((status, msg)) => {
                    sched.last_error = Some(msg.clone());
                    send_err(&mut stream, &status, msg);
                }
            }
        }
        return;
    }

    if method == "POST" && path == "/api/wallet/split" {
        let Ok(req) = serde_json::from_slice::<SplitUtxosReq>(&body) else {
            send_err(&mut stream, "400 Bad Request", "invalid JSON body");
            return;
        };
        let count = req.count.clamp(2, 200);
        if req.amount_per_output_sompi == 0 {
            send_err(&mut stream, "400 Bad Request", "amountPerOutputSompi must be > 0");
            return;
        }
        let (acct, from_addr) = {
            let guard = state.active.read().unwrap();
            let Some(w) = guard.as_ref() else {
                send_err(&mut stream, "401 Unauthorized", "no wallet unlocked");
                return;
            };
            let prefix = prefix_for_network(&w.network);
            let acct = match derive_account_from_entropy(
                &w.entropy,
                "",
                w.account_index,
                w.address_index,
                prefix,
            ) {
                Ok(a) => a,
                Err(e) => {
                    send_err(&mut stream, "500 Internal Server Error", e.to_string());
                    return;
                }
            };
            (acct, w.address.clone())
        };

        let client = state.client();
        let utxo_resp = match client.get_utxos_by_addresses(GetUtxosByAddressesRequest {
            addresses: vec![from_addr],
        }) {
            Ok(r) => r,
            Err(e) => {
                send_err(&mut stream, "502 Bad Gateway", e.to_string());
                return;
            }
        };
        let virtual_daa_score = client
            .get_block_dag_info()
            .map(|d| d.virtual_daa_score)
            .unwrap_or(0);
        const COINBASE_MATURITY: u64 = 100;
        let mut utxos: Vec<(TransactionOutpoint, UtxoEntry)> = {
            let ps = state.pending_spent.read().unwrap();
            utxo_resp
                .entries
                .into_iter()
                .filter(|e| {
                    let key = (e.outpoint.transaction_id.to_string(), e.outpoint.index);
                    !ps.contains(&key)
                        && (!e.utxo_entry.is_coinbase
                            || virtual_daa_score.saturating_add(1)
                                >= e.utxo_entry.block_daa_score.saturating_add(COINBASE_MATURITY))
                })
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
                .collect()
        };
        utxos.sort_by(|(_, a), (_, b)| b.amount.cmp(&a.amount));
        let total_needed_out = req.amount_per_output_sompi.saturating_mul(count as u64);

        let mut fee = 20_000_u64;
        let my_spk = acct.script_public_key();
        let mut built_tx = None;
        let mut built_mass = 0_u64;
        for _ in 0..4 {
            let need = total_needed_out.saturating_add(fee);
            let mut selected = Vec::new();
            let mut total_in = 0_u64;
            for item in &utxos {
                selected.push(item.clone());
                total_in = total_in.saturating_add(item.1.amount);
                if total_in >= need {
                    break;
                }
            }
            if total_in < need {
                send_err(
                    &mut stream,
                    "400 Bad Request",
                    format!("insufficient spendable balance: need {need} sompi, have {total_in}"),
                );
                return;
            }
            let inputs: Vec<jio_consensus_core::tx::TransactionInput> = selected
                .iter()
                .map(|(op, _)| jio_consensus_core::tx::TransactionInput::new(*op, Vec::new(), 0, 1))
                .collect();
            let mut outputs: Vec<jio_consensus_core::tx::TransactionOutput> = (0..count)
                .map(|_| {
                    jio_consensus_core::tx::TransactionOutput::new(
                        req.amount_per_output_sompi,
                        my_spk.clone(),
                    )
                })
                .collect();
            let change = total_in - need;
            if change > 0 {
                outputs.push(jio_consensus_core::tx::TransactionOutput::new(
                    change,
                    my_spk.clone(),
                ));
            }
            let mut tx = jio_consensus_core::tx::Transaction::new(
                jio_consensus_core::constants::TX_VERSION,
                inputs,
                outputs,
                0,
                jio_consensus_core::subnets::SubnetworkId::NATIVE,
                0,
                Vec::new(),
            );
            let entries: Vec<UtxoEntry> = selected.iter().map(|(_, e)| e.clone()).collect();
            let mut reused = jio_consensus_core::hashing::sighash::SigHashReusedValues::new();
            let pop = match jio_consensus_core::tx::PopulatedTransaction::try_new(&tx, entries) {
                Ok(p) => p,
                Err(e) => {
                    send_err(&mut stream, "500 Internal Server Error", e.to_string());
                    return;
                }
            };
            let mut sigs = Vec::with_capacity(tx.inputs.len());
            for idx in 0..tx.inputs.len() {
                let sighash = match jio_consensus_core::hashing::sighash::calc_signature_hash(
                    &pop,
                    idx,
                    jio_consensus_core::hashing::sighash_type::SigHashType::All,
                    &mut reused,
                ) {
                    Ok(h) => h,
                    Err(e) => {
                        send_err(&mut stream, "500 Internal Server Error", e.to_string());
                        return;
                    }
                };
                let sig = match acct.private_key.sign(&sighash) {
                    Ok(s) => s,
                    Err(e) => {
                        send_err(&mut stream, "500 Internal Server Error", e.to_string());
                        return;
                    }
                };
                let mut sb = jio_txscript::script_builder::ScriptBuilder::new();
                sb.add_data(&sig).add_data(acct.public_key.as_bytes());
                sigs.push(sb.drain());
            }
            for (inp, sig_script) in tx.inputs.iter_mut().zip(sigs) {
                inp.signature_script = sig_script;
            }
            let compute_mass = jio_consensus_core::mass::calc_tx_compute_mass(&tx);
            if fee >= compute_mass.saturating_add(200) {
                built_tx = Some(tx);
                built_mass = compute_mass;
                break;
            }
            fee = compute_mass.saturating_add(500);
        }

        let Some(tx) = built_tx else {
            send_err(&mut stream, "500 Internal Server Error", "failed to converge split tx fee");
            return;
        };
        let used_ops: Vec<(String, u32)> = tx
            .inputs
            .iter()
            .map(|inp| {
                (
                    inp.previous_outpoint.transaction_id.to_string(),
                    inp.previous_outpoint.index,
                )
            })
            .collect();
        match client.submit_transaction(SubmitTransactionRequest {
            transaction: tx,
            allow_orphan: false,
        }) {
            Ok(resp) => {
                let mut ps = state.pending_spent.write().unwrap();
                for op in used_ops {
                    ps.insert(op);
                }
                send_json(
                    &mut stream,
                    "200 OK",
                    &serde_json::json!({
                        "transactionId": resp.transaction_id.to_string(),
                        "outputsCreated": count,
                        "mass": built_mass,
                    }),
                );
            }
            Err(e) => send_err(&mut stream, "502 Bad Gateway", e.to_string()),
        }
        return;
    }

    if method == "POST" && path == "/api/wallet/bulk-send" {
        let Ok(req) = serde_json::from_slice::<BulkSendReq>(&body) else {
            send_err(&mut stream, "400 Bad Request", "invalid JSON body");
            return;
        };
        let recipient = match Address::decode(req.to_address.trim()) {
            Ok(a) => a,
            Err(e) => {
                send_err(&mut stream, "400 Bad Request", format!("invalid recipient: {e}"));
                return;
            }
        };
        let count = req.count.clamp(1, 500);
        let (acct, from_addr) = {
            let guard = state.active.read().unwrap();
            let Some(w) = guard.as_ref() else {
                send_err(&mut stream, "401 Unauthorized", "no wallet unlocked");
                return;
            };
            let prefix = prefix_for_network(&w.network);
            let acct = match derive_account_from_entropy(
                &w.entropy,
                "",
                w.account_index,
                w.address_index,
                prefix,
            ) {
                Ok(a) => a,
                Err(e) => {
                    send_err(&mut stream, "500 Internal Server Error", e.to_string());
                    return;
                }
            };
            (acct, w.address.clone())
        };

        let client = state.client();
        let utxo_resp = match client.get_utxos_by_addresses(GetUtxosByAddressesRequest {
            addresses: vec![from_addr],
        }) {
            Ok(r) => r,
            Err(e) => {
                send_err(&mut stream, "502 Bad Gateway", e.to_string());
                return;
            }
        };
        let virtual_daa_score = client
            .get_block_dag_info()
            .map(|d| d.virtual_daa_score)
            .unwrap_or(0);
        const COINBASE_MATURITY: u64 = 100;
        const SINGLE_INPUT_FEE: u64 = 7_500;
        let min_utxo_amt = req.amount_per_tx_sompi.saturating_add(SINGLE_INPUT_FEE);

        let mut free_utxos: Vec<(TransactionOutpoint, UtxoEntry)> = {
            let ps = state.pending_spent.read().unwrap();
            utxo_resp
                .entries
                .into_iter()
                .filter(|e| {
                    let key = (e.outpoint.transaction_id.to_string(), e.outpoint.index);
                    !ps.contains(&key)
                        && e.utxo_entry.amount >= min_utxo_amt
                        && (!e.utxo_entry.is_coinbase
                            || virtual_daa_score.saturating_add(1)
                                >= e.utxo_entry.block_daa_score.saturating_add(COINBASE_MATURITY))
                })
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
                .collect()
        };
        free_utxos.sort_by_key(|(_, e)| e.amount);
        free_utxos.truncate(count);

        if free_utxos.is_empty() {
            send_err(
                &mut stream,
                "400 Bad Request",
                format!(
                    "no free mature UTXOs >= {min_utxo_amt} sompi (use UTXO Split first and wait 1 block)"
                ),
            );
            return;
        }

        let recipient_spk = ScriptPublicKey::new(0, recipient.payload);
        let started = std::time::Instant::now();
        let workers = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .min(free_utxos.len())
            .max(1);
        let chunk_size = free_utxos.len().div_ceil(workers);

        let mut submitted_ids: Vec<String> = Vec::new();
        let mut used_ops: Vec<(String, u32)> = Vec::new();
        let mut failed_count: usize = 0;
        let mut last_error: Option<String> = None;

        thread::scope(|s| {
            let mut handles = Vec::new();
            for chunk in free_utxos.chunks(chunk_size) {
                let acct_ref = &acct;
                let spk_ref = &recipient_spk;
                let rpc_addr = state.rpc_addr;
                let amt = req.amount_per_tx_sompi;
                handles.push(s.spawn(move || {
                    let c = WrpcClient::new(rpc_addr, WrpcEncoding::Json);
                    let mut ok_ids = Vec::new();
                    let mut ok_ops = Vec::new();
                    let mut errs = 0usize;
                    let mut last_err = None;
                    for item in chunk {
                        let single = std::slice::from_ref(item);
                        let (mut tx, mut mass) =
                            match acct_ref.build_and_sign_tx(single, spk_ref.clone(), amt, SINGLE_INPUT_FEE) {
                                Ok(v) => v,
                                Err(e) => {
                                    errs += 1;
                                    last_err = Some(e.to_string());
                                    continue;
                                }
                            };
                        let cm = jio_consensus_core::mass::calc_tx_compute_mass(&tx);
                        let req_fee = mass.max(cm).saturating_add(100);
                        if SINGLE_INPUT_FEE < req_fee
                            && let Ok(rebuilt) =
                                acct_ref.build_and_sign_tx(single, spk_ref.clone(), amt, req_fee)
                        {
                            tx = rebuilt.0;
                            mass = rebuilt.1;
                        }
                        let _ = mass;
                        match c.submit_transaction(SubmitTransactionRequest {
                            transaction: tx,
                            allow_orphan: false,
                        }) {
                            Ok(r) => {
                                ok_ids.push(r.transaction_id.to_string());
                                ok_ops.push((
                                    item.0.transaction_id.to_string(),
                                    item.0.index,
                                ));
                            }
                            Err(e) => {
                                errs += 1;
                                last_err = Some(e.to_string());
                            }
                        }
                    }
                    (ok_ids, ok_ops, errs, last_err)
                }));
            }
            for h in handles {
                if let Ok((ids, ops, errs, err)) = h.join() {
                    submitted_ids.extend(ids);
                    used_ops.extend(ops);
                    failed_count += errs;
                    if err.is_some() {
                        last_error = err;
                    }
                }
            }
        });

        let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
        let tps = (submitted_ids.len() as f64) / (elapsed_ms as f64 / 1000.0);

        {
            let mut ps = state.pending_spent.write().unwrap();
            for op in used_ops {
                ps.insert(op);
            }
        }
        {
            let mut rs = state.recent_sent.write().unwrap();
            for id in &submitted_ids {
                rs.push(TxHistoryView {
                    tx_id: id.clone(),
                    block_daa_score: 0,
                    block_hash: String::new(),
                    confirmations: 0,
                    kind: "sent".to_string(),
                    amount_sompi: req.amount_per_tx_sompi,
                    counterparty: req.to_address.trim().to_string(),
                    status: "pending".to_string(),
                });
            }
        }

        send_json(
            &mut stream,
            "200 OK",
            &serde_json::json!({
                "requested": count,
                "availableUtxos": free_utxos.len(),
                "submitted": submitted_ids.len(),
                "failed": failed_count,
                "elapsedMs": elapsed_ms,
                "tps": (tps * 100.0).round() / 100.0,
                "txIds": submitted_ids,
                "lastError": last_error,
            }),
        );
        return;
    }

    if method == "POST" && path == "/api/wallet/send" {
        let Ok(req) = serde_json::from_slice::<SendReq>(&body) else {
            send_err(&mut stream, "400 Bad Request", "invalid JSON body");
            return;
        };
        match execute_send(&state, &req.to_address, req.amount_sompi, req.fee_sompi) {
            Ok((tx_id, mass)) => {
                send_json(
                    &mut stream,
                    "200 OK",
                    &serde_json::json!({
                        "transactionId": tx_id,
                        "mass": mass,
                    }),
                );
            }
            Err((status, msg)) => send_err(&mut stream, &status, msg),
        }
        return;
    }

    send_err(&mut stream, "404 Not Found", "endpoint not found");
}

fn main() {
    let mut listen_addr: SocketAddr = "127.0.0.1:8085".parse().unwrap();
    let mut rpc_addr: SocketAddr = "127.0.0.1:17110".parse().unwrap();
    let mut explorer_url = "http://localhost:8080".to_string();

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--listen" => {
                if let Some(v) = it.next() {
                    listen_addr = v.parse().expect("valid --listen addr");
                }
            }
            "--rpc" => {
                if let Some(v) = it.next() {
                    rpc_addr = v.parse().expect("valid --rpc addr");
                }
            }
            "--explorer" => {
                if let Some(v) = it.next() {
                    explorer_url = v;
                }
            }
            "-h" | "--help" => {
                println!(
                    "jio-wallet-web {}\nUsage: jio-wallet-web [--listen 127.0.0.1:8085] [--rpc 127.0.0.1:17110] [--explorer http://localhost:8080]",
                    env!("CARGO_PKG_VERSION")
                );
                return;
            }
            _ => {}
        }
    }

    let state = Arc::new(AppState {
        rpc_addr,
        explorer_url,
        active: RwLock::new(None),
        recent_sent: RwLock::new(Vec::new()),
        tx_cache: RwLock::new(std::collections::HashMap::new()),
        rd_schedules: RwLock::new(Vec::new()),
        next_rd_id: RwLock::new(1),
        pending_spent: RwLock::new(std::collections::HashSet::new()),
    });

    // Background RD (Recurring Deposit / Auto-Send) scheduler
    let rd_state = Arc::clone(&state);
    thread::spawn(move || {
        loop {
            thread::sleep(std::time::Duration::from_secs(1));
            let now = now_ms();
            let due: Vec<(u64, String, u64)> = {
                let guard = rd_state.rd_schedules.read().unwrap();
                guard
                    .iter()
                    .filter(|s| s.active && now >= s.next_run_ms)
                    .map(|s| (s.id, s.to_address.clone(), s.amount_sompi))
                    .collect()
            };
            for (id, to_addr, amt) in due {
                let res = execute_send(&rd_state, &to_addr, amt, None);
                let mut guard = rd_state.rd_schedules.write().unwrap();
                if let Some(sched) = guard.iter_mut().find(|s| s.id == id) {
                    sched.last_run_ms = now;
                    sched.next_run_ms = now.saturating_add(sched.interval_secs.saturating_mul(1000));
                    match res {
                        Ok((tx_id, _)) => {
                            sched.completed_count += 1;
                            sched.last_tx_id = Some(tx_id);
                            sched.last_error = None;
                            if sched.max_installments > 0
                                && sched.completed_count >= sched.max_installments
                            {
                                sched.active = false;
                            }
                        }
                        Err((_, msg)) => {
                            sched.last_error = Some(msg);
                        }
                    }
                }
            }
        }
    });

    let listener = TcpListener::bind(listen_addr).expect("bind jio-wallet-web listener");
    println!("jio-wallet-web listening on http://{listen_addr} (jiopad wRPC={rpc_addr})");
    for stream in listener.incoming().flatten() {
        let st = Arc::clone(&state);
        thread::spawn(move || handle_client(stream, st));
    }
}
