use crate::KType;
use crate::config::constants::consensus::*;

/// Calculates the k parameter of the GHOSTDAG protocol such that anticones lager than k will be created
/// with probability less than `delta` (follows eq. 1 from section 4.2 of the PHANTOM paper)
/// `x` is expected to be 2Dλ where D is the maximal network delay and λ is the block mining rate.
/// `delta` is an upper bound for the probability of anticones larger than k.
/// Returns the minimal k such that the above conditions hold.
pub fn calculate_ghostdag_k(x: f64, delta: f64) -> u64 {
    assert!(x > 0.0);
    assert!(delta > 0.0 && delta < 1.0);
    let (mut k_hat, mut sigma, mut fraction, exp) = (0u64, 0.0, 1.0, std::f64::consts::E.powf(-x));
    loop {
        sigma += exp * fraction;
        if 1.0 - sigma < delta {
            return k_hat;
        }
        k_hat += 1;
        fraction *= x / k_hat as f64 // Computes x^k_hat/k_hat!
    }
}

/// Bps-related constants generator for testnet 11
pub type Testnet11Bps = Bps<10>;

/// Struct representing network blocks-per-second. Provides a bunch of const functions
/// computing various constants which are functions of the BPS value
pub struct Bps<const BPS: u64>;

impl<const BPS: u64> Bps<BPS> {
    pub const fn bps() -> u64 {
        BPS
    }

    /// Returns the GHOSTDAG K value which was pre-computed for this BPS
    /// (see [`calculate_ghostdag_k`] and [`gen_ghostdag_table`] for the full calculation)
    #[rustfmt::skip]
    pub const fn ghostdag_k() -> KType {
        match BPS {
            1 => 18, 2 => 31, 3 => 43, 4 => 55, 5 => 67, 6 => 79, 7 => 90, 8 => 102, 9 => 113, 10 => 124,
            11 => 135, 12 => 146, 13 => 157, 14 => 168, 15 => 179, 16 => 190, 17 => 201, 18 => 212, 19 => 223, 20 => 234,
            21 => 244, 22 => 255, 23 => 266, 24 => 277, 25 => 288, 26 => 298, 27 => 309, 28 => 320, 29 => 330, 30 => 341,
            31 => 352, 32 => 362,
            _ => panic!("see gen_ghostdag_table for currently supported values"),
        }
    }

    /// Returns the exact target time per block in milliseconds when `BPS` divides `1000`.
    pub const fn try_target_time_per_block() -> Option<u64> {
        if BPS == 0 || 1000 % BPS != 0 {
            None
        } else {
            Some(1000 / BPS)
        }
    }

    /// Returns the target time per block in milliseconds.
    ///
    /// Exact when `BPS` divides `1000` (e.g., 1 BPS -> `1000` ms, 10 BPS -> `100` ms).
    /// For sub-millisecond fractional rates such as 16 BPS (`62.5` ms) and 32 BPS (`31.25` ms),
    /// returns the truncated millisecond interval (`62` ms / `31` ms) without panicking so that
    /// `1000 / target_time_per_block == BPS` holds across all supported rates (`1..=32`).
    /// Callers requiring exact sub-millisecond precision should use [`Self::target_time_per_block_us`].
    pub const fn target_time_per_block() -> u64 {
        if BPS == 0 {
            return 0;
        }
        let ms = 1000 / BPS;
        if ms == 0 { 1 } else { ms }
    }

    /// Returns the exact target time per block in microseconds when `BPS` divides `1_000_000`.
    pub const fn try_target_time_per_block_us() -> Option<u64> {
        if BPS == 0 || 1_000_000 % BPS != 0 {
            None
        } else {
            Some(1_000_000 / BPS)
        }
    }

    /// Returns the target time per block in microseconds.
    ///
    /// Exact for rates dividing `1_000_000`, including 1 BPS (`1_000_000` µs),
    /// 10 BPS (`100_000` µs), 16 BPS (`62_500` µs), and 32 BPS (`31_250` µs).
    pub const fn target_time_per_block_us() -> u64 {
        if BPS == 0 {
            return 0;
        }
        let us = 1_000_000 / BPS;
        if us == 0 { 1 } else { us }
    }

    /// Returns the max number of direct parents a block can have
    pub const fn max_block_parents() -> u8 {
        let val = (Self::ghostdag_k() / 2) as u8;
        if val < 10 {
            10
        } else if val > 16 {
            // We currently limit the number of parents by 16 in order to preserve processing performance
            // and to prevent number of parent references per network round from growing quadratically with
            // BPS. As BPS might grow beyond 10 this will mean that blocks will reference less parents than
            // the average number of DAG tips. Which means relying on randomness between network peers for ensuring
            // that all tips are eventually merged. We conjecture that with high probability every block will
            // be merged after a log number of rounds. For mainnet this requires an increase to the value of GHOSTDAG
            // K accompanied by a short security analysis, or moving to the parameterless DAGKNIGHT.
            16
        } else {
            val
        }
    }

