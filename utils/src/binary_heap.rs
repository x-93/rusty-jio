//! Bounded binary heap helpers.

use std::collections::BinaryHeap;

/// Maintains at most `capacity` largest items in a [`BinaryHeap`].
#[derive(Debug, Clone)]
pub struct BoundedHeap<T: Ord> {
    heap: BinaryHeap<T>,
    capacity: usize,
}

impl<T: Ord> BoundedHeap<T> {
    /// Creates a new bounded heap.
    pub fn new(capacity: usize) -> Self {
        Self {
            heap: BinaryHeap::with_capacity(capacity),
            capacity,
        }
    }

    /// Returns the number of stored items.
    pub fn len(&self) -> usize {
        self.heap.len()
    }

    /// Returns `true` when empty.
    pub fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }

    /// Returns the maximum capacity.
    pub const fn capacity(&self) -> usize {
        self.capacity
    }
}
