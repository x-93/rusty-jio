use std::str::FromStr;

use jio_hashes::Hash;
use jio_rpc_core::RpcApi;
use jio_rpc_core::model::{GetBlockRequest, GetMempoolEntriesRequest, GetTransactionRequest};

pub fn handle_node_command(
    cmd: &str,
    rest: &[&str],
    rpc: Option<&dyn RpcApi>,
) -> Option<Result<String, String>> {
    let client = match cmd {
        "ping" | "info" | "dag" | "supply" | "reward" | "halving" | "fee-estimate" | "mempool"
        | "peers" | "block" | "tx" => match rpc {
            Some(c) => c,
            None => return Some(Err("no RPC endpoint connected".into())),
        },
        _ => return None,
    };

    let res = match cmd {
        "ping" => client
            .ping()
            .map_err(|e| e.to_string())
            .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string())),
        "info" => client
            .get_info()
            .map_err(|e| e.to_string())
            .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string())),
        "dag" => client
            .get_block_dag_info()
            .map_err(|e| e.to_string())
            .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string())),
        "supply" => client
            .get_coin_supply()
            .map_err(|e| e.to_string())
            .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string())),
        "reward" => client
            .get_block_reward()
            .map_err(|e| e.to_string())
            .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string())),
        "halving" => client
            .get_halving()
            .map_err(|e| e.to_string())
            .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string())),
        "fee-estimate" => client
            .get_fee_estimate()
            .map_err(|e| e.to_string())
            .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string())),
        "mempool" => client
            .get_mempool_entries(GetMempoolEntriesRequest::default())
            .map_err(|e| e.to_string())
            .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string())),
        "peers" => client
            .get_peer_info()
            .map_err(|e| e.to_string())
            .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string())),
        "block" => {
            let Some(&hash_str) = rest.first() else {
                return Some(Err("usage: block <HASH>".into()));
            };
            let hash = match Hash::from_str(hash_str) {
                Ok(h) => h,
                Err(e) => return Some(Err(format!("invalid block hash: {e}"))),
            };
            client
                .get_block(GetBlockRequest {
                    hash,
                    include_transactions: true,
                })
                .map_err(|e| e.to_string())
                .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string()))
        }
        "tx" => {
            let Some(&hash_str) = rest.first() else {
                return Some(Err("usage: tx <TX_HASH>".into()));
            };
            let transaction_id = match Hash::from_str(hash_str) {
                Ok(h) => h,
                Err(e) => return Some(Err(format!("invalid tx hash: {e}"))),
            };
            client
                .get_transaction(GetTransactionRequest { transaction_id })
                .map_err(|e| e.to_string())
                .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string()))
        }
        _ => unreachable!(),
    };
    Some(res)
}
