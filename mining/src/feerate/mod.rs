use std::cmp::Ordering;

/// FeeRate represents the fee per mass unit of a transaction.
/// Ordered by higher fee-rate first.
#[derive(Debug, Clone, Copy)]
pub struct FeeRate {
    pub fee: u64,
    pub mass: u64,
}

impl Default for FeeRate {
    fn default() -> Self {
        Self { fee: 0, mass: 1 }
    }
}

impl FeeRate {
    pub fn new(fee: u64, mass: u64) -> Self {
        Self {
            fee,
            mass: mass.max(1),
        }
    }

    /// Returns the fee rate as a float for diagnostics/logging.
    pub fn as_float(&self) -> f64 {
        self.fee as f64 / self.mass as f64
    }
}

impl PartialEq for FeeRate {
    fn eq(&self, other: &Self) -> bool {
        (self.fee as u128) * (other.mass as u128) == (other.fee as u128) * (self.mass as u128)
    }
}

impl Eq for FeeRate {}

impl PartialOrd for FeeRate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for FeeRate {
    fn cmp(&self, other: &Self) -> Ordering {
        // Cross-multiply using u128 to avoid overflow: self.fee / self.mass <=> other.fee / other.mass
        let lhs = (self.fee as u128) * (other.mass as u128);
        let rhs = (other.fee as u128) * (self.mass as u128);
        lhs.cmp(&rhs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_feerate_ordering() {
        let fr1 = FeeRate::new(100, 1000); // 0.1
        let fr2 = FeeRate::new(200, 1000); // 0.2
        let fr3 = FeeRate::new(10, 100); // 0.1 (equal to fr1)

        assert!(fr2 > fr1);
        assert_eq!(fr1, fr3);
        assert!(fr1 < fr2);
    }
}
