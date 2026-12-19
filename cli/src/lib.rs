//! Interactive & scriptable CLI command dispatcher for `rusty-jio`.

use jio_addresses::Prefix;
use jio_bip32::Seed;
use jio_rpc_core::RpcApi;
use jio_wallet_core::WalletAccount;

/// Executes a single CLI command against an optional [`RpcApi`] client.
pub fn execute_command(line: &str, rpc: Option<&dyn RpcApi>) -> Result<String, String> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    let Some((&cmd, _rest)) = parts.split_first() else {
        return Ok(String::new());
    };
    match cmd {
        "help" => Ok("Commands: help, version, ping, info, dag, address".to_string()),
        "version" => Ok(format!("jio-cli {}", env!("CARGO_PKG_VERSION"))),
        "address" => {
            let seed = Seed::from_entropy(&[0x11u8; 32], "").map_err(|e| e.to_string())?;
            let acct = WalletAccount::from_master_seed(seed.as_bytes(), 0, 0, Prefix::Testnet);
            Ok(acct.address().encode())
        }
        "ping" => {
            let client = rpc.ok_or("no RPC endpoint connected")?;
            let resp = client.ping().map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&resp).map_err(|e| e.to_string())
        }
        "info" => {
            let client = rpc.ok_or("no RPC endpoint connected")?;
            let resp = client.get_info().map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&resp).map_err(|e| e.to_string())
        }
        "dag" => {
            let client = rpc.ok_or("no RPC endpoint connected")?;
            let resp = client.get_block_dag_info().map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&resp).map_err(|e| e.to_string())
        }
        other => Err(format!("unknown command: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_generates_pq_address_and_prints_help() {
        let help = execute_command("help", None).unwrap();
        assert!(help.contains("Commands:"));
        let addr = execute_command("address", None).unwrap();
        assert!(addr.starts_with("jiotest:"));
    }
}
