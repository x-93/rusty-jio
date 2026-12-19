use std::net::SocketAddr;

use jio_consensus_core::network::{NetworkId, NetworkType};

#[derive(Clone, Debug)]
pub struct Args {
    pub network: NetworkId,
    pub utxoindex: bool,
    pub rpc_listen: SocketAddr,
    pub show_help: bool,
    pub show_version: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            network: NetworkId::new(NetworkType::Mainnet),
            utxoindex: true,
            rpc_listen: "127.0.0.1:17110".parse().unwrap(),
            show_help: false,
            show_version: false,
        }
    }
}

impl Args {
    pub fn parse_from<I, S>(iter: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut args = Self::default();
        let mut it = iter.into_iter().skip(1);
        while let Some(arg) = it.next() {
            match arg.as_ref() {
                "-h" | "--help" => args.show_help = true,
                "-V" | "--version" => args.show_version = true,
                "--utxoindex" => args.utxoindex = true,
                "--no-utxoindex" => args.utxoindex = false,
                "--devnet" => args.network = NetworkId::new(NetworkType::Devnet),
                "--testnet" => args.network = NetworkId::new(NetworkType::Testnet),
                "--simnet" => args.network = NetworkId::new(NetworkType::Simnet),
                "--rpc-listen" => {
                    let val = it.next().ok_or("missing value for --rpc-listen")?;
                    args.rpc_listen = val
                        .as_ref()
                        .parse()
                        .map_err(|e| format!("invalid --rpc-listen address: {e}"))?;
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }
        Ok(args)
    }
}
