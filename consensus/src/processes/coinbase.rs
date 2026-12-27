use jio_consensus_core::{
    BlockHashMap, BlockHashSet,
    coinbase::*,
    constants::TX_VERSION,
    errors::coinbase::{CoinbaseError, CoinbaseResult},
    subnets,
    tx::{ScriptPublicKey, Transaction, TransactionOutput},
};

use crate::model::stores::ghostdag::GhostdagData;

pub const DEFAULT_MAX_COINBASE_SCRIPT_PUBKEY_LEN: u8 = 150;
pub const DEFAULT_MAX_COINBASE_PAYLOAD_LEN: usize = 4_096;
const LEGACY_MAX_COINBASE_PAYLOAD_LEN: usize = 204;

const LENGTH_OF_BLUE_SCORE: usize = size_of::<u64>();
const LENGTH_OF_SUBSIDY: usize = size_of::<u64>();
const LENGTH_OF_SCRIPT_PUB_KEY_VERSION: usize = size_of::<u16>();
const LENGTH_OF_SCRIPT_PUB_KEY_LENGTH: usize = size_of::<u8>();

const MIN_PAYLOAD_LENGTH: usize = LENGTH_OF_BLUE_SCORE
    + LENGTH_OF_SUBSIDY
    + LENGTH_OF_SCRIPT_PUB_KEY_VERSION
    + LENGTH_OF_SCRIPT_PUB_KEY_LENGTH;

// We define a year as 365.25 days and a month as 365.25 / 12 = 30.4375
// SECONDS_PER_MONTH = 30.4375 * 24 * 60 * 60
const SECONDS_PER_MONTH: u64 = 2629800;

pub const SUBSIDY_BY_MONTH_TABLE_SIZE: usize = 426;
pub type SubsidyByMonthTable = [u64; SUBSIDY_BY_MONTH_TABLE_SIZE];

#[derive(Clone)]
pub struct CoinbaseManager {
    coinbase_payload_script_public_key_max_len: u8,
    max_coinbase_payload_len: usize,
    deflationary_phase_daa_score: u64,
    pre_deflationary_phase_base_subsidy: u64,
    #[allow(dead_code)]
    target_time_per_block: u64,
    #[allow(dead_code)]
    target_time_per_block_us: u64,
    bps: u64,

    /// Precomputed number of blocks per month
    blocks_per_month: u64,

    /// Precomputed subsidy by month table
    subsidy_by_month_table: SubsidyByMonthTable,
}

/// Struct used to streamline payload parsing
struct PayloadParser<'a> {
    remaining: &'a [u8], // The unparsed remainder
}

impl<'a> PayloadParser<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { remaining: data }
    }

    /// Reads and advances by `N` bytes without panicking.
    fn take_array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (&chunk, remaining) = self.remaining.split_first_chunk::<N>()?;
        self.remaining = remaining;
        Some(chunk)
    }

    /// Returns a slice with the first `n` bytes of `remaining`, advancing `remaining`.
    fn take(&mut self, n: usize) -> &[u8] {
        let (segment, remaining) = self.remaining.split_at(n);
        self.remaining = remaining;
        segment
    }
}

impl CoinbaseManager {
    /// Constructs a [`CoinbaseManager`] from a target block time in milliseconds.
    ///
    /// Exact for rates dividing `1000` (e.g., 1 BPS -> `1000` ms, 10 BPS -> `100` ms).
    /// For fractional-millisecond rates such as 16 BPS (`62` ms) and 32 BPS (`31` ms),
    /// derives the exact integer BPS rate (`1000 / target_time_per_block`) and microsecond
    /// interval (`62_500` µs / `31_250` µs) without panicking. Callers with exact microsecond
    /// timing should prefer [`Self::try_new_with_target_time_us`] or [`Self::new_with_bps`].
    pub fn new(
        coinbase_payload_script_public_key_max_len: u8,
        max_coinbase_payload_len: usize,
        deflationary_phase_daa_score: u64,
        pre_deflationary_phase_base_subsidy: u64,
        target_time_per_block: u64,
    ) -> Self {
        let bps = 1000_u64.checked_div(target_time_per_block).unwrap_or(1).max(1);
        let target_time_per_block_us = (1_000_000 / bps).max(1);
        Self::build(
            coinbase_payload_script_public_key_max_len,
            max_coinbase_payload_len,
            deflationary_phase_daa_score,
            pre_deflationary_phase_base_subsidy,
            target_time_per_block,
            target_time_per_block_us,
            bps,
        )
    }

    /// Constructs a [`CoinbaseManager`] from an explicit blocks-per-second rate.
    pub fn new_with_bps(
        coinbase_payload_script_public_key_max_len: u8,
        max_coinbase_payload_len: usize,
        deflationary_phase_daa_score: u64,
        pre_deflationary_phase_base_subsidy: u64,
        bps: u64,
    ) -> Self {
        let bps = bps.max(1);
        let target_time_per_block_us = (1_000_000 / bps).max(1);
        let target_time_per_block = (1000 / bps).max(1);
        Self::build(
            coinbase_payload_script_public_key_max_len,
            max_coinbase_payload_len,
            deflationary_phase_daa_score,
            pre_deflationary_phase_base_subsidy,
            target_time_per_block,
            target_time_per_block_us,
            bps,
        )
    }

