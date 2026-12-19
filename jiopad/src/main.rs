use std::net::TcpListener;

use jio_wrpc_server::WrpcEncoding;
use jiopad::args::Args;
use jiopad::daemon::{build_node, build_wrpc_server};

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
            "jiopad {}\nUsage: jiopad [--devnet|--testnet|--simnet] [--utxoindex|--no-utxoindex] [--rpc-listen ADDR]",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }
    if args.show_version {
        println!("jiopad {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let node = match build_node(&args) {
        Ok(n) => n,
        Err(err) => {
            eprintln!("failed to initialize jiopad: {err}");
            std::process::exit(1);
        }
    };
    let server = build_wrpc_server(&node, WrpcEncoding::Json);
    let listener = match TcpListener::bind(args.rpc_listen) {
        Ok(l) => l,
        Err(err) => {
            eprintln!("failed to bind {}: {err}", args.rpc_listen);
            std::process::exit(1);
        }
    };
    println!(
        "jiopad listening on {} ({})",
        args.rpc_listen,
        node.consensus_manager.params().network_id
    );
    for stream in listener.incoming().flatten() {
        let mut stream = stream;
        let _ = server.serve_one(&mut stream);
    }
}
