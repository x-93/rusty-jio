use std::thread;
use std::time::Duration;

use jiopad::args::Args;
use jiopad::daemon::{create_core, log_info};

fn main() {
    let args = match Args::parse_from(std::env::args()) {
        Ok(a) => a,
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(2);
        }
    };
    if args.show_help {
        println!(
            "jiopad {}\nUsage: jiopad [--devnet|--testnet|--testnet-11|--simnet] [--netsuffix <N>] [--utxoindex|--no-utxoindex] [--mine] [--mining-address|--miningaddr <ADDR>] [--rpc-listen ADDR] [--p2p-listen ADDR] [--grpc-listen ADDR] [--health-listen ADDR] [--connect ADDR]",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }
    if args.show_version {
        println!("jiopad {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let mut core = match create_core(&args) {
        Ok(res) => res,
        Err(err) => {
            eprintln!("failed to initialize jiopad: {err}");
            std::process::exit(1);
        }
    };

    if let Err(err) = core.start() {
        eprintln!("failed to start jiopad services: {err}");
        std::process::exit(1);
    }
    log_info("jiopad core services started");

    let shutdown = core.shutdown_signal();
    while !shutdown.is_triggered() {
        thread::sleep(Duration::from_millis(250));
    }
    let _ = core.stop();
}

