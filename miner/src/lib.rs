//! Multi-threaded CPU miner for `rusty-jio` using `EpochScratchpad` + `HeavyHash` PoW.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use jio_consensus_core::block::Block;
use jio_hashes::Hash;
use jio_pow::{EpochScratchpad, State as PowState};
use jio_rpc_core::RpcApi;
use jio_rpc_core::model::{GetBlockTemplateRequest, SubmitBlockRequest};
use jio_wrpc_client::WrpcClient;
use jio_wrpc_server::WrpcEncoding;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MinerClientError {
    #[error("RPC error: {0}")]
    Rpc(#[from] jio_rpc_core::RpcError),
    #[error("PoW error: {0}")]
    Pow(String),
}

/// Configuration for the standalone [`Miner`].
#[derive(Clone, Debug)]
pub struct MinerConfig {
    pub rpc_addr: SocketAddr,
    pub pay_address: String,
    pub threads: usize,
    pub workers: usize,
    pub worker_delay_ms: u64,
    pub extra_data: Vec<u8>,
    pub max_nonces_per_template: u64,
}

impl MinerConfig {
    pub fn new(rpc_addr: SocketAddr, pay_address: impl Into<String>, threads: usize) -> Self {
        Self {
            rpc_addr,
            pay_address: pay_address.into(),
            threads: threads.max(1),
            workers: 2,
            worker_delay_ms: 0,
            extra_data: b"jio-miner/0.1".to_vec(),
            max_nonces_per_template: 1_000_000,
        }
    }

    pub fn with_workers(mut self, workers: usize) -> Self {
        self.workers = workers.max(1);
        self
    }

    pub fn with_worker_delay_ms(mut self, delay_ms: u64) -> Self {
        self.worker_delay_ms = delay_ms;
        self
    }
}

/// Result of a single template mining round.
#[derive(Clone, Debug)]
pub struct MinedBlockReport {
    pub worker_id: usize,
    pub hash: Hash,
    pub parents_count: usize,
    pub daa_score: u64,
    pub nonce: u64,
    pub hashes_checked: u64,
    pub elapsed: Duration,
}

/// Multi-threaded CPU miner that fetches templates over [`RpcApi`] and solves PoW.
pub struct Miner {
    config: MinerConfig,
    scratchpad: Arc<EpochScratchpad>,
    round_counter: AtomicU64,
}

impl Miner {
    pub fn new(config: MinerConfig, epoch_seed: Hash) -> Self {
        Self {
            config,
            scratchpad: Arc::new(EpochScratchpad::new(epoch_seed)),
            round_counter: AtomicU64::new(0),
        }
    }

    /// Solves a single `block` across `self.config.threads` worker threads.
    pub fn solve_block(
        &self,
        block: &mut Block,
        max_iters: u64,
    ) -> Result<Option<(u64, u64, Duration)>, MinerClientError> {
        let threads = self.config.threads.max(1);
        let found = Arc::new(AtomicBool::new(false));
        let winning_nonce = Arc::new(AtomicU64::new(0));
        let total_hashes = Arc::new(AtomicU64::new(0));
        let header = block.header.clone();
        let per_thread = (max_iters / threads as u64).max(1);
        let started = Instant::now();

        let mut handles = Vec::with_capacity(threads);
        for tid in 0..threads {
            let found = Arc::clone(&found);
            let winning_nonce = Arc::clone(&winning_nonce);
            let total_hashes = Arc::clone(&total_hashes);
            let scratchpad = Arc::clone(&self.scratchpad);
            let header = header.clone();

            handles.push(thread::spawn(move || -> Result<(), String> {
                let state = PowState::with_epoch(&header, scratchpad).map_err(|e| e.to_string())?;
                let mut local_count = 0u64;
                for step in 0..per_thread {
                    if found.load(Ordering::Relaxed) {
                        break;
                    }
                    let nonce = (tid as u64).saturating_add(step.saturating_mul(threads as u64));
                    local_count += 1;
                    let (passed, _) = state.check_pow(nonce);
                    if passed {
                        if !found.swap(true, Ordering::AcqRel) {
                            winning_nonce.store(nonce, Ordering::Release);
                        }
                        break;
                    }
                }
                total_hashes.fetch_add(local_count, Ordering::Relaxed);
                Ok(())
            }));
        }

        for handle in handles {
            match handle.join() {
                Ok(Ok(())) => {}
                Ok(Err(err)) => return Err(MinerClientError::Pow(err)),
                Err(_) => return Err(MinerClientError::Pow("miner worker thread panicked".into())),
            }
        }

        let elapsed = started.elapsed();
        let hashes = total_hashes.load(Ordering::Relaxed);
        if found.load(Ordering::Acquire) {
            let nonce = winning_nonce.load(Ordering::Acquire);
            block.header.nonce = nonce;
            block.header.finalize();
            Ok(Some((nonce, hashes, elapsed)))
        } else {
            Ok(None)
        }
    }

    /// Fetches a template from `rpc`, solves PoW, and submits the mined block.
    pub fn mine_once(
        &self,
        rpc: &dyn RpcApi,
    ) -> Result<Option<MinedBlockReport>, MinerClientError> {
        self.mine_once_for_worker(rpc, 0, self.config.threads)
    }

    /// Fetches a template for `worker_id`, solves PoW with `threads`, and submits the block.
    pub fn mine_once_for_worker(
        &self,
        rpc: &dyn RpcApi,
        worker_id: usize,
        threads: usize,
    ) -> Result<Option<MinedBlockReport>, MinerClientError> {
        let round = self.round_counter.fetch_add(1, Ordering::Relaxed);
        let mut extra_data = self.config.extra_data.clone();
        extra_data.extend_from_slice(&std::process::id().to_le_bytes());
        extra_data.extend_from_slice(&(worker_id as u32).to_le_bytes());
        extra_data.extend_from_slice(&round.to_le_bytes());
        let tmpl = rpc.get_block_template(GetBlockTemplateRequest {
            pay_address: self.config.pay_address.clone(),
            extra_data,
        })?;
        let mut block = tmpl.block;
        let parents_count = block.header.direct_parents().len();
        let daa_score = block.header.daa_score;
        let solved = self.solve_block_with_threads(&mut block, self.config.max_nonces_per_template, threads)?;
        if let Some((nonce, hashes_checked, elapsed)) = solved {
            let submit = rpc.submit_block(SubmitBlockRequest {
                block,
                allow_non_daa_blocks: false,
            })?;
            Ok(Some(MinedBlockReport {
                worker_id,
                hash: submit.hash,
                parents_count,
                daa_score,
                nonce,
                hashes_checked,
                elapsed,
            }))
        } else {
            Ok(None)
        }
    }

    fn solve_block_with_threads(
        &self,
        block: &mut Block,
        max_iters: u64,
        threads: usize,
    ) -> Result<Option<(u64, u64, Duration)>, MinerClientError> {
        if threads == self.config.threads {
            return self.solve_block(block, max_iters);
        }
        let threads = threads.max(1);
        let found = Arc::new(AtomicBool::new(false));
        let winning_nonce = Arc::new(AtomicU64::new(0));
        let total_hashes = Arc::new(AtomicU64::new(0));
        let header = block.header.clone();
        let per_thread = (max_iters / threads as u64).max(1);
        let started = Instant::now();

        let mut handles = Vec::with_capacity(threads);
        for tid in 0..threads {
            let found = Arc::clone(&found);
            let winning_nonce = Arc::clone(&winning_nonce);
            let total_hashes = Arc::clone(&total_hashes);
            let scratchpad = Arc::clone(&self.scratchpad);
            let header = header.clone();

            handles.push(thread::spawn(move || -> Result<(), String> {
                let state = PowState::with_epoch(&header, scratchpad).map_err(|e| e.to_string())?;
                let mut local_count = 0u64;
                for step in 0..per_thread {
                    if found.load(Ordering::Relaxed) {
                        break;
                    }
                    let nonce = (tid as u64).saturating_add(step.saturating_mul(threads as u64));
                    local_count += 1;
                    let (passed, _) = state.check_pow(nonce);
                    if passed {
                        if !found.swap(true, Ordering::AcqRel) {
                            winning_nonce.store(nonce, Ordering::Release);
                        }
                        break;
                    }
                }
                total_hashes.fetch_add(local_count, Ordering::Relaxed);
                Ok(())
            }));
        }

        for handle in handles {
            match handle.join() {
                Ok(Ok(())) => {}
                Ok(Err(err)) => return Err(MinerClientError::Pow(err)),
                Err(_) => return Err(MinerClientError::Pow("miner worker thread panicked".into())),
            }
        }

        let elapsed = started.elapsed();
        let hashes = total_hashes.load(Ordering::Relaxed);
        if found.load(Ordering::Acquire) {
            let nonce = winning_nonce.load(Ordering::Acquire);
            block.header.nonce = nonce;
            block.header.finalize();
            Ok(Some((nonce, hashes, elapsed)))
        } else {
            Ok(None)
        }
    }

    /// Runs `self.config.workers` concurrent BlockDAG template workers over JSON wRPC
    /// until `stop` is set, invoking `on_event` after each round.
    pub fn run_dag_workers<F>(&self, stop: Arc<AtomicBool>, on_event: F)
    where
        F: Fn(Result<Option<MinedBlockReport>, MinerClientError>) + Send + Sync + 'static,
    {
        let workers = self.config.workers.max(1);
        let threads_per_worker = (self.config.threads / workers).max(1);
        let on_event = Arc::new(on_event);
        let mut handles = Vec::with_capacity(workers);

        for worker_id in 0..workers {
            let stop = Arc::clone(&stop);
            let on_event = Arc::clone(&on_event);
            let scratchpad = Arc::clone(&self.scratchpad);
            let config = self.config.clone();

            handles.push(thread::spawn(move || {
                let worker_miner = Miner {
                    config,
                    scratchpad,
                    round_counter: AtomicU64::new(0),
                };
                let client = WrpcClient::new(worker_miner.config.rpc_addr, WrpcEncoding::Json);
                // Slight initial stagger so parallel workers overlap templates mid-flight.
                if worker_id > 0 {
                    thread::sleep(Duration::from_millis((worker_id as u64) * 15));
                }
                while !stop.load(Ordering::Acquire) {
                    let res = worker_miner.mine_once_for_worker(
                        &client,
                        worker_id,
                        threads_per_worker,
                    );
                    let is_err = res.is_err();
                    on_event(res);
                    if is_err {
                        thread::sleep(Duration::from_secs(1));
                    } else if worker_miner.config.worker_delay_ms > 0 {
                        thread::sleep(Duration::from_millis(worker_miner.config.worker_delay_ms));
                    }
                }
            }));
        }

        for h in handles {
            let _ = h.join();
        }
    }

    /// Connects to `self.config.rpc_addr` over JSON wRPC and runs one mining round.
    pub fn mine_once_wrpc(&self) -> Result<Option<MinedBlockReport>, MinerClientError> {
        let client = WrpcClient::new(self.config.rpc_addr, WrpcEncoding::Json);
        self.mine_once(&client)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    use jio_addresses::{Address, Prefix};
    use jio_daemon::{JiopadNode, NodeConfig};
    use jio_wrpc_server::WrpcServer;

    #[test]
    fn multithreaded_miner_mines_and_submits_block_over_wrpc() {
        let node = Arc::new(JiopadNode::new_in_memory(NodeConfig::default()).unwrap());
        let epoch_seed = node.consensus_manager.params().genesis.hash;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let rpc: Arc<dyn RpcApi> = Arc::clone(&node.rpc) as Arc<dyn RpcApi>;
        let server = WrpcServer::new(rpc, WrpcEncoding::Json);
        let srv_thread = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                server.serve_one(&mut stream).unwrap();
            }
        });

        let pay_addr = Address::from_pq_pubkey(Prefix::Testnet, 0x02, b"standalone-miner").encode();
        let miner = Miner::new(MinerConfig::new(addr, pay_addr, 2), epoch_seed);
        let report = miner.mine_once_wrpc().unwrap().expect("block mined");
        assert!(node.consensus_manager.has_block(&report.hash).unwrap());
        srv_thread.join().unwrap();
    }

    #[test]
    fn parallel_dag_workers_mine_multiple_blocks_over_wrpc() {
        let node = Arc::new(JiopadNode::new_in_memory(NodeConfig::default()).unwrap());
        let epoch_seed = node.consensus_manager.params().genesis.hash;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let rpc: Arc<dyn RpcApi> = Arc::clone(&node.rpc) as Arc<dyn RpcApi>;
        let server = WrpcServer::new(rpc, WrpcEncoding::Json);
        let stop = Arc::new(AtomicBool::new(false));
        let srv_stop = Arc::clone(&stop);
        let srv_thread = thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            while !srv_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = server.serve_one(&mut stream);
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let pay_addr = Address::from_pq_pubkey(Prefix::Testnet, 0x02, b"dag-workers").encode();
        let config = MinerConfig::new(addr, pay_addr, 2).with_workers(2);
        let miner = Miner::new(config, epoch_seed);
        let mined = Arc::new(AtomicU64::new(0));
        let mined_ref = Arc::clone(&mined);
        let worker_stop = Arc::clone(&stop);

        miner.run_dag_workers(Arc::clone(&stop), move |res| {
            if let Ok(Some(_)) = res
                && mined_ref.fetch_add(1, Ordering::AcqRel) + 1 >= 4
            {
                worker_stop.store(true, Ordering::Release);
            }
        });
        stop.store(true, Ordering::Release);
        assert!(mined.load(Ordering::Acquire) >= 4);
        srv_thread.join().unwrap();
    }
}
