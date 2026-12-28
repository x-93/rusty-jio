use crate::model::stores::{
    block_window_cache::BlockWindowHeap,
    ghostdag::{GhostdagData, GhostdagStoreReader},
    headers::HeaderStoreReader,
};
use jio_consensus_core::{
    BlockHashSet, BlueWorkType, HashMapCustomHasher,
    config::params::MIN_DIFFICULTY_WINDOW_LEN,
    errors::difficulty::{DifficultyError, DifficultyResult},
};
use jio_database::errors::DbError;
use jio_math::{Uint256, Uint320};
use std::{
    cmp::{Ordering, max},
    iter::once_with,
    ops::Deref,
    sync::Arc,
};

use super::ghostdag::ordering::SortableBlock;
use itertools::Itertools;

trait DifficultyManagerExtension {
    fn headers_store(&self) -> &dyn HeaderStoreReader;

    #[inline]
    fn internal_calc_daa_score(
        &self,
        ghostdag_data: &GhostdagData,
        mergeset_non_daa: &BlockHashSet,
    ) -> Result<u64, DbError> {
        let sp_daa_score = self
            .headers_store()
            .get_daa_score(ghostdag_data.selected_parent)?;
        let delta = ghostdag_data
            .mergeset_size()
            .saturating_sub(mergeset_non_daa.len()) as u64;
        Ok(sp_daa_score.saturating_add(delta))
    }

    fn get_difficulty_blocks(
        &self,
        window: &BlockWindowHeap,
    ) -> Result<Vec<DifficultyBlock>, DbError> {
        let mut out = Vec::with_capacity(window.len());
        for item in window {
            let data = self.headers_store().get_compact_header_data(item.0.hash)?;
            out.push(DifficultyBlock {
                timestamp: data.timestamp,
                bits: data.bits,
                sortable_block: item.0.clone(),
            });
        }
        Ok(out)
    }

    fn internal_estimate_network_hashes_per_second(
        &self,
        window: &BlockWindowHeap,
    ) -> DifficultyResult<u64> {
        // TODO: perhaps move this const
        const MIN_WINDOW_SIZE: usize = 1000;
        let window_size = window.len();
        if window_size < MIN_WINDOW_SIZE {
            return Err(DifficultyError::UnderMinWindowSizeAllowed(
                window_size,
                MIN_WINDOW_SIZE,
            ));
        }
        let difficulty_blocks = self
            .get_difficulty_blocks(window)
            .map_err(|_| DifficultyError::OutOfRange)?;
        let (min_ts, max_ts) = difficulty_blocks
            .iter()
            .map(|x| x.timestamp)
            .minmax()
            .into_option()
            .ok_or(DifficultyError::OutOfRange)?;
        if min_ts == max_ts {
            return Err(DifficultyError::EmptyTimestampRange);
        }
        let window_duration = (max_ts.saturating_sub(min_ts)) / 1000; // Divided by 1000 to convert milliseconds to seconds
        if window_duration == 0 {
            return Ok(0);
        }

        let (min_blue_work, max_blue_work) = difficulty_blocks
            .iter()
            .map(|x| x.sortable_block.blue_work)
            .minmax()
            .into_option()
            .ok_or(DifficultyError::OutOfRange)?;

        Ok(((max_blue_work - min_blue_work) / window_duration).as_u64())
    }

    #[inline]
    fn check_min_difficulty_window_len(
        difficulty_window_size: usize,
        min_difficulty_window_len: usize,
    ) -> DifficultyResult<()> {
        if MIN_DIFFICULTY_WINDOW_LEN <= min_difficulty_window_len
            && min_difficulty_window_len <= difficulty_window_size
        {
            Ok(())
        } else {
            Err(DifficultyError::UnderMinWindowSizeAllowed(
                min_difficulty_window_len,
                MIN_DIFFICULTY_WINDOW_LEN,
            ))
        }
    }
}