    /// Fallibly constructs a [`CoinbaseManager`] from an exact target block time in microseconds.
    pub fn try_new_with_target_time_us(
        coinbase_payload_script_public_key_max_len: u8,
        max_coinbase_payload_len: usize,
        deflationary_phase_daa_score: u64,
        pre_deflationary_phase_base_subsidy: u64,
        target_time_per_block_us: u64,
    ) -> CoinbaseResult<Self> {
        if target_time_per_block_us == 0 || 1_000_000 % target_time_per_block_us != 0 {
            return Err(CoinbaseError::InvalidTargetBlockTimeUs(
                target_time_per_block_us,
            ));
        }
        let bps = 1_000_000 / target_time_per_block_us;
        let target_time_per_block = (target_time_per_block_us / 1000).max(1);
        Ok(Self::build(
            coinbase_payload_script_public_key_max_len,
            max_coinbase_payload_len,
            deflationary_phase_daa_score,
            pre_deflationary_phase_base_subsidy,
            target_time_per_block,
            target_time_per_block_us,
            bps,
        ))
    }

    fn build(
        coinbase_payload_script_public_key_max_len: u8,
        max_coinbase_payload_len: usize,
        deflationary_phase_daa_score: u64,
        pre_deflationary_phase_base_subsidy: u64,
        target_time_per_block: u64,
        target_time_per_block_us: u64,
        bps: u64,
    ) -> Self {
        let blocks_per_month = SECONDS_PER_MONTH.saturating_mul(bps);

        // Precomputed subsidy by month table for the actual block per second rate
        // Here values are rounded up so that we keep the same number of rewarding months as in the original 1 BPS table.
        // In a 10 BPS network, the induced increase in total rewards is 51 KAS (see tests::calc_high_bps_total_rewards_delta())
        let subsidy_by_month_table: SubsidyByMonthTable =
            core::array::from_fn(|i| SUBSIDY_BY_MONTH_TABLE[i].div_ceil(bps));
        Self {
            coinbase_payload_script_public_key_max_len,
            max_coinbase_payload_len,
            deflationary_phase_daa_score,
            pre_deflationary_phase_base_subsidy,
            target_time_per_block,
            target_time_per_block_us,
            bps,
            blocks_per_month,
            subsidy_by_month_table,
        }
    }

    #[inline]
    pub fn bps(&self) -> u64 {
        self.bps
    }

    /// Returns the target block time in microseconds.
    #[inline]
    pub fn target_time_per_block_us(&self) -> u64 {
        self.target_time_per_block_us
    }

    pub fn expected_coinbase_transaction<T: AsRef<[u8]>>(
        &self,
        daa_score: u64,
        miner_data: MinerData<T>,
        ghostdag_data: &GhostdagData,
        mergeset_rewards: &BlockHashMap<BlockRewardData>,
        mergeset_non_daa: &BlockHashSet,
    ) -> CoinbaseResult<CoinbaseTransactionTemplate> {
        let mut outputs = Vec::with_capacity(ghostdag_data.mergeset_blues.len() + 1); // + 1 for possible red reward

        // Add an output for each mergeset blue block (∩ DAA window), paying to the script reported by the block.
        // Note that combinatorically it is nearly impossible for a blue block to be non-DAA
        for blue in ghostdag_data
            .mergeset_blues
            .iter()
            .filter(|h| !mergeset_non_daa.contains(h))
        {
            let reward_data = mergeset_rewards.get(blue).unwrap();
            let total = reward_data
                .subsidy
                .checked_add(reward_data.total_fees)
                .ok_or(CoinbaseError::RewardOverflow)?;
            if total > 0 {
                outputs.push(TransactionOutput::new(
                    total,
                    reward_data.script_public_key.clone(),
                ));
            }
        }

        // Collect all rewards from mergeset reds ∩ DAA window and create a
        // single output rewarding all to the current block (the "merging" block)
        let mut red_reward = 0u64;
        for red in ghostdag_data
            .mergeset_reds
            .iter()
            .filter(|h| !mergeset_non_daa.contains(h))
        {
            let reward_data = mergeset_rewards.get(red).unwrap();
            let total = reward_data
                .subsidy
                .checked_add(reward_data.total_fees)
                .ok_or(CoinbaseError::RewardOverflow)?;
            red_reward = red_reward
                .checked_add(total)
                .ok_or(CoinbaseError::RewardOverflow)?;
        }
        if red_reward > 0 {
            outputs.push(TransactionOutput::new(
                red_reward,
                miner_data.script_public_key.clone(),
            ));
        }

        // Build the current block's payload
        let subsidy = self.calc_block_subsidy(daa_score);
        let payload = self.serialize_coinbase_payload(&CoinbaseData {
            blue_score: ghostdag_data.blue_score,
            subsidy,
            miner_data,
        })?;

        Ok(CoinbaseTransactionTemplate {
            tx: Transaction::new(
                TX_VERSION,
                vec![],
                outputs,
                0,
                subnets::SUBNETWORK_ID_COINBASE,
                0,
                payload,
            ),
            has_red_reward: red_reward > 0,
        })
    }

