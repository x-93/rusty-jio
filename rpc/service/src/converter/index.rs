use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_database::KeyValueStore;
use jio_index_core::UtxoIndexApi;
use jio_rpc_core::model::{
    AddressBalanceEntry, RpcAddressTxEntry, RpcUtxoEntry, RpcUtxosByAddressesEntry,
};
use jio_rpc_core::{RpcError, RpcResult};
use jio_utxoindex::UtxoIndex;

pub fn decode_address_spk(addr_str: &str) -> RpcResult<ScriptPublicKey> {
    let addr = jio_addresses::Address::decode(addr_str)
        .map_err(|e| RpcError::InvalidRequest(format!("invalid address: {e}")))?;
    Ok(ScriptPublicKey::new(0, addr.payload))
}

pub fn get_balances<S: KeyValueStore>(
    index: &UtxoIndex<S>,
    addresses: Vec<String>,
) -> RpcResult<Vec<AddressBalanceEntry>> {
    let mut entries = Vec::with_capacity(addresses.len());
    for addr_str in addresses {
        let spk = decode_address_spk(&addr_str)?;
        let balance = index.get_balance_by_script(&spk);
        entries.push(AddressBalanceEntry {
            address: addr_str,
            balance,
        });
    }
    Ok(entries)
}

pub fn get_utxos<S: KeyValueStore>(
    index: &UtxoIndex<S>,
    addresses: Vec<String>,
) -> RpcResult<Vec<RpcUtxosByAddressesEntry>> {
    let mut entries = Vec::new();
    for addr_str in addresses {
        let spk = decode_address_spk(&addr_str)?;
        for item in index.get_utxos_by_script(&spk) {
            entries.push(RpcUtxosByAddressesEntry {
                address: addr_str.clone(),
                outpoint: item.outpoint,
                utxo_entry: RpcUtxoEntry::from(&item.entry),
            });
        }
    }
    Ok(entries)
}

pub fn get_tx_history<S: KeyValueStore>(
    index: &UtxoIndex<S>,
    addresses: Vec<String>,
    limit: usize,
    offset: usize,
) -> RpcResult<(u64, Vec<RpcAddressTxEntry>)> {
    let mut total_count = 0_u64;
    let mut out = Vec::new();
    for addr_str in addresses {
        let spk = decode_address_spk(&addr_str)?;
        let (cnt, page) = index.get_tx_history_by_script(&spk, limit, offset);
        total_count = total_count.saturating_add(cnt);
        for item in page {
            out.push(RpcAddressTxEntry {
                address: addr_str.clone(),
                transaction_id: item.transaction_id,
                block_hash: jio_consensus_core::Hash::ZERO,
                block_daa_score: item.block_daa_score,
                timestamp: 0,
                transaction: None,
            });
        }
    }
    Ok((total_count, out))
}