    pub const fn mergeset_size_limit() -> u64 {
        let val = Self::ghostdag_k() as u64 * 2;
        if val < 180 {
            180
        } else if val > 512 {
            // Bounded relatively low because we have storage complexity of O(#headers * mergeset_limit) coming
            // from reachability and GHOSTDAG stores (GHOSTDAG is avoidable but reachability is must).
            512
        } else {
            val
        }
    }

    pub const fn merge_depth_bound() -> u64 {
        BPS * MERGE_DEPTH_DURATION
    }

    pub const fn finality_depth() -> u64 {
        BPS * NEW_FINALITY_DURATION
    }

    /// Limit used to previously calculate the pruning depth.
    const fn prev_mergeset_size_limit() -> u64 {
        Self::ghostdag_k() as u64 * 10
    }

    pub const fn pruning_depth() -> u64 {
        // Based on the analysis at https://github.com/jionet/docs/blob/main/Reference/prunality/Prunality.pdf
        // and on the decomposition of merge depth (rule R-I therein) from finality depth (φ)
        // We add an additional merge depth unit as a safety margin for anticone finalization
        Self::finality_depth()
            + Self::merge_depth_bound() * 2
            + 4 * Self::prev_mergeset_size_limit() * Self::ghostdag_k() as u64
            + 2 * Self::ghostdag_k() as u64
            + 2

        // TODO (HF or restart of TN11):
        // Return `Self::finality_depth() * 3` and assert that this value is equal or larger than the above expression.
        // This will give us a round easy number to track which is not sensitive to minor changes in other related params.
    }

    pub const fn pruning_proof_m() -> u64 {
        // No need to scale this constant with BPS since the important block levels (higher) remain logarithmically short
        PRUNING_PROOF_M
    }

    /// Sample rate for sampling blocks to the median time window (in block units, hence dependent on BPS)
    pub const fn past_median_time_sample_rate() -> u64 {
        BPS * PAST_MEDIAN_TIME_SAMPLE_INTERVAL
    }

    /// Sample rate for sampling blocks to the DA window (in block units, hence dependent on BPS)
    pub const fn difficulty_adjustment_sample_rate() -> u64 {
        BPS * DIFFICULTY_WINDOW_SAMPLE_INTERVAL
    }

    pub const fn coinbase_maturity() -> u64 {
        BPS * LEGACY_COINBASE_MATURITY
    }

    /// DAA score after which the pre-deflationary period switches to the deflationary period.
    ///
    /// This number is calculated as follows:
    ///
    /// - We define a year as 365.25 days
    /// - Half a year in seconds = 365.25 / 2 * 24 * 60 * 60 = 15778800
    /// - The network was down for three days shortly after launch
    /// - Three days in seconds = 3 * 24 * 60 * 60 = 259200
    pub const fn deflationary_phase_daa_score() -> u64 {
        BPS * (15778800 - 259200)
    }