    pub fn serialize_coinbase_payload<T: AsRef<[u8]>>(
        &self,
        data: &CoinbaseData<T>,
    ) -> CoinbaseResult<Vec<u8>> {
        let script_pub_key_len = data.miner_data.script_public_key.script().len();
        if script_pub_key_len > self.coinbase_payload_script_public_key_max_len as usize {
            return Err(CoinbaseError::PayloadScriptPublicKeyLenAboveMax(
                script_pub_key_len,
                self.coinbase_payload_script_public_key_max_len,
            ));
        }
        let payload: Vec<u8> = data
            .blue_score
            .to_le_bytes()
            .iter()
            .copied() // Blue score                   (u64)
            .chain(data.subsidy.to_le_bytes().iter().copied()) // Subsidy                      (u64)
            .chain(
                data.miner_data
                    .script_public_key
                    .version()
                    .to_le_bytes()
                    .iter()
                    .copied(),
            ) // Script public key version    (u16)
            .chain((script_pub_key_len as u8).to_le_bytes().iter().copied()) // Script public key length     (u8)
            .chain(data.miner_data.script_public_key.script().iter().copied()) // Script public key
            .chain(data.miner_data.extra_data.as_ref().iter().copied()) // Extra data
            .collect();

        Ok(payload)
    }

    pub fn modify_coinbase_payload<T: AsRef<[u8]>>(
        &self,
        mut payload: Vec<u8>,
        miner_data: &MinerData<T>,
    ) -> CoinbaseResult<Vec<u8>> {
        let script_pub_key_len = miner_data.script_public_key.script().len();
        if script_pub_key_len > self.coinbase_payload_script_public_key_max_len as usize {
            return Err(CoinbaseError::PayloadScriptPublicKeyLenAboveMax(
                script_pub_key_len,
                self.coinbase_payload_script_public_key_max_len,
            ));
        }

        let header_len = LENGTH_OF_BLUE_SCORE + LENGTH_OF_SUBSIDY;
        if payload.len() < header_len {
            return Err(CoinbaseError::PayloadLenBelowMin(payload.len(), header_len));
        }

        // Keep only blue score and subsidy. Note that truncate does not modify capacity, so
        // the usual case where the payloads are the same size will not trigger a reallocation
        payload.truncate(header_len);
        payload.extend(
            miner_data
                .script_public_key
                .version()
                .to_le_bytes()
                .iter()
                .copied() // Script public key version (u16)
                .chain((script_pub_key_len as u8).to_le_bytes().iter().copied()) // Script public key length  (u8)
                .chain(miner_data.script_public_key.script().iter().copied()) // Script public key
                .chain(miner_data.extra_data.as_ref().iter().copied()), // Extra data
        );

        Ok(payload)
    }

    pub fn deserialize_coinbase_payload<'a>(
        &self,
        payload: &'a [u8],
    ) -> CoinbaseResult<CoinbaseData<&'a [u8]>> {
        deserialize_coinbase_payload_with_limits(
            payload,
            self.coinbase_payload_script_public_key_max_len,
            self.max_coinbase_payload_len,
        )
    }

    pub fn calc_block_subsidy(&self, daa_score: u64) -> u64 {
        if daa_score < self.deflationary_phase_daa_score || self.blocks_per_month == 0 {
            return self.pre_deflationary_phase_base_subsidy;
        }

        let months_since_deflationary_phase_started =
            usize::try_from((daa_score - self.deflationary_phase_daa_score) / self.blocks_per_month)
                .unwrap_or(self.subsidy_by_month_table.len());
        if months_since_deflationary_phase_started >= self.subsidy_by_month_table.len() {
            self.subsidy_by_month_table[SUBSIDY_BY_MONTH_TABLE_SIZE - 1]
        } else {
            self.subsidy_by_month_table[months_since_deflationary_phase_started]
        }
    }

    #[cfg(test)]
    pub fn legacy_calc_block_subsidy(&self, daa_score: u64) -> u64 {
        if daa_score < self.deflationary_phase_daa_score {
            return self.pre_deflationary_phase_base_subsidy;
        }

        // Note that this calculation implicitly assumes that block per second = 1 (by assuming daa score diff is in second units).
        let months_since_deflationary_phase_started =
            (daa_score - self.deflationary_phase_daa_score) / SECONDS_PER_MONTH;
        assert!(months_since_deflationary_phase_started <= usize::MAX as u64);
        let months_since_deflationary_phase_started: usize =
            months_since_deflationary_phase_started as usize;
        if months_since_deflationary_phase_started >= SUBSIDY_BY_MONTH_TABLE.len() {
            *SUBSIDY_BY_MONTH_TABLE.last().unwrap()
        } else {
            SUBSIDY_BY_MONTH_TABLE[months_since_deflationary_phase_started]
        }
    }
}

