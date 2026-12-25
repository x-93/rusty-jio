use std::net::{SocketAddr, ToSocketAddrs};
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
    pub disable_dns_seeding: bool,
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
            disable_dns_seeding: false,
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
                "--no-dns-seeding" | "--nodnsseed" => args.disable_dns_seeding = true,
                "--devnet" => args.network = NetworkId::new(NetworkType::Devnet),
                "--testnet" => args.network = NetworkId::TESTNET,
                "--testnet11" => args.network = NetworkId::with_suffix(NetworkType::Testnet, 11),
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
                    add_connect_peer(&mut args.connect_peers, val.as_ref())?;
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }
        if !args.show_help && !args.show_version {
            if read_env_bool("JIOPAD_MINE")?.unwrap_or(false) {
                args.mine = true;
            }
            if read_env_bool("JIOPAD_DISABLE_DNS_SEEDING")?.unwrap_or(false) {
                args.disable_dns_seeding = true;
            }
            let bootstrap_peers = std::env::var("JIOPAD_BOOTSTRAP_PEERS").unwrap_or_default();
            for peer in bootstrap_peers
                .split(',')
                .map(str::trim)
                .filter(|peer| !peer.is_empty())
            {
                add_connect_peer(&mut args.connect_peers, peer)?;
            }
        }
        Ok(args)
    }
}

fn read_env_bool(name: &str) -> Result<Option<bool>, String> {
    match std::env::var(name) {
        Ok(value) => match value.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Ok(Some(true)),
            "0" | "false" | "no" | "off" | "" => Ok(Some(false)),
            other => Err(format!("invalid boolean value for {name}: {other}")),
        },
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => {
            Err(format!("{name} must contain valid Unicode text"))
        }
    }
}

fn add_connect_peer(peers: &mut Vec<SocketAddr>, value: &str) -> Result<(), String> {
    let addresses = value
        .to_socket_addrs()
        .map_err(|e| format!("invalid --connect address '{value}': {e}"))?
        .collect::<Vec<_>>();
    if addresses.is_empty() {
        return Err(format!(
            "--connect address '{value}' resolved to no IP addresses"
        ));
    }
    peers.extend(addresses);
    Ok(())
}

