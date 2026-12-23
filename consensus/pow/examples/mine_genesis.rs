//! Mines a Kaspa-style `GenesisBlock` using the current Unix timestamp (ms) and prints
//! a ready-to-paste `pub const GenesisBlock` definition.
//!
//! Usage:
//!   cargo run --release -p jio-pow --example mine_genesis
//!   cargo run --release -p jio-pow --example mine_genesis -- --bits 0x1e7f_ffff --tag "jio-mainnet"

use std::time::{SystemTime, UNIX_EPOCH};

use jio_consensus_core::config::genesis::GenesisBlock;
use jio_consensus_core::header::Header;
use jio_consensus_core::merkle::calc_hash_merkle_root;
use jio_consensus_core::subnets::SUBNETWORK_ID_COINBASE;
use jio_consensus_core::tx::Transaction;
use jio_hashes::ZERO_HASH;
use jio_pow::State;

fn parse_bits(raw: &str) -> u32 {
    let trimmed = raw.trim().trim_start_matches("0x").trim_start_matches("0X");
    let clean: String = trimmed.chars().filter(|&c| c != '_').collect();
    u32::from_str_radix(&clean, 16).expect("invalid hex --bits value")
}

fn main() {
    let mut bits = 0x1e7f_ffff_u32;
    let mut tag = String::from("jio-mainnet");
    let mut timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after UNIX_EPOCH")
        .as_millis() as u64;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bits" => {
                let val = args.next().expect("missing value for --bits");
                bits = parse_bits(&val);
            }
            "--tag" => {
                tag = args.next().expect("missing value for --tag");
            }
            "--timestamp" => {
                let val = args.next().expect("missing value for --timestamp");
                timestamp = val.parse().expect("invalid u64 --timestamp");
            }
            other => panic!("unknown argument: {other}"),
        }
    }

    let mut payload = Vec::with_capacity(20 + tag.len());
    payload.extend_from_slice(&0_u64.to_le_bytes()); // Blue score = 0
    payload.extend_from_slice(&100_000_000_u64.to_le_bytes()); // Subsidy
    payload.extend_from_slice(&0_u16.to_le_bytes()); // Script version = 0
    payload.push(0x01); // Varint
    payload.push(0x00); // OP-FALSE
    payload.extend_from_slice(tag.as_bytes());
    let payload_static: &'static [u8] = Box::leak(payload.into_boxed_slice());

    let coinbase = Transaction::new(
        0,
        Vec::new(),
        Vec::new(),
        0,
        SUBNETWORK_ID_COINBASE,
        0,
        payload_static.to_vec(),
    );
    let hash_merkle_root = calc_hash_merkle_root(std::iter::once(&coinbase), false);

    let base = GenesisBlock {
        hash: ZERO_HASH,
        version: 0,
        hash_merkle_root,
        utxo_commitment: ZERO_HASH,
        timestamp,
        bits,
        nonce: 0,
        daa_score: 0,
        coinbase_payload: payload_static,
    };
    let mut header = Header::from(&base);
    let state = State::try_new(&header).expect("valid PoW state");

    let nonce = (0_u64..)
        .find(|&n| state.check_pow(n).0)
        .expect("nonce search exhausted");

    header.nonce = nonce;
    header.finalize();

    println!("// Mined genesis block ({tag})");
    println!("pub const GENESIS: GenesisBlock = GenesisBlock {{");
    println!("    hash: Hash::from_bytes({:?}),", header.hash.as_bytes());
    println!("    version: {},", header.version);
    println!(
        "    hash_merkle_root: Hash::from_bytes({:?}),",
        header.hash_merkle_root.as_bytes()
    );
    println!("    utxo_commitment: EMPTY_QUHASH,");
    println!("    timestamp: {timestamp},");
    println!("    bits: {bits:#010x},");
    println!("    nonce: {nonce},");
    println!("    daa_score: 0,");
    println!("    coinbase_payload: &{:?},", base.coinbase_payload);
    println!("}};");
}
