use std::net::SocketAddr;
use std::path::PathBuf;

use jio_consensus_core::config::params::Params;
use jio_consensus_core::network::{NetworkId, NetworkType};

#[derive(Clone, Debug)]
pub struct Args {
    pub network: NetworkId,
    pub utxoindex: bool,
    pub in_memory: bool,
    pub appdir: PathBuf,
    pub rpc_listen: SocketAddr,
    pub rpc_borsh_listen: Option<SocketAddr>,
    pub p2p_listen: SocketAddr,
    pub grpc_listen: SocketAddr,
    pub grpc_borsh_listen: Option<SocketAddr>,
    pub health_listen: Option<SocketAddr>,
    pub connect_peers: Vec<SocketAddr>,
    pub mine: bool,
    pub mining_address: Option<String>,
    pub show_help: bool,
    pub show_version: bool,
}

/// Maximum accepted length in bytes for `--mining-address` / `--miningaddr`.
pub const MAX_MINING_ADDRESS_LEN: usize = 128;

/// Returns the default wRPC (JSON) port for `rusty-jio` (unique `28xxx` range, +10000 offset from Kaspa).
pub const fn default_wrpc_json_port(network_type: NetworkType) -> u16 {
    match network_type {
        NetworkType::Mainnet => 28110,
        NetworkType::Testnet => 28210,
        NetworkType::Simnet => 28510,
        NetworkType::Devnet => 28610,
    }
}

