use borsh::{BorshDeserialize, BorshSerialize};

/// Circulating supply snapshot stored by `utxoindex`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct CirculatingSupply(pub u64);
