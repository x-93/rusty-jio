//! Difficulty adjustment algorithm (DAA) target and compact `bits` calculation.

use jio_consensus_core::errors::difficulty::DifficultyError;
use jio_math::U256;
use jio_pow::target_to_compact;

/// Computes the next compact difficulty `bits` over a DAA window of `(timestamps, targets)`.
///
/// Scales the window's average target by `actual_timespan / expected_timespan` (clamped to `[1/4, 4]`
/// per step to prevent abrupt difficulty swings) and clamps to `[U256::ONE, max_target]`.
pub fn calc_next_difficulty_bits(
    window_timestamps_ms: &[u64],
    window_targets: &[U256],
    target_block_time_ms: u64,
    max_target: U256,
) -> Result<u32, DifficultyError> {
    if window_timestamps_ms.is_empty()
        || window_timestamps_ms.len() != window_targets.len()
        || target_block_time_ms == 0
    {
        return Err(DifficultyError::OutOfRange);
    }
    if window_timestamps_ms.len() == 1 {
        return Ok(target_to_compact(window_targets[0].min(max_target)));
    }

    let min_ts = *window_timestamps_ms.iter().min().expect("non-empty");
    let max_ts = *window_timestamps_ms.iter().max().expect("non-empty");
    let actual_ms = max_ts.saturating_sub(min_ts).max(1);
    let expected_ms = target_block_time_ms.saturating_mul((window_timestamps_ms.len() - 1) as u64);

    // Clamp adjustment ratio to [0.25, 4.0] per step.
    let clamped_actual = actual_ms
        .clamp(expected_ms / 4, expected_ms.saturating_mul(4))
        .max(1);

    // Average upper 128 bits safely or scale first target when homogeneous; use u128 on top limbs.
    let avg_target = average_targets(window_targets);
    let scaled = scale_target(avg_target, clamped_actual, expected_ms.max(1));
    let final_target = if scaled.is_zero() {
        U256::ONE
    } else {
        scaled.min(max_target)
    };
    Ok(target_to_compact(final_target))
}

fn average_targets(targets: &[U256]) -> U256 {
    let n = u128::try_from(targets.len()).unwrap_or(1).max(1);
    let mut carry_limbs = [0_u128; 4];
    for t in targets {
        for (i, &limb) in t.as_limbs().iter().enumerate() {
            carry_limbs[i] += u128::from(limb);
        }
    }
    let mut rem = 0_u128;
    let mut out = [0_u64; 4];
    for i in (0..4).rev() {
        let cur = (rem << 64) | carry_limbs[i];
        out[i] = u64::try_from(cur / n).unwrap_or(u64::MAX);
        rem = cur % n;
    }
    let mut le = [0_u8; 32];
    for (i, limb) in out.iter().enumerate() {
        le[i * 8..(i + 1) * 8].copy_from_slice(&limb.to_le_bytes());
    }
    U256::from_le_bytes(le)
}

fn scale_target(target: U256, num: u64, den: u64) -> U256 {
    let num128 = u128::from(num);
    let den128 = u128::from(den.max(1));
    let limbs = target.as_limbs();

    // Multiply 256-bit value by 64-bit `num` into 5 u64 limbs, then divide by `den`.
    let mut prod = [0_u64; 5];
    let mut carry = 0_u128;
    for (i, &limb) in limbs.iter().enumerate() {
        let val = u128::from(limb) * num128 + carry;
        prod[i] = (val & u128::from(u64::MAX)) as u64;
        carry = val >> 64;
    }
    prod[4] = carry as u64;

    let mut rem = 0_u128;
    let mut q = [0_u64; 5];
    for i in (0..5).rev() {
        let cur = (rem << 64) | u128::from(prod[i]);
        q[i] = u64::try_from(cur / den128).unwrap_or(u64::MAX);
        rem = cur % den128;
    }
    if q[4] > 0 {
        return U256::MAX;
    }
    let mut le = [0_u8; 32];
    for (i, limb) in q[..4].iter().enumerate() {
        le[i * 8..(i + 1) * 8].copy_from_slice(&limb.to_le_bytes());
    }
    U256::from_le_bytes(le)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jio_pow::compact_to_target;

    #[test]
    fn difficulty_increases_when_blocks_too_fast_and_decreases_when_slow() {
        let base_target = compact_to_target(0x1f00_ffff).expect("valid target");
        let fast_ts = [1_000, 1_100, 1_200, 1_300];
        let slow_ts = [1_000, 5_000, 9_000, 13_000];
        let targets = [base_target; 4];

        let fast_bits = calc_next_difficulty_bits(&fast_ts, &targets, 1_000, U256::MAX)
            .expect("fast difficulty");
        let slow_bits = calc_next_difficulty_bits(&slow_ts, &targets, 1_000, U256::MAX)
            .expect("slow difficulty");

        let fast_target = compact_to_target(fast_bits).expect("fast target");
        let slow_target = compact_to_target(slow_bits).expect("slow target");
        assert!(fast_target < base_target);
        assert!(slow_target > base_target);
    }
}