impl Default for Args {
    fn default() -> Self {
        let network = NetworkId::MAINNET;
        Self {
            network,
            utxoindex: true,
            in_memory: false,
            appdir: PathBuf::from(".jiopad"),
            rpc_listen: SocketAddr::from((
                [127, 0, 0, 1],
                default_wrpc_json_port(network.network_type),
            )),
            rpc_borsh_listen: None,
            p2p_listen: SocketAddr::from(([127, 0, 0, 1], network.default_p2p_port())),
            grpc_listen: SocketAddr::from(([127, 0, 0, 1], network.default_rpc_port())),
            grpc_borsh_listen: None,
            health_listen: None,
            connect_peers: Vec::new(),
            mine: false,
            mining_address: None,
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
        let mut selected_network_flag: Option<&'static str> = None;
        let mut netsuffix: Option<u32> = None;
        let mut p2p_set = false;
        let mut grpc_set = false;
        let mut rpc_set = false;
        let mut select_network = |flag: &'static str, network: NetworkId| -> Result<(), String> {
            if let Some(prev) = selected_network_flag {
                return Err(format!("conflicting network flags: {prev} and {flag}"));
            }
            selected_network_flag = Some(flag);
            args.network = network;
            Ok(())
        };

        let mut it = iter.into_iter().skip(1);
        while let Some(arg) = it.next() {
            match arg.as_ref() {
                "-h" | "--help" => args.show_help = true,
                "-V" | "--version" => args.show_version = true,
                "--utxoindex" => args.utxoindex = true,
                "--no-utxoindex" => args.utxoindex = false,
                "--in-memory" => args.in_memory = true,
                "--mine" => args.mine = true,
                "--mining-address" | "--miningaddr" => {
                    let val = it.next().ok_or("missing value for --mining-address")?;
                    let trimmed = val.as_ref().trim();
                    if trimmed.is_empty() {
                        return Err("--mining-address must not be empty".to_string());
                    }
                    if trimmed.len() > MAX_MINING_ADDRESS_LEN {
                        return Err(format!(
                            "--mining-address exceeds maximum length of {MAX_MINING_ADDRESS_LEN} bytes"
                        ));
                    }
                    args.mining_address = Some(trimmed.to_string());
                }
                "--devnet" => select_network("--devnet", NetworkId::DEVNET)?,
                "--testnet" => select_network("--testnet", NetworkId::TESTNET)?,
                "--testnet-11" => select_network(
                    "--testnet-11",
                    NetworkId::with_suffix(NetworkType::Testnet, 11),
                )?,
                "--simnet" => select_network("--simnet", NetworkId::SIMNET)?,
                "--netsuffix" => {
                    if netsuffix.is_some() {
                        return Err("duplicate --netsuffix flag".to_string());
                    }
                    let val = it.next().ok_or("missing value for --netsuffix")?;
                    let parsed = val
                        .as_ref()
                        .parse::<u32>()
                        .map_err(|e| format!("invalid --netsuffix value: {e}"))?;
                    netsuffix = Some(parsed);
                }
                "--appdir" => {
                    let val = it.next().ok_or("missing value for --appdir")?;
                    args.appdir = PathBuf::from(val.as_ref());
                }
                "--rpc-listen" | "--rpclisten-json" => {
                    let val = it.next().ok_or("missing value for --rpc-listen")?;
                    args.rpc_listen = val
                        .as_ref()
                        .parse()
                        .map_err(|e| format!("invalid --rpc-listen address: {e}"))?;
                    rpc_set = true;
                }
                "--rpc-borsh-listen" | "--rpclisten-borsh" => {
                    let val = it.next().ok_or("missing value for --rpc-borsh-listen")?;
                    args.rpc_borsh_listen = Some(
                        val.as_ref()
                            .parse()
                            .map_err(|e| format!("invalid --rpc-borsh-listen address: {e}"))?,
                    );
                }
                "--p2p-listen" | "--listen" => {
                    let val = it.next().ok_or("missing value for --p2p-listen")?;
                    args.p2p_listen = val
                        .as_ref()
                        .parse()
                        .map_err(|e| format!("invalid --p2p-listen address: {e}"))?;
                    p2p_set = true;
                }
                "--grpc-listen" | "--rpclisten" => {
                    let val = it.next().ok_or("missing value for --grpc-listen")?;
                    args.grpc_listen = val
                        .as_ref()
                        .parse()
                        .map_err(|e| format!("invalid --grpc-listen address: {e}"))?;
                    grpc_set = true;
                }
                "--grpc-borsh-listen" => {
                    let val = it.next().ok_or("missing value for --grpc-borsh-listen")?;
                    args.grpc_borsh_listen = Some(
                        val.as_ref()
                            .parse()
                            .map_err(|e| format!("invalid --grpc-borsh-listen address: {e}"))?,
                    );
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

        if let Some(suffix) = netsuffix {
            match selected_network_flag {
                Some("--testnet") => {
                    args.network = NetworkId::with_suffix(NetworkType::Testnet, suffix);
                }
                Some("--testnet-11") => {
                    return Err("conflicting network flags: --testnet-11 and --netsuffix".into());
                }
                _ => {
                    return Err("--netsuffix requires --testnet".into());
                }
            }
        }

        Params::try_from_network_id(args.network).map_err(str::to_string)?;

        if !p2p_set {
            args.p2p_listen = SocketAddr::from(([127, 0, 0, 1], args.network.default_p2p_port()));
        }
        if !grpc_set {
            args.grpc_listen = SocketAddr::from(([127, 0, 0, 1], args.network.default_rpc_port()));
        }
        if !rpc_set {
            args.rpc_listen = SocketAddr::from((
                [127, 0, 0, 1],
                default_wrpc_json_port(args.network.network_type),
            ));
        }

        Ok(args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_flags_resolve_valid_consensus_params() {
        for flag in [
            &[][..],
            &["--testnet"][..],
            &["--testnet-11"][..],
            &["--testnet", "--netsuffix", "10"][..],
            &["--testnet", "--netsuffix", "11"][..],
            &["--devnet"][..],
            &["--simnet"][..],
        ] {
            let argv = std::iter::once("jiopad").chain(flag.iter().copied());
            let args = Args::parse_from(argv).expect("args parse");
            assert!(
                Params::try_from_network_id(args.network).is_ok(),
                "flag {flag:?} produced unsupported NetworkId {:?}",
                args.network
            );
            let _ = Params::from(args.network);
        }
        let testnet = Args::parse_from(["jiopad", "--testnet"]).unwrap();
        assert_eq!(testnet.network, NetworkId::TESTNET);
        assert_eq!(Params::from(testnet.network).target_time_per_block, 1_000);
    }

    #[test]
    fn testnet_11_and_netsuffix_select_10bps_params() {
        let expected = NetworkId::with_suffix(NetworkType::Testnet, 11);

        let via_flag = Args::parse_from(["jiopad", "--testnet-11"]).unwrap();
        assert_eq!(via_flag.network, expected);
        assert_eq!(Params::from(via_flag.network).target_time_per_block, 100);

        let via_suffix = Args::parse_from(["jiopad", "--testnet", "--netsuffix", "11"]).unwrap();
        assert_eq!(via_suffix.network, expected);
        assert_eq!(Params::from(via_suffix.network).target_time_per_block, 100);
    }

    #[test]
    fn conflicting_and_invalid_network_flags_are_rejected() {
        let cases: &[&[&str]] = &[
            &["jiopad", "--testnet", "--devnet"],
            &["jiopad", "--testnet", "--testnet-11"],
            &["jiopad", "--testnet-11", "--simnet"],
            &["jiopad", "--testnet-11", "--netsuffix", "10"],
            &["jiopad", "--devnet", "--netsuffix", "11"],
            &["jiopad", "--netsuffix", "11"],
            &["jiopad", "--testnet", "--netsuffix", "99"],
            &["jiopad", "--testnet", "--netsuffix", "not-a-number"],
        ];
        for argv in cases {
            assert!(
                Args::parse_from(argv.iter().copied()).is_err(),
                "expected error for {argv:?}"
            );
        }
    }

    #[test]
    fn default_ports_match_rusty_jio_unique_ports_and_explicit_flags_override() {
        let cases: &[(&[&str], u16, u16, u16)] = &[
            (&["jiopad"], 26111, 26110, 28110),
            (&["jiopad", "--testnet"], 26211, 26210, 28210),
            (&["jiopad", "--testnet-11"], 26211, 26210, 28210),
            (&["jiopad", "--simnet"], 26511, 26510, 28510),
            (&["jiopad", "--devnet"], 26611, 26610, 28610),
        ];
        for &(argv, p2p, grpc, wrpc_json) in cases {
            let args = Args::parse_from(argv.iter().copied()).unwrap();
            assert_eq!(
                args.p2p_listen,
                SocketAddr::from(([127, 0, 0, 1], p2p)),
                "{argv:?}"
            );
            assert_eq!(
                args.grpc_listen,
                SocketAddr::from(([127, 0, 0, 1], grpc)),
                "{argv:?}"
            );
            assert_eq!(
                args.rpc_listen,
                SocketAddr::from(([127, 0, 0, 1], wrpc_json)),
                "{argv:?}"
            );
            assert_eq!(args.health_listen, None, "{argv:?}");
        }

        let overridden = Args::parse_from([
            "jiopad",
            "--testnet",
            "--listen",
            "0.0.0.0:29211",
            "--rpclisten",
            "0.0.0.0:29210",
            "--rpclisten-json",
            "0.0.0.0:29810",
            "--rpclisten-borsh",
            "0.0.0.0:29710",
            "--health-listen",
            "0.0.0.0:27113",
        ])
        .unwrap();
        assert_eq!(
            overridden.p2p_listen,
            SocketAddr::from(([0, 0, 0, 0], 29211))
        );
        assert_eq!(
            overridden.grpc_listen,
            SocketAddr::from(([0, 0, 0, 0], 29210))
        );
        assert_eq!(
            overridden.rpc_listen,
            SocketAddr::from(([0, 0, 0, 0], 29810))
        );
        assert_eq!(
            overridden.rpc_borsh_listen,
            Some(SocketAddr::from(([0, 0, 0, 0], 29710)))
        );
        assert_eq!(
            overridden.health_listen,
            Some(SocketAddr::from(([0, 0, 0, 0], 27113)))
        );
    }

    #[test]
    fn mining_address_flags_validate_and_reject_invalid_values() {
        assert_eq!(Args::parse_from(["jiopad"]).unwrap().mining_address, None);

        let long_flag =
            Args::parse_from(["jiopad", "--mining-address", "jiotest:qpexample"]).unwrap();
        assert_eq!(
            long_flag.mining_address.as_deref(),
            Some("jiotest:qpexample")
        );

        let alias_flag = Args::parse_from(["jiopad", "--miningaddr", "jiotest:qpalias"]).unwrap();
        assert_eq!(
            alias_flag.mining_address.as_deref(),
            Some("jiotest:qpalias")
        );

        let max_len = "a".repeat(MAX_MINING_ADDRESS_LEN);
        let at_limit = Args::parse_from(["jiopad", "--mining-address", &max_len]).unwrap();
        assert_eq!(at_limit.mining_address.as_deref(), Some(max_len.as_str()));

        let too_long = "a".repeat(MAX_MINING_ADDRESS_LEN + 1);
        for argv in [
            vec!["jiopad", "--mining-address"],
            vec!["jiopad", "--miningaddr"],
            vec!["jiopad", "--mining-address", ""],
            vec!["jiopad", "--mining-address", "   "],
            vec!["jiopad", "--mining-address", too_long.as_str()],
        ] {
            assert!(
                Args::parse_from(argv.iter().copied()).is_err(),
                "expected error for {argv:?}"
            );
        }
    }
}
