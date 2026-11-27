use crate::api::counters::ConsensusCountersSnapshot;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConsensusStats {
    pub counters: ConsensusCountersSnapshot,
    pub virtual_daa_score: u64,
    pub past_median_time: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VirtualStateStats {
    pub num_parents: u32,
    pub daa_score: u64,
    pub bits: u32,
    pub past_median_time: u64,
}