/// A difficulty manager conforming to the legacy golang implementation
/// based on full, hence un-sampled, windows
#[derive(Clone)]
pub struct FullDifficultyManager<T: HeaderStoreReader> {
    headers_store: Arc<T>,
    genesis_bits: u32,
    max_difficulty_target: Uint320,
    #[allow(dead_code)]
    difficulty_window_size: usize,
    min_difficulty_window_len: usize,
    target_time_per_block: u64,
}

impl<T: HeaderStoreReader> FullDifficultyManager<T> {
    pub fn new(
        headers_store: Arc<T>,
        genesis_bits: u32,
        max_difficulty_target: Uint256,
        difficulty_window_size: usize,
        min_difficulty_window_len: usize,
        target_time_per_block: u64,
    ) -> DifficultyResult<Self> {
        Self::check_min_difficulty_window_len(difficulty_window_size, min_difficulty_window_len)?;
        Ok(Self {
            headers_store,
            genesis_bits,
            max_difficulty_target: max_difficulty_target.into(),
            difficulty_window_size,
            min_difficulty_window_len,
            target_time_per_block,
        })
    }

    pub fn calc_daa_score_and_mergeset_non_daa_blocks<'a>(
        &'a self,
        window: &BlockWindowHeap,
        ghostdag_data: &GhostdagData,
        store: &'a (impl GhostdagStoreReader + ?Sized),
    ) -> Result<(u64, BlockHashSet), DbError> {
        // If the window is empty, all the mergeset goes in the non-DAA set, hence a default lowest block with maximum blue work.
        let default_lowest_block = SortableBlock {
            hash: Default::default(),
            blue_work: BlueWorkType::MAX,
        };
        let window_lowest_block = window.peek().map(|x| &x.0).unwrap_or(&default_lowest_block);
        let mergeset_non_daa: BlockHashSet = ghostdag_data
            .ascending_mergeset_without_selected_parent(store)
            .chain(once_with(|| {
                let selected_parent_hash = ghostdag_data.selected_parent;
                SortableBlock {
                    hash: selected_parent_hash,
                    blue_work: store
                        .get_blue_work(selected_parent_hash)
                        .unwrap_or_default(),
                }
            }))
            .take_while(|sortable_block| sortable_block < window_lowest_block)
            .map(|sortable_block| sortable_block.hash)
            .collect();

        Ok((
            self.internal_calc_daa_score(ghostdag_data, &mergeset_non_daa)?,
            mergeset_non_daa,
        ))
    }

    pub fn calculate_difficulty_bits(&self, window: &BlockWindowHeap) -> DifficultyResult<u32> {
        let mut difficulty_blocks = self
            .get_difficulty_blocks(window)
            .map_err(|_| DifficultyError::OutOfRange)?;

        // Until there are enough blocks for a valid calculation the difficulty should remain constant.
        if difficulty_blocks.len() < self.min_difficulty_window_len {
            return Ok(self.genesis_bits);
        }

        let (min_ts_index, max_ts_index) = difficulty_blocks
            .iter()
            .position_minmax()
            .into_option()
            .ok_or(DifficultyError::OutOfRange)?;

        let min_ts = difficulty_blocks[min_ts_index].timestamp;
        let max_ts = difficulty_blocks[max_ts_index].timestamp;

        // We remove the minimal block because we want the average target for the internal window.
        difficulty_blocks.swap_remove(min_ts_index);

        // We need Uint320 to avoid overflow when summing and multiplying by the window size.
        let difficulty_blocks_len = difficulty_blocks.len() as u64;
        if difficulty_blocks_len == 0 || self.target_time_per_block == 0 {
            return Err(DifficultyError::OutOfRange);
        }
        let targets_sum: Uint320 = difficulty_blocks
            .into_iter()
            .map(|diff_block| Uint320::from(Uint256::from_compact_target_bits(diff_block.bits)))
            .sum();
        let average_target = targets_sum / difficulty_blocks_len;
        let new_target = average_target * max(max_ts.saturating_sub(min_ts), 1)
            / self
                .target_time_per_block
                .saturating_mul(difficulty_blocks_len)
                .max(1);
        Ok(
            Uint256::try_from(new_target.min(self.max_difficulty_target))
                .map_err(|_| DifficultyError::OutOfRange)?
                .compact_target_bits(),
        )
    }

    pub fn estimate_network_hashes_per_second(
        &self,
        window: &BlockWindowHeap,
    ) -> DifficultyResult<u64> {
        self.internal_estimate_network_hashes_per_second(window)
    }
}

