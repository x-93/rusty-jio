//! Interactive & scriptable CLI command dispatcher for `rusty-jio`.

pub mod modules;

use jio_rpc_core::RpcApi;

/// Executes a single CLI command against an optional [`RpcApi`] client.
pub fn execute_command(line: &str, rpc: Option<&dyn RpcApi>) -> Result<String, String> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    let Some((&cmd, rest)) = parts.split_first() else {
        return Ok(String::new());
    };
    match cmd {
        "help" => Ok(
            "Commands:\n  \
             Node:   help, version, ping, info, dag, supply, reward, halving, fee-estimate, mempool, peers, block <HASH>, tx <HASH>\n  \
             Wallet: address [ACCOUNT] [INDEX], balance <ADDR>, utxos <ADDR>, wallet create <PATH> <PASS> [NET], wallet open <PATH> <PASS>, send <WALLET> <PASS> <TO> <SOMPI> [FEE]\n  \
             Shell:  exit, quit"
                .to_string(),
        ),
        "version" => Ok(format!("jio-cli {}", env!("CARGO_PKG_VERSION"))),
        _ => {
            if let Some(res) = modules::node::handle_node_command(cmd, rest, rpc) {
                return res;
            }
            if let Some(res) = modules::wallet::handle_wallet_command(cmd, rest, rpc) {
                return res;
            }
            Err(format!("unknown command: {cmd}"))
        }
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

    #[test]
    fn cli_wallet_create_and_open_roundtrip() {
        let dir = std::env::temp_dir().join("jio_cli_wallet_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let wallet_path = dir.join("test.wallet");
        let p = wallet_path.to_string_lossy();

        let created =
            execute_command(&format!("wallet create {p} secret123 devnet"), None).unwrap();
        assert!(created.contains("jiotest:"));
        assert!(created.contains("Phrase:"));

        let opened = execute_command(&format!("wallet open {p} secret123"), None).unwrap();
        assert!(opened.contains("Network: devnet"));
        assert!(opened.contains("jiotest:"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
