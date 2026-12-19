//! Heap and stack memory size estimation traits.

/// Estimates heap-allocated bytes retained by a value.
pub trait MemSize {
    /// Returns estimated memory usage in bytes.
    fn mem_size(&self) -> usize;
}

impl MemSize for Vec<u8> {
    fn mem_size(&self) -> usize {
        std::mem::size_of::<Self>() + self.capacity()
    }
}

/// Estimates total memory footprint (stack + heap) in bytes for consensus structures.
pub trait MemSizeEstimator {
    /// Returns estimated memory usage in bytes.
    fn estimate_mem_bytes(&self) -> usize;
}

impl MemSizeEstimator for Vec<u8> {
    fn estimate_mem_bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.capacity()
    }
}