fn deserialize_coinbase_payload_with_limits(
    payload: &[u8],
    max_script_pub_key_len: u8,
    max_payload_len: usize,
) -> CoinbaseResult<CoinbaseData<&[u8]>> {
    if payload.len() < MIN_PAYLOAD_LENGTH {
        return Err(CoinbaseError::PayloadLenBelowMin(
            payload.len(),
            MIN_PAYLOAD_LENGTH,
        ));
    }

    if payload.len() > max_payload_len {
        return Err(CoinbaseError::PayloadLenAboveMax(
            payload.len(),
            max_payload_len,
        ));
    }

    let mut parser = PayloadParser::new(payload);

    let blue_score = u64::from_le_bytes(
        parser
            .take_array::<LENGTH_OF_BLUE_SCORE>()
            .ok_or(CoinbaseError::PayloadLenBelowMin(payload.len(), MIN_PAYLOAD_LENGTH))?,
    );
    let subsidy = u64::from_le_bytes(
        parser
            .take_array::<LENGTH_OF_SUBSIDY>()
            .ok_or(CoinbaseError::PayloadLenBelowMin(payload.len(), MIN_PAYLOAD_LENGTH))?,
    );
    let script_pub_key_version = u16::from_le_bytes(
        parser
            .take_array::<LENGTH_OF_SCRIPT_PUB_KEY_VERSION>()
            .ok_or(CoinbaseError::PayloadLenBelowMin(payload.len(), MIN_PAYLOAD_LENGTH))?,
    );
    let script_pub_key_len = u8::from_le_bytes(
        parser
            .take_array::<LENGTH_OF_SCRIPT_PUB_KEY_LENGTH>()
            .ok_or(CoinbaseError::PayloadLenBelowMin(payload.len(), MIN_PAYLOAD_LENGTH))?,
    );

    if script_pub_key_len > max_script_pub_key_len {
        return Err(CoinbaseError::PayloadScriptPublicKeyLenAboveMax(
            script_pub_key_len as usize,
            max_script_pub_key_len,
        ));
    }

    if parser.remaining.len() < script_pub_key_len as usize {
        return Err(CoinbaseError::PayloadCantContainScriptPublicKey(
            payload.len(),
            MIN_PAYLOAD_LENGTH + script_pub_key_len as usize,
        ));
    }

    let script_public_key = ScriptPublicKey::new(
        script_pub_key_version,
        parser.take(script_pub_key_len as usize).to_vec(),
    );
    let extra_data = parser.remaining;

    Ok(CoinbaseData {
        blue_score,
        subsidy,
        miner_data: MinerData {
            script_public_key,
            extra_data,
        },
    })
}

/// Computes the block subsidy in sompi at `daa_score` for `params` using [`CoinbaseManager`].
pub fn calc_block_subsidy(params: &jio_consensus_core::config::params::Params, daa_score: u64) -> u64 {
    CoinbaseManager::new(
        DEFAULT_MAX_COINBASE_SCRIPT_PUBKEY_LEN,
        LEGACY_MAX_COINBASE_PAYLOAD_LEN,
        params.deflationary_phase_daa_score,
        params.pre_deflationary_phase_base_subsidy,
        params.target_time_per_block,
    )
    .calc_block_subsidy(daa_score)
}

/// Validates a block's coinbase transaction against `expected_blue_score` and `max_reward`.
pub fn validate_coinbase_transaction(
    tx: &Transaction,
    expected_blue_score: u64,
    max_reward: u64,
) -> CoinbaseResult<CoinbaseData<Vec<u8>>> {
    if !tx.is_coinbase() {
        return Err(CoinbaseError::NotCoinbase);
    }
    let parsed = deserialize_coinbase_payload_with_limits(
        &tx.payload,
        DEFAULT_MAX_COINBASE_SCRIPT_PUBKEY_LEN,
        DEFAULT_MAX_COINBASE_PAYLOAD_LEN,
    )?;
    if parsed.blue_score != expected_blue_score {
        return Err(CoinbaseError::UnexpectedBlueScore {
            got: parsed.blue_score,
            expected: expected_blue_score,
        });
    }
    let total_out: u64 = tx
        .outputs
        .iter()
        .try_fold(0_u64, |acc, o| acc.checked_add(o.value))
        .ok_or(CoinbaseError::RewardOverflow)?;
    if total_out > max_reward {
        return Err(CoinbaseError::RewardAboveMax {
            got: total_out,
            max: max_reward,
        });
    }
    Ok(CoinbaseData {
        blue_score: parsed.blue_score,
        subsidy: parsed.subsidy,
        miner_data: MinerData::new(
            parsed.miner_data.script_public_key,
            parsed.miner_data.extra_data.to_vec(),
        ),
    })
}

