use std::io::{self, BufRead, Write};
use std::net::SocketAddr;

use jio_cli::execute_command;
use jio_rpc_core::RpcApi;
use jio_wrpc_client::WrpcClient;
use jio_wrpc_server::WrpcEncoding;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("jio-cli {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let mut addr: SocketAddr = "127.0.0.1:28110".parse().unwrap();
    if let Some(pos) = args.iter().position(|a| a == "--rpc") {
        if let Some(val) = args.get(pos + 1) {
            addr = val.parse().unwrap_or_else(|e| {
                eprintln!("invalid --rpc address: {e}");
                std::process::exit(2);
            });
            args.drain(pos..=pos + 1);
        } else {
            eprintln!("missing value for --rpc");
            std::process::exit(2);
        }
    }

    let client = WrpcClient::new(addr, WrpcEncoding::Json);
    if args.is_empty() || (args.len() == 1 && args[0] == "shell") {
        println!(
            "jio-cli {} (connected to {addr}). Type 'help' or 'exit'.",
            env!("CARGO_PKG_VERSION")
        );
        let stdin = io::stdin();
        let mut stdout = io::stdout();
        for line in stdin.lock().lines() {
            print!("jio> ");
            let _ = stdout.flush();
            let Ok(line) = line else { break };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed == "exit" || trimmed == "quit" {
                break;
            }
            match execute_command(trimmed, Some(&client as &dyn RpcApi)) {
                Ok(out) if !out.is_empty() => println!("{out}"),
                Ok(_) => {}
                Err(err) => eprintln!("error: {err}"),
            }
        }
        return;
    }

    let cmd = args.join(" ");
    match execute_command(&cmd, Some(&client as &dyn RpcApi)) {
        Ok(out) => println!("{out}"),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}