impl<T: HeaderStoreReader> DifficultyManagerExtension for FullDifficultyManager<T> {
    fn headers_store(&self) -> &dyn HeaderStoreReader {
        self.headers_store.deref()
    }
}

/// A difficulty manager implementing [KIP-0004](https://github.com/jionet/kips/blob/master/kip-0004.md),
/// so based on sampled windows
#[derive(Clone)]
pub struct SampledDifficultyManager<T: HeaderStoreReader> {
    headers_store: Arc<T>,
    genesis_bits: u32,
    max_difficulty_target: Uint320,
    #[allow(dead_code)]
    difficulty_window_size: usize,
    min_difficulty_window_len: usize,
    difficulty_sample_rate: u64,
    target_time_per_block: u64,
}

impl<T: HeaderStoreReader> SampledDifficultyManager<T> {
    pub fn new(
        headers_store: Arc<T>,
        genesis_bits: u32,
        max_difficulty_target: Uint256,
        difficulty_window_size: usize,
        min_difficulty_window_len: usize,
        difficulty_sample_rate: u64,
        target_time_per_block: u64,
    ) -> DifficultyResult<Self> {
        Self::check_min_difficulty_window_len(difficulty_window_size, min_difficulty_window_len)?;
        Ok(Self {
            headers_store,
            genesis_bits,
            max_difficulty_target: max_difficulty_target.into(),
            difficulty_window_size,
            min_difficulty_window_len,
            difficulty_sample_rate,
            target_time_per_block,
        })
    }

    #[inline]
    #[must_use]
    pub fn difficulty_full_window_size(&self) -> u64 {
        self.difficulty_window_size as u64 * self.difficulty_sample_rate
    }

    /// Returns the DAA window lowest accepted blue score
    #[inline]
    #[must_use]
    pub fn lowest_daa_blue_score(&self, ghostdag_data: &GhostdagData) -> u64 {
        let difficulty_full_window_size = self.difficulty_full_window_size();
        ghostdag_data.blue_score.max(difficulty_full_window_size) - difficulty_full_window_size
    }

    #[inline]
    pub fn calc_daa_score(
        &self,
        ghostdag_data: &GhostdagData,
        mergeset_non_daa: &BlockHashSet,
    ) -> Result<u64, DbError> {
        self.internal_calc_daa_score(ghostdag_data, mergeset_non_daa)
    }

    pub fn calc_daa_score_and_mergeset_non_daa_blocks(
        &self,
        ghostdag_data: &GhostdagData,
        store: &(impl GhostdagStoreReader + ?Sized),
    ) -> Result<(u64, BlockHashSet), DbError> {
        let lowest_daa_blue_score = self.lowest_daa_blue_score(ghostdag_data);
        let mut mergeset_non_daa = BlockHashSet::new();
        for hash in ghostdag_data.unordered_mergeset() {
            if store.get_blue_score(hash)? < lowest_daa_blue_score {
                mergeset_non_daa.insert(hash);
            }
        }
        Ok((
            self.internal_calc_daa_score(ghostdag_data, &mergeset_non_daa)?,
            mergeset_non_daa,
        ))
    }