/*
    Recalculated 426-month deflationary subsidy table for 21B JIO max supply (at 1 BPS):
    - Pre-deflationary (15_768_000 blocks): 335 JIO/block = 5.28228B JIO
    - Deflationary (initial 332 JIO/block, 2^(-m/12) monthly decay): ~15.55604B JIO
    - Total asymptotic supply: ~20.83832B JIO (<= 21B JIO)
*/
#[rustfmt::skip]
const SUBSIDY_BY_MONTH_TABLE: [u64; 426] = [
    33200000000, 31336627181, 29577837442, 27917760986, 26350857462, 24871897476, 23475945135, 22158341579, 20914689428, 19740838109, 18632870001, 17587087366, 16600000000, 15668313590, 14788918721, 13958880493, 13175428731, 12435948738, 11737972567, 11079170789,
    10457344714, 9870419054, 9316435000, 8793543683, 8300000000, 7834156795, 7394459360, 6979440246, 6587714365, 6217974369, 5868986283, 5539585394, 5228672357, 4935209527, 4658217500, 4396771841, 4150000000, 3917078397, 3697229680, 3489720123,
    3293857182, 3108987184, 2934493141, 2769792697, 2614336178, 2467604763, 2329108750, 2198385920, 2075000000, 1958539198, 1848614840, 1744860061, 1646928591, 1554493592, 1467246570, 1384896348, 1307168089, 1233802381, 1164554375, 1099192960,
    1037500000, 979269599, 924307420, 872430030, 823464295, 777246796, 733623285, 692448174, 653584044, 616901190, 582277187, 549596480, 518750000, 489634799, 462153710, 436215015, 411732147, 388623398, 366811642, 346224087,
    326792022, 308450595, 291138593, 274798240, 259375000, 244817399, 231076855, 218107507, 205866073, 194311699, 183405821, 173112043, 163396011, 154225297, 145569296, 137399120, 129687500, 122408699, 115538427, 109053753,
    102933036, 97155849, 91702910, 86556021, 81698005, 77112648, 72784648, 68699560, 64843750, 61204349, 57769213, 54526876, 51466518, 48577924, 45851455, 43278010, 40849002, 38556324, 36392324, 34349780,
    32421875, 30602174, 28884606, 27263438, 25733259, 24288962, 22925727, 21639005, 20424501, 19278162, 18196162, 17174890, 16210937, 15301087, 14442303, 13631719, 12866629, 12144481, 11462863, 10819502,
    10212250, 9639081, 9098081, 8587445, 8105468, 7650543, 7221151, 6815859, 6433314, 6072240, 5731431, 5409751, 5106125, 4819540, 4549040, 4293722, 4052734, 3825271, 3610575, 3407929,
    3216657, 3036120, 2865715, 2704875, 2553062, 2409770, 2274520, 2146861, 2026367, 1912635, 1805287, 1703964, 1608328, 1518060, 1432857, 1352437, 1276531, 1204885, 1137260, 1073430,
    1013183, 956317, 902643, 851982, 804164, 759030, 716428, 676218, 638265, 602442, 568630, 536715, 506591, 478158, 451321, 425991, 402082, 379515, 358214, 338109,
    319132, 301221, 284315, 268357, 253295, 239079, 225660, 212995, 201041, 189757, 179107, 169054, 159566, 150610, 142157, 134178, 126647, 119539, 112830, 106497,
    100520, 94878, 89553, 84527, 79783, 75305, 71078, 67089, 63323, 59769, 56415, 53248, 50260, 47439, 44776, 42263, 39891, 37652, 35539, 33544,
    31661, 29884, 28207, 26624, 25130, 23719, 22388, 21131, 19945, 18826, 17769, 16772, 15830, 14942, 14103, 13312, 12565, 11859, 11194, 10565,
    9972, 9413, 8884, 8386, 7915, 7471, 7051, 6656, 6282, 5929, 5597, 5282, 4986, 4706, 4442, 4193, 3957, 3735, 3525, 3328,
    3141, 2964, 2798, 2641, 2493, 2353, 2221, 2096, 1978, 1867, 1762, 1664, 1570, 1482, 1399, 1320, 1246, 1176, 1110, 1048,
    989, 933, 881, 832, 785, 741, 699, 660, 623, 588, 555, 524, 494, 466, 440, 416, 392, 370, 349, 330,
    311, 294, 277, 262, 247, 233, 220, 208, 196, 185, 174, 165, 155, 147, 138, 131, 123, 116, 110, 104,
    98, 92, 87, 82, 77, 73, 69, 65, 61, 58, 55, 52, 49, 46, 43, 41, 38, 36, 34, 32,
    30, 29, 27, 26, 24, 23, 21, 20, 19, 18, 17, 16, 15, 14, 13, 13, 12, 11, 10, 10,
    9, 9, 8, 8, 7, 7, 6, 6, 6, 5, 5, 5, 4, 4, 4, 4, 3, 3, 3, 3,
    3, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    0, 0, 0, 0, 0, 0,
];

#[cfg(test)]
mod tests {
    use super::*;
    use jio_consensus_core::{
        config::params::Params,
        constants::{MAX_SOMPI, SOMPI_PER_JIO},
        network::NetworkId,
    };