    pub const fn pre_deflationary_phase_base_subsidy() -> u64 {
        33_500_000_000 / BPS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFLATIONARY_PHASE_SECONDS: u64 = 15_778_800 - 259_200;
    const BASE_SUBSIDY_AT_1_BPS: u64 = 33_500_000_000;

    #[test]
    fn bps_timing_and_subsidy_constants_exact() {
        // 1 BPS (exact millisecond & microsecond)
        assert_eq!(Bps::<1>::bps(), 1);
        assert_eq!(Bps::<1>::try_target_time_per_block(), Some(1_000));
        assert_eq!(Bps::<1>::try_target_time_per_block_us(), Some(1_000_000));
        assert_eq!(Bps::<1>::target_time_per_block(), 1_000);
        assert_eq!(Bps::<1>::target_time_per_block_us(), 1_000_000);
        assert_eq!(
            Bps::<1>::deflationary_phase_daa_score(),
            DEFLATIONARY_PHASE_SECONDS
        );
        assert_eq!(
            Bps::<1>::pre_deflationary_phase_base_subsidy(),
            BASE_SUBSIDY_AT_1_BPS
        );

        // 10 BPS (exact millisecond & microsecond)
        assert_eq!(Bps::<10>::bps(), 10);
        assert_eq!(Bps::<10>::try_target_time_per_block(), Some(100));
        assert_eq!(Bps::<10>::try_target_time_per_block_us(), Some(100_000));
        assert_eq!(Bps::<10>::target_time_per_block(), 100);
        assert_eq!(Bps::<10>::target_time_per_block_us(), 100_000);
        assert_eq!(
            Bps::<10>::deflationary_phase_daa_score(),
            10 * DEFLATIONARY_PHASE_SECONDS
        );
        assert_eq!(
            Bps::<10>::pre_deflationary_phase_base_subsidy(),
            BASE_SUBSIDY_AT_1_BPS / 10
        );

        // 16 BPS (fractional millisecond 62.5 ms -> truncated 62 ms, exact 62_500 us)
        assert_eq!(Bps::<16>::bps(), 16);
        assert_eq!(Bps::<16>::try_target_time_per_block(), None);
        assert_eq!(Bps::<16>::try_target_time_per_block_us(), Some(62_500));
        assert_eq!(Bps::<16>::target_time_per_block(), 62);
        assert_eq!(Bps::<16>::target_time_per_block_us(), 62_500);
        assert_eq!(1_000 / Bps::<16>::target_time_per_block(), 16);
        assert_eq!(1_000_000 / Bps::<16>::target_time_per_block_us(), 16);
        assert_eq!(
            Bps::<16>::deflationary_phase_daa_score(),
            16 * DEFLATIONARY_PHASE_SECONDS
        );
        assert_eq!(
            Bps::<16>::pre_deflationary_phase_base_subsidy(),
            2_093_750_000
        );

        // 32 BPS (fractional millisecond 31.25 ms -> truncated 31 ms, exact 31_250 us)
        assert_eq!(Bps::<32>::bps(), 32);
        assert_eq!(Bps::<32>::try_target_time_per_block(), None);
        assert_eq!(Bps::<32>::try_target_time_per_block_us(), Some(31_250));
        assert_eq!(Bps::<32>::target_time_per_block(), 31);
        assert_eq!(Bps::<32>::target_time_per_block_us(), 31_250);
        assert_eq!(1_000 / Bps::<32>::target_time_per_block(), 32);
        assert_eq!(1_000_000 / Bps::<32>::target_time_per_block_us(), 32);
        assert_eq!(
            Bps::<32>::deflationary_phase_daa_score(),
            32 * DEFLATIONARY_PHASE_SECONDS
        );
        assert_eq!(
            Bps::<32>::pre_deflationary_phase_base_subsidy(),
            1_046_875_000
        );
    }

    #[test]
    fn bps_edge_cases_zero_and_non_divisor() {
        // Non-divisor BPS (3 divides neither 1_000 nor 1_000_000)
        assert_eq!(Bps::<3>::bps(), 3);
        assert_eq!(Bps::<3>::try_target_time_per_block(), None);
        assert_eq!(Bps::<3>::try_target_time_per_block_us(), None);
        assert_eq!(Bps::<3>::target_time_per_block(), 333);
        assert_eq!(Bps::<3>::target_time_per_block_us(), 333_333);
        assert_eq!(
            Bps::<3>::deflationary_phase_daa_score(),
            3 * DEFLATIONARY_PHASE_SECONDS
        );
        assert_eq!(
            Bps::<3>::pre_deflationary_phase_base_subsidy(),
            BASE_SUBSIDY_AT_1_BPS / 3
        );

        // Zero BPS timing & DAA helpers must not panic
        assert_eq!(Bps::<0>::bps(), 0);
        assert_eq!(Bps::<0>::try_target_time_per_block(), None);
        assert_eq!(Bps::<0>::try_target_time_per_block_us(), None);
        assert_eq!(Bps::<0>::target_time_per_block(), 0);
        assert_eq!(Bps::<0>::target_time_per_block_us(), 0);
        assert_eq!(Bps::<0>::deflationary_phase_daa_score(), 0);
    }

    #[ignore]
    #[test]
    fn gen_ghostdag_table() {
        println!("[BPS => K]");
        (1..=32).for_each(|bps| {
            let k = calculate_ghostdag_k(
                2.0 * NETWORK_DELAY_BOUND as f64 * bps as f64,
                GHOSTDAG_TAIL_DELTA,
            );
            print!(
                "{} => {},{}",
                bps,
                k,
                if bps % 10 == 0 { '\n' } else { ' ' }
            );
        });
        println!();

        /*
           Prints the following table:

           [BPS => K]
            1 => 18, 2 => 31, 3 => 43, 4 => 55, 5 => 67, 6 => 79, 7 => 90, 8 => 102, 9 => 113, 10 => 124,
            11 => 135, 12 => 146, 13 => 157, 14 => 168, 15 => 179, 16 => 190, 17 => 201, 18 => 212, 19 => 223, 20 => 234,
            21 => 244, 22 => 255, 23 => 266, 24 => 277, 25 => 288, 26 => 298, 27 => 309, 28 => 320, 29 => 330, 30 => 341,
            31 => 352, 32 => 362,
        */
    }
}