    pub fn calculate_difficulty_bits(&self, window: &BlockWindowHeap) -> DifficultyResult<u32> {
        let mut difficulty_blocks = self
            .get_difficulty_blocks(window)
            .map_err(|_| DifficultyError::OutOfRange)?;

        // Until there are enough blocks for a valid calculation the difficulty should remain constant.
        if difficulty_blocks.len() < self.min_difficulty_window_len {
            return Ok(self.genesis_bits);
        }

        let (min_ts_index, max_ts_index) = difficulty_blocks
            .iter()
            .position_minmax()
            .into_option()
            .ok_or(DifficultyError::OutOfRange)?;

        let min_ts = difficulty_blocks[min_ts_index].timestamp;
        let max_ts = difficulty_blocks[max_ts_index].timestamp;

        // We remove the minimal block because we want the average target for the internal window.
        difficulty_blocks.swap_remove(min_ts_index);

        // We need Uint320 to avoid overflow when summing and multiplying by the window size.
        let difficulty_blocks_len = difficulty_blocks.len() as u64;
        if difficulty_blocks_len == 0
            || self.target_time_per_block == 0
            || self.difficulty_sample_rate == 0
        {
            return Err(DifficultyError::OutOfRange);
        }
        let targets_sum: Uint320 = difficulty_blocks
            .into_iter()
            .map(|diff_block| Uint320::from(Uint256::from_compact_target_bits(diff_block.bits)))
            .sum();
        let average_target = targets_sum / difficulty_blocks_len;
        let measured_duration = max(max_ts.saturating_sub(min_ts), 1);
        let expected_duration = self
            .target_time_per_block
            .saturating_mul(self.difficulty_sample_rate)
            .saturating_mul(difficulty_blocks_len)
            .max(1);
        let new_target = average_target * measured_duration / expected_duration;
        Ok(
            Uint256::try_from(new_target.min(self.max_difficulty_target))
                .map_err(|_| DifficultyError::OutOfRange)?
                .compact_target_bits(),
        )
    }

    pub fn estimate_network_hashes_per_second(
        &self,
        window: &BlockWindowHeap,
    ) -> DifficultyResult<u64> {
        self.internal_estimate_network_hashes_per_second(window)
    }
}

impl<T: HeaderStoreReader> DifficultyManagerExtension for SampledDifficultyManager<T> {
    fn headers_store(&self) -> &dyn HeaderStoreReader {
        self.headers_store.deref()
    }
}

pub fn calc_work(bits: u32) -> BlueWorkType {
    let target = Uint256::from_compact_target_bits(bits);
    // Source: https://github.com/bitcoin/bitcoin/blob/2e34374bf3e12b37b0c66824a6c998073cdfab01/src/chain.cpp#L131
    // We need to compute 2**256 / (bnTarget+1), but we can't represent 2**256
    // as it's too large for an arith_uint256. However, as 2**256 is at least as large
    // as bnTarget+1, it is equal to ((2**256 - bnTarget - 1) / (bnTarget+1)) + 1,
    // or ~bnTarget / (bnTarget+1) + 1.

    if target.is_zero() || target == Uint256::MAX {
        return BlueWorkType::from_u64(1);
    }
    let res = (!target / (target + 1)) + 1;
    res.try_into().unwrap_or(BlueWorkType::MAX)
}

/// Computes the next compact difficulty `bits` over a DAA window of `(timestamps, targets)`.
///
/// Clamps measured duration to `[expected_ms / 4, expected_ms * 4]` and floors the resulting
/// target to `[1, max_target]` so compact target encoding can never underflow to invalid `0`.
/// For KIP-0004 sampled-window scaling (dropping the min-timestamp block and scaling by
/// `difficulty_sample_rate`), see [`calc_next_difficulty_bits_sampled`].
pub fn calc_next_difficulty_bits(
    window_timestamps_ms: &[u64],
    window_targets: &[Uint256],
    target_block_time_ms: u64,
    max_target: Uint256,
) -> DifficultyResult<u32> {
    if window_timestamps_ms.is_empty()
        || window_timestamps_ms.len() != window_targets.len()
        || target_block_time_ms == 0
        || max_target.is_zero()
    {
        return Err(DifficultyError::OutOfRange);
    }
    if window_timestamps_ms.len() == 1 {
        let single = window_targets[0].min(max_target);
        if single.is_zero() {
            return Err(DifficultyError::OutOfRange);
        }
        return Ok(single.compact_target_bits());
    }

    let (min_ts, max_ts) = window_timestamps_ms
        .iter()
        .copied()
        .minmax()
        .into_option()
        .ok_or(DifficultyError::OutOfRange)?;
    let actual_ms = max(max_ts.saturating_sub(min_ts), 1);
    let expected_ms = target_block_time_ms
        .saturating_mul((window_timestamps_ms.len() - 1) as u64)
        .max(1);

    let targets_sum: Uint320 = window_targets.iter().copied().map(Uint320::from).sum();
    let average_target = targets_sum / (window_targets.len() as u64);
    if average_target.is_zero() {
        return Err(DifficultyError::OutOfRange);
    }
    let clamped_actual = actual_ms
        .clamp(expected_ms / 4, expected_ms.saturating_mul(4))
        .max(1);
    let new_target = (average_target * clamped_actual / expected_ms).max(Uint320::from(1_u64));
    let max_u320: Uint320 = max_target.into();
    Ok(Uint256::try_from(new_target.min(max_u320))
        .unwrap_or(max_target)
        .compact_target_bits())
}