    #[test]
    fn calc_high_bps_total_rewards_delta() {
        const SECONDS_PER_MONTH: u64 = 2629800;

        let legacy_cbm = create_legacy_manager();
        let pre_deflationary_rewards = legacy_cbm.pre_deflationary_phase_base_subsidy
            * legacy_cbm.deflationary_phase_daa_score;
        let total_rewards: u64 = pre_deflationary_rewards
            + SUBSIDY_BY_MONTH_TABLE
                .iter()
                .map(|x| x * SECONDS_PER_MONTH)
                .sum::<u64>();
        let mut testnet_11_params = Params::from(NetworkId::TESTNET);
        testnet_11_params.target_time_per_block = 100;
        let testnet_11_bps = testnet_11_params.bps();
        let total_high_bps_rewards_rounded_up: u64 = pre_deflationary_rewards
            + SUBSIDY_BY_MONTH_TABLE
                .iter()
                .map(|x| x.div_ceil(testnet_11_bps) * testnet_11_bps * SECONDS_PER_MONTH)
                .sum::<u64>();

        let cbm = create_manager(&testnet_11_params);
        let total_high_bps_rewards: u64 = pre_deflationary_rewards
            + cbm
                .subsidy_by_month_table
                .iter()
                .map(|x| x * cbm.blocks_per_month)
                .sum::<u64>();
        assert_eq!(
            total_high_bps_rewards_rounded_up, total_high_bps_rewards,
            "subsidy adjusted to bps must be rounded up"
        );

        let delta = total_high_bps_rewards as i64 - total_rewards as i64;

        println!(
            "Total rewards: {} sompi => {} KAS",
            total_rewards,
            total_rewards / SOMPI_PER_JIO
        );
        println!(
            "Total high bps rewards: {} sompi => {} KAS",
            total_high_bps_rewards,
            total_high_bps_rewards / SOMPI_PER_JIO
        );
        println!(
            "Delta: {} sompi => {} KAS",
            delta,
            delta / SOMPI_PER_JIO as i64
        );
        assert!(
            u128::from(total_rewards) <= u128::from(MAX_SOMPI),
            "21B cap exceeded: {total_rewards}"
        );
    }

    #[test]
    fn subsidy_by_month_table_test() {
        let cbm = create_legacy_manager();
        cbm.subsidy_by_month_table
            .iter()
            .enumerate()
            .for_each(|(i, x)| {
                assert_eq!(
                    SUBSIDY_BY_MONTH_TABLE[i], *x,
                    "for 1 BPS, const table and precomputed values must match"
                );
            });

        for network_id in [
            NetworkId::MAINNET,
            NetworkId::TESTNET,
            NetworkId::DEVNET,
            NetworkId::SIMNET,
        ] {
            let cbm = create_manager(&network_id.into());
            cbm.subsidy_by_month_table
                .iter()
                .enumerate()
                .for_each(|(i, x)| {
                    assert_eq!(
                        (SUBSIDY_BY_MONTH_TABLE[i] + cbm.bps() - 1) / cbm.bps(),
                        *x,
                        "{}: locally computed and precomputed values must match",
                        network_id
                    );
                });
        }
    }

    #[test]
    fn subsidy_test() {
        const PRE_DEFLATIONARY_PHASE_BASE_SUBSIDY: u64 = 33_500_000_000;
        const DEFLATIONARY_PHASE_INITIAL_SUBSIDY: u64 = 33_200_000_000;
        const SECONDS_PER_MONTH: u64 = 2629800;
        const SECONDS_PER_HALVING: u64 = SECONDS_PER_MONTH * 12;

        for network_id in [
            NetworkId::MAINNET,
            NetworkId::TESTNET,
            NetworkId::DEVNET,
            NetworkId::SIMNET,
        ] {
            let params = &Params::from(network_id);
            let cbm = create_manager(params);

            let pre_deflationary_phase_base_subsidy =
                PRE_DEFLATIONARY_PHASE_BASE_SUBSIDY / params.bps();
            let deflationary_phase_initial_subsidy =
                DEFLATIONARY_PHASE_INITIAL_SUBSIDY / params.bps();
            let blocks_per_halving = SECONDS_PER_HALVING * params.bps();

            struct Test {
                name: &'static str,
                daa_score: u64,
                expected: u64,
            }

            let tests = vec![
                Test {
                    name: "first mined block",
                    daa_score: 1,
                    expected: pre_deflationary_phase_base_subsidy,
                },
                Test {
                    name: "before deflationary phase",
                    daa_score: params.deflationary_phase_daa_score - 1,
                    expected: pre_deflationary_phase_base_subsidy,
                },
                Test {
                    name: "start of deflationary phase",
                    daa_score: params.deflationary_phase_daa_score,
                    expected: deflationary_phase_initial_subsidy,
                },
                Test {
                    name: "after one halving",
                    daa_score: params.deflationary_phase_daa_score + blocks_per_halving,
                    expected: deflationary_phase_initial_subsidy / 2,
                },
                Test {
                    name: "after 2 halvings",
                    daa_score: params.deflationary_phase_daa_score + 2 * blocks_per_halving,
                    expected: deflationary_phase_initial_subsidy / 4,
                },
                Test {
                    name: "after 5 halvings",
                    daa_score: params.deflationary_phase_daa_score + 5 * blocks_per_halving,
                    expected: deflationary_phase_initial_subsidy / 32,
                },
                Test {
                    name: "after 32 halvings",
                    daa_score: params.deflationary_phase_daa_score + 32 * blocks_per_halving,
                    expected: ((DEFLATIONARY_PHASE_INITIAL_SUBSIDY / 2_u64.pow(32)) + cbm.bps()
                        - 1)
                        / cbm.bps(),
                },
                Test {
                    name: "just before subsidy depleted",
                    daa_score: params.deflationary_phase_daa_score + 34 * blocks_per_halving,
                    expected: 1,
                },
                Test {
                    name: "after subsidy depleted",
                    daa_score: params.deflationary_phase_daa_score + 35 * blocks_per_halving,
                    expected: 0,
                },
            ];

            for t in tests {
                assert_eq!(
                    cbm.calc_block_subsidy(t.daa_score),
                    t.expected,
                    "{} test '{}' failed",
                    network_id,
                    t.name
                );
                if params.bps() == 1 {
                    assert_eq!(
                        cbm.legacy_calc_block_subsidy(t.daa_score),
                        t.expected,
                        "{} test '{}' failed",
                        network_id,
                        t.name
                    );
                }
            }
        }
    }

