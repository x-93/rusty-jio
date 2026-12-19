use jio_addresses::Prefix;
use jio_bip32::Seed;
use jio_wallet_core::WalletAccount;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("jio-wallet-native {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.iter().any(|a| a == "keygen") {
        let seed = Seed::from_entropy(&[0x42u8; 32], "").expect("seed");
        let acct = WalletAccount::from_master_seed(seed.as_bytes(), 0, 0, Prefix::Testnet);
        println!("{}", acct.address().encode());
        return;
    }
    println!(
        "jio-wallet-native {}\nUsage: jio-wallet-native [keygen|--version]",
        env!("CARGO_PKG_VERSION")
    );
}