/// KIP-0004 aligned sampled-window difficulty adjustment matching [`SampledDifficultyManager`]:
/// drops the minimum-timestamp block before averaging targets, scales `expected_ms` by
/// `difficulty_sample_rate`, clamps `measured_ms` to `[expected_ms / 4, expected_ms * 4]`,
/// and guarantees a valid non-zero target in `[1, max_target]`.
pub fn calc_next_difficulty_bits_sampled(
    window_timestamps_ms: &[u64],
    window_targets: &[Uint256],
    target_block_time_ms: u64,
    difficulty_sample_rate: u64,
    max_target: Uint256,
) -> DifficultyResult<u32> {
    if window_timestamps_ms.is_empty()
        || window_timestamps_ms.len() != window_targets.len()
        || target_block_time_ms == 0
        || difficulty_sample_rate == 0
        || max_target.is_zero()
    {
        return Err(DifficultyError::OutOfRange);
    }
    if window_timestamps_ms.len() == 1 {
        let single = window_targets[0].min(max_target);
        if single.is_zero() {
            return Err(DifficultyError::OutOfRange);
        }
        return Ok(single.compact_target_bits());
    }

    let (min_idx, max_idx) = window_timestamps_ms
        .iter()
        .position_minmax()
        .into_option()
        .ok_or(DifficultyError::OutOfRange)?;
    let min_ts = window_timestamps_ms
        .get(min_idx)
        .copied()
        .ok_or(DifficultyError::OutOfRange)?;
    let max_ts = window_timestamps_ms
        .get(max_idx)
        .copied()
        .ok_or(DifficultyError::OutOfRange)?;
    let measured_ms = max(max_ts.saturating_sub(min_ts), 1);

    let remaining_len = (window_targets.len() - 1) as u64;
    let targets_sum: Uint320 = window_targets
        .iter()
        .enumerate()
        .filter(|&(idx, _)| idx != min_idx)
        .map(|(_, &t)| Uint320::from(t))
        .sum();
    let average_target = targets_sum / remaining_len;
    if average_target.is_zero() {
        return Err(DifficultyError::OutOfRange);
    }

    let expected_ms = target_block_time_ms
        .saturating_mul(difficulty_sample_rate)
        .saturating_mul(remaining_len)
        .max(1);
    let clamped_measured = measured_ms
        .clamp(expected_ms / 4, expected_ms.saturating_mul(4))
        .max(1);
    let new_target = (average_target * clamped_measured / expected_ms).max(Uint320::from(1_u64));
    let max_u320: Uint320 = max_target.into();
    Ok(Uint256::try_from(new_target.min(max_u320))
        .unwrap_or(max_target)
        .compact_target_bits())
}

#[derive(Eq)]
struct DifficultyBlock {
    timestamp: u64,
    bits: u32,
    sortable_block: SortableBlock,
}

impl PartialEq for DifficultyBlock {
    fn eq(&self, other: &Self) -> bool {
        // If the sortable blocks are equal the timestamps and bits that are associated with the block are equal for sure.
        self.sortable_block == other.sortable_block
    }
}

