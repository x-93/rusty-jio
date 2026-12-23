use std::net::SocketAddr;
use std::path::PathBuf;

use jio_consensus_core::network::{NetworkId, NetworkType};

#[derive(Clone, Debug)]
pub struct Args {
    pub network: NetworkId,
    pub utxoindex: bool,
    pub in_memory: bool,
    pub appdir: PathBuf,
    pub rpc_listen: SocketAddr,
    pub p2p_listen: SocketAddr,
    pub grpc_listen: SocketAddr,
    pub health_listen: Option<SocketAddr>,
    pub connect_peers: Vec<SocketAddr>,
    pub mine: bool,
    pub show_help: bool,
    pub show_version: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            network: NetworkId::new(NetworkType::Mainnet),
            utxoindex: true,
            in_memory: false,
            appdir: PathBuf::from(".jiopad"),
            rpc_listen: "127.0.0.1:17110".parse().unwrap(),
            p2p_listen: "127.0.0.1:17111".parse().unwrap(),
            grpc_listen: "127.0.0.1:17112".parse().unwrap(),
            health_listen: None,
            connect_peers: Vec::new(),
            mine: false,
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
                "--in-memory" => args.in_memory = true,
                "--mine" => args.mine = true,
                "--devnet" => args.network = NetworkId::new(NetworkType::Devnet),
                "--testnet" => args.network = NetworkId::new(NetworkType::Testnet),
                "--simnet" => args.network = NetworkId::new(NetworkType::Simnet),
                "--appdir" => {
                    let val = it.next().ok_or("missing value for --appdir")?;
                    args.appdir = PathBuf::from(val.as_ref());
                }
                "--rpc-listen" | "--rpclisten" => {
                    let val = it.next().ok_or("missing value for --rpc-listen")?;
                    args.rpc_listen = val
                        .as_ref()
                        .parse()
                        .map_err(|e| format!("invalid --rpc-listen address: {e}"))?;
                }
                "--p2p-listen" | "--listen" => {
                    let val = it.next().ok_or("missing value for --p2p-listen")?;
                    args.p2p_listen = val
                        .as_ref()
                        .parse()
                        .map_err(|e| format!("invalid --p2p-listen address: {e}"))?;
                }
                "--grpc-listen" => {
                    let val = it.next().ok_or("missing value for --grpc-listen")?;
                    args.grpc_listen = val
                        .as_ref()
                        .parse()
                        .map_err(|e| format!("invalid --grpc-listen address: {e}"))?;
                }
                "--health-listen" => {
                    let val = it.next().ok_or("missing value for --health-listen")?;
                    args.health_listen = Some(
                        val.as_ref()
                            .parse()
                            .map_err(|e| format!("invalid --health-listen address: {e}"))?,
                    );
                }
                "--connect" | "--addpeer" => {
                    let val = it.next().ok_or("missing value for --connect")?;
                    let addr: SocketAddr = val
                        .as_ref()
                        .parse()
                        .map_err(|e| format!("invalid --connect address: {e}"))?;
                    args.connect_peers.push(addr);
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }
        Ok(args)
    }
}

