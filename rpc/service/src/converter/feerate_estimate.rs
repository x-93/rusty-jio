use jio_mining::mempool::Mempool;
use jio_rpc_core::model::{RpcFeeEstimate, RpcFeerateBucket};

/// Computes fee estimate buckets from the live mempool state.
pub fn compute_fee_estimate(mempool: &Mempool) -> RpcFeeEstimate {
    let entries = mempool.prioritized_entries();
    let max_rate = entries
        .iter()
        .map(|(_, e)| e.fee / e.mass.max(1))
        .max()
        .unwrap_or(1)
        .max(1);

    RpcFeeEstimate {
        priority_bucket: RpcFeerateBucket {
            feerate: max_rate,
            estimated_seconds: 1,
        },
        normal_buckets: vec![RpcFeerateBucket {
            feerate: (max_rate / 2).max(1),
            estimated_seconds: 2,
        }],
        low_buckets: vec![RpcFeerateBucket {
            feerate: 1,
            estimated_seconds: 5,
        }],
    }
}