impl PartialOrd for DifficultyBlock {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for DifficultyBlock {
    fn cmp(&self, other: &Self) -> Ordering {
        self.timestamp
            .cmp(&other.timestamp)
            .then_with(|| self.sortable_block.cmp(&other.sortable_block))
    }
}

#[cfg(test)]
mod tests {
    use jio_consensus_core::config::params::MAINNET_PARAMS;
    use jio_database::MemoryStore;

    use super::*;
    use crate::consensus::ConsensusEngine;

    #[test]
    fn difficulty_managers_reject_invalid_min_window_len() {
        let engine = ConsensusEngine::new(MAINNET_PARAMS, MemoryStore::new()).expect("engine");
        assert!(matches!(
            FullDifficultyManager::new(
                Arc::clone(&engine.storage().headers),
                MAINNET_PARAMS.genesis.bits,
                MAINNET_PARAMS.max_difficulty_target,
                20,
                1, // below MIN_DIFFICULTY_WINDOW_LEN
                1000,
            ),
            Err(DifficultyError::UnderMinWindowSizeAllowed(
                1,
                MIN_DIFFICULTY_WINDOW_LEN
            ))
        ));
        assert!(matches!(
            SampledDifficultyManager::new(
                Arc::clone(&engine.storage().headers),
                MAINNET_PARAMS.genesis.bits,
                MAINNET_PARAMS.max_difficulty_target,
                10,
                15, // above difficulty_window_size
                4,
                1000,
            ),
            Err(DifficultyError::UnderMinWindowSizeAllowed(
                15,
                MIN_DIFFICULTY_WINDOW_LEN
            ))
        ));
    }

    #[test]
    fn difficulty_clamping_zero_floor_and_sampled_rate_alignment() {
        let base_target = Uint256::from_compact_target_bits(0x1e0f_ffff);
        let max_target = MAINNET_PARAMS.max_difficulty_target;

        // Invalid inputs fail cleanly with OutOfRange.
        assert_eq!(
            calc_next_difficulty_bits(&[], &[], 1_000, max_target),
            Err(DifficultyError::OutOfRange)
        );
        assert_eq!(
            calc_next_difficulty_bits(&[100, 200], &[base_target], 1_000, max_target),
            Err(DifficultyError::OutOfRange)
        );
        assert_eq!(
            calc_next_difficulty_bits(
                &[100, 200],
                &[Uint256::ZERO, Uint256::ZERO],
                1_000,
                max_target
            ),
            Err(DifficultyError::OutOfRange)
        );
        assert_eq!(
            calc_next_difficulty_bits_sampled(
                &[100, 200],
                &[base_target, base_target],
                1_000,
                0,
                max_target
            ),
            Err(DifficultyError::OutOfRange)
        );

        // Extreme fast timestamps clamp downward to at most 4x harder (target / 4), never 0.
        let fast_bits =
            calc_next_difficulty_bits(&[1_000, 1_001, 1_002], &[base_target; 3], 1_000, max_target)
                .expect("fast clamp");
        let fast_target = Uint256::from_compact_target_bits(fast_bits);
        assert!(!fast_target.is_zero());
        assert!(fast_target <= base_target);

        // Extreme slow timestamps clamp upward to at most 4x easier (and <= max_target).
        let slow_bits = calc_next_difficulty_bits(
            &[0, 100_000_000, 200_000_000],
            &[base_target; 3],
            1_000,
            max_target,
        )
        .expect("slow clamp");
        let slow_target = Uint256::from_compact_target_bits(slow_bits);
        assert!(slow_target >= base_target);
        assert!(slow_target <= max_target);

        // Sampled difficulty drops min-timestamp block target and scales by sample_rate.
        let ts = [1_000, 5_000, 9_000];
        let outlier_target = Uint256::from_u64(1);
        let targets = [outlier_target, base_target, base_target];
        let sampled_bits =
            calc_next_difficulty_bits_sampled(&ts, &targets, 100, 40, max_target).expect("sampled");
        // expected_ms = 100 * 40 * 2 = 8_000 == measured_ms (9_000 - 1_000), and outlier at min_idx dropped!
        assert_eq!(Uint256::from_compact_target_bits(sampled_bits), base_target);
    }
}