    #[test]
    fn payload_serialization_test() {
        let cbm = create_manager(&Params::from(NetworkId::MAINNET));

        let script_data = [33u8, 255];
        let extra_data = [2u8, 3];
        let data = CoinbaseData {
            blue_score: 56,
            subsidy: 33_200_000_000,
            miner_data: MinerData {
                script_public_key: ScriptPublicKey::new(0, script_data.to_vec()),
                extra_data: &extra_data as &[u8],
            },
        };

        let payload = cbm.serialize_coinbase_payload(&data).unwrap();
        let deserialized_data = cbm.deserialize_coinbase_payload(&payload).unwrap();

        assert_eq!(data, deserialized_data);

        // Test an actual mainnet payload
        let payload_hex = "b612c90100000000041a763e07000000000022202b32443ff740012157716d81216d09aebc39e5493c93a7181d92cb756c02c560ac302e31322e382f";
        let payload = jio_utils::hex::decode_hex(payload_hex).unwrap();
        let deserialized_data = cbm.deserialize_coinbase_payload(&payload).unwrap();

        let expected_data = CoinbaseData {
            blue_score: 29954742,
            subsidy: 31112698372,
            miner_data: MinerData {
                script_public_key: ScriptPublicKey::new(
                    0,
                    vec![
                        32, 43, 50, 68, 63, 247, 64, 1, 33, 87, 113, 109, 129, 33, 109, 9, 174,
                        188, 57, 229, 73, 60, 147, 167, 24, 29, 146, 203, 117, 108, 2, 197, 96,
                        172,
                    ],
                ),
                extra_data: &[48u8, 46, 49, 50, 46, 56, 47] as &[u8],
            },
        };
        assert_eq!(expected_data, deserialized_data);
    }

    #[test]
    fn modify_payload_test() {
        let cbm = create_manager(&Params::from(NetworkId::MAINNET));

        let script_data = [33u8, 255];
        let extra_data = [2u8, 3, 23, 98];
        let data = CoinbaseData {
            blue_score: 56345,
            subsidy: 33_200_000_000,
            miner_data: MinerData {
                script_public_key: ScriptPublicKey::new(0, script_data.to_vec()),
                extra_data: &extra_data,
            },
        };

        let data2 = CoinbaseData {
            blue_score: data.blue_score,
            subsidy: data.subsidy,
            miner_data: MinerData {
                // Modify only miner data
                script_public_key: ScriptPublicKey::new(0, [33u8, 255, 33].to_vec()),
                extra_data: &[2u8, 3, 23, 98, 34, 34] as &[u8],
            },
        };

        let mut payload = cbm.serialize_coinbase_payload(&data).unwrap();
        payload = cbm
            .modify_coinbase_payload(payload, &data2.miner_data)
            .unwrap(); // Update the payload with the modified miner data
        let deserialized_data = cbm.deserialize_coinbase_payload(&payload).unwrap();

        assert_eq!(data2, deserialized_data);
    }

    #[test]
    fn coinbase_manager_new_supports_1_10_16_32_bps_without_panic() {
        let cases = [
            (1_u64, 1_000_u64, 1_000_000_u64),
            (10, 100, 100_000),
            (16, 62, 62_500),
            (32, 31, 31_250),
        ];

        for (expected_bps, target_time_ms, expected_us) in cases {
            let deflationary_start = expected_bps * (15_778_800 - 259_200);
            let pre_subsidy = 33_500_000_000 / expected_bps;
            let cbm = CoinbaseManager::new(
                DEFAULT_MAX_COINBASE_SCRIPT_PUBKEY_LEN,
                LEGACY_MAX_COINBASE_PAYLOAD_LEN,
                deflationary_start,
                pre_subsidy,
                target_time_ms,
            );

            assert_eq!(cbm.bps(), expected_bps);
            assert_eq!(cbm.target_time_per_block, target_time_ms);
            assert_eq!(cbm.target_time_per_block_us(), expected_us);
            assert_eq!(cbm.blocks_per_month, SECONDS_PER_MONTH * expected_bps);
        }
    }

