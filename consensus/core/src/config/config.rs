use std::ops::Deref;
use super::constants::perf::{PerfParams, PERF_PARAMS};
use super::params::Params;

#[derive(Clone, Debug)]
pub struct Config {
    pub params: Params,
    pub perf: PerfParams,
    pub process_genesis: bool,
    pub skip_proof_of_work: bool,
}

impl Deref for Config {
    type Target = Params;
    fn deref(&self) -> &Self::Target {
        &self.params
    }
}

impl Config {
    pub fn new(params: Params) -> Self {
        Self {
            params,
            perf: PERF_PARAMS,
            process_genesis: true,
            skip_proof_of_work: false,
        }
    }

    pub fn to_builder(&self) -> ConfigBuilder {
        ConfigBuilder {
            params: self.params.clone(),
            perf: self.perf.clone(),
            process_genesis: self.process_genesis,
            skip_proof_of_work: self.skip_proof_of_work,
        }
    }

    pub fn is_nearly_synced(&self, sink_timestamp: u64) -> bool {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        now.saturating_sub(sink_timestamp) < 7_200_000
    }
}

pub struct ConfigBuilder {
    params: Params,
    perf: PerfParams,
    process_genesis: bool,
    skip_proof_of_work: bool,
}

impl ConfigBuilder {
    pub fn new(params: Params) -> Self {
        Self {
            params,
            perf: PERF_PARAMS,
            process_genesis: true,
            skip_proof_of_work: false,
        }
    }

    pub fn skip_proof_of_work(mut self) -> Self {
        self.skip_proof_of_work = true;
        self
    }

    pub fn skip_adding_genesis(mut self) -> Self {
        self.process_genesis = false;
        self
    }

    pub fn perf(mut self, perf: PerfParams) -> Self {
        self.perf = perf;
        self
    }

    pub fn edit_consensus_params<F: FnOnce(&mut Params)>(mut self, op: F) -> Self {
        op(&mut self.params);
        self
    }

    pub fn build(self) -> Config {
        Config {
            params: self.params,
            perf: self.perf,
            process_genesis: self.process_genesis,
            skip_proof_of_work: self.skip_proof_of_work,
        }
    }
}
