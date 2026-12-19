use std::net::SocketAddr;

use jio_cli::execute_command;
use jio_rpc_core::RpcApi;
use jio_wrpc_client::WrpcClient;
use jio_wrpc_server::WrpcEncoding;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("jio-cli {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let addr: SocketAddr = "127.0.0.1:17110".parse().unwrap();
    let client = WrpcClient::new(addr, WrpcEncoding::Json);
    let cmd = args.get(1).map(String::as_str).unwrap_or("help");
    match execute_command(cmd, Some(&client as &dyn RpcApi)) {
        Ok(out) => println!("{out}"),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}