    #[test]
    fn coinbase_manager_new_with_bps_16_and_32_exact_and_non_drifting() {
        for (bps, expected_ms, expected_us) in [(16_u64, 62_u64, 62_500_u64), (32, 31, 31_250)] {
            let deflationary_start = bps * (15_778_800 - 259_200);
            let pre_subsidy = 33_500_000_000 / bps;

            let by_bps = CoinbaseManager::new_with_bps(
                DEFAULT_MAX_COINBASE_SCRIPT_PUBKEY_LEN,
                LEGACY_MAX_COINBASE_PAYLOAD_LEN,
                deflationary_start,
                pre_subsidy,
                bps,
            );
            let by_ms = CoinbaseManager::new(
                DEFAULT_MAX_COINBASE_SCRIPT_PUBKEY_LEN,
                LEGACY_MAX_COINBASE_PAYLOAD_LEN,
                deflationary_start,
                pre_subsidy,
                expected_ms,
            );

            assert_eq!(by_bps.bps(), bps);
            assert_eq!(by_bps.target_time_per_block, expected_ms);
            assert_eq!(by_bps.target_time_per_block_us(), expected_us);
            assert_eq!(by_bps.blocks_per_month, SECONDS_PER_MONTH * bps);

            // Construction via truncated ms and explicit bps must agree identically.
            assert_eq!(by_ms.bps(), by_bps.bps());
            assert_eq!(
                by_ms.target_time_per_block_us(),
                by_bps.target_time_per_block_us()
            );
            assert_eq!(by_ms.blocks_per_month, by_bps.blocks_per_month);
            assert_eq!(by_ms.subsidy_by_month_table, by_bps.subsidy_by_month_table);

            // Pre-deflationary boundary.
            assert_eq!(by_bps.calc_block_subsidy(0), pre_subsidy);
            assert_eq!(
                by_bps.calc_block_subsidy(deflationary_start - 1),
                pre_subsidy
            );

            // Exact month-by-month transitions with zero drift across all 426 entries.
            for (month, &base_subsidy) in SUBSIDY_BY_MONTH_TABLE.iter().enumerate() {
                let expected_month_subsidy = base_subsidy.div_ceil(bps);
                assert_eq!(
                    by_bps.subsidy_by_month_table[month],
                    expected_month_subsidy,
                    "bps={bps} month={month}"
                );

                let month_start_daa = deflationary_start + (month as u64) * by_bps.blocks_per_month;
                assert_eq!(
                    by_bps.calc_block_subsidy(month_start_daa),
                    expected_month_subsidy,
                    "bps={bps} start of month={month}"
                );
                if month > 0 {
                    let prev_expected = SUBSIDY_BY_MONTH_TABLE[month - 1].div_ceil(bps);
                    assert_eq!(
                        by_bps.calc_block_subsidy(month_start_daa - 1),
                        prev_expected,
                        "bps={bps} end of month={}",
                        month - 1
                    );
                }
            }

            // Past end of schedule clamps cleanly to final entry (0).
            assert_eq!(by_bps.calc_block_subsidy(u64::MAX), 0);
        }
    }

    #[test]
    fn coinbase_manager_try_new_with_target_time_us_validation() {
        for (us, expected_bps, expected_ms) in [(62_500_u64, 16_u64, 62_u64), (31_250, 32, 31)] {
            let deflationary_start = expected_bps * (15_778_800 - 259_200);
            let pre_subsidy = 33_500_000_000 / expected_bps;

            let cbm = match CoinbaseManager::try_new_with_target_time_us(
                DEFAULT_MAX_COINBASE_SCRIPT_PUBKEY_LEN,
                LEGACY_MAX_COINBASE_PAYLOAD_LEN,
                deflationary_start,
                pre_subsidy,
                us,
            ) {
                Ok(cbm) => cbm,
                Err(err) => panic!("expected Ok for target_time_per_block_us={us}, got {err}"),
            };

            assert_eq!(cbm.bps(), expected_bps);
            assert_eq!(cbm.target_time_per_block_us(), us);
            assert_eq!(cbm.target_time_per_block, expected_ms);

            let by_bps = CoinbaseManager::new_with_bps(
                DEFAULT_MAX_COINBASE_SCRIPT_PUBKEY_LEN,
                LEGACY_MAX_COINBASE_PAYLOAD_LEN,
                deflationary_start,
                pre_subsidy,
                expected_bps,
            );
            assert_eq!(cbm.blocks_per_month, by_bps.blocks_per_month);
            assert_eq!(cbm.subsidy_by_month_table, by_bps.subsidy_by_month_table);
        }

        for invalid_us in [0_u64, 3, 62_501, 1_000_001] {
            let err = match CoinbaseManager::try_new_with_target_time_us(
                DEFAULT_MAX_COINBASE_SCRIPT_PUBKEY_LEN,
                LEGACY_MAX_COINBASE_PAYLOAD_LEN,
                15_768_000,
                33_500_000_000,
                invalid_us,
            ) {
                Ok(_) => panic!("expected Err for invalid target_time_per_block_us={invalid_us}"),
                Err(err) => err,
            };
            assert_eq!(err, CoinbaseError::InvalidTargetBlockTimeUs(invalid_us));
        }
    }

    fn create_manager(params: &Params) -> CoinbaseManager {
        CoinbaseManager::new(
            150,
            204,
            params.deflationary_phase_daa_score,
            params.pre_deflationary_phase_base_subsidy,
            params.target_time_per_block,
        )
    }

    /// Return a CoinbaseManager with legacy 1 BPS 21B properties
    fn create_legacy_manager() -> CoinbaseManager {
        CoinbaseManager::new(150, 204, 15_768_000, 33_500_000_000, 1000)
    }
}
