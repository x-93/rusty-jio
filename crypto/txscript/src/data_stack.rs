//! Script execution data stack with PQ-sized element and memory bounds.

use crate::error::TxScriptError;

/// Maximum single stack element size in bytes (accommodates SLH-DSA-192s / ML-DSA-87).
pub const MAX_PQ_ELEMENT_SIZE: usize = 16_500;

/// Maximum cumulative bytes retained across all stack elements.
pub const MAX_STACK_MEMORY: usize = 65_536;

/// Stack of byte-slice items used during script execution.
#[derive(Debug, Default, Clone)]
pub struct DataStack {
    items: Vec<Vec<u8>>,
    total_bytes: usize,
}

impl DataStack {
    /// Pushes an item onto the stack while enforcing [`MAX_PQ_ELEMENT_SIZE`] and [`MAX_STACK_MEMORY`].
    pub fn push(&mut self, item: Vec<u8>) -> Result<(), TxScriptError> {
        if item.len() > MAX_PQ_ELEMENT_SIZE {
            return Err(TxScriptError::ElementTooLarge(item.len()));
        }
        let next_total = self
            .total_bytes
            .checked_add(item.len())
            .filter(|&sum| sum <= MAX_STACK_MEMORY)
            .ok_or(TxScriptError::StackMemoryExceeded)?;
        self.total_bytes = next_total;
        self.items.push(item);
        Ok(())
    }

    /// Pops the top item from the stack.
    pub fn pop(&mut self) -> Result<Vec<u8>, TxScriptError> {
        let item = self.items.pop().ok_or(TxScriptError::StackUnderflow)?;
        self.total_bytes = self.total_bytes.saturating_sub(item.len());
        Ok(item)
    }

    /// Returns total bytes currently stored across stack items.
    pub const fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Returns the number of stack items.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` when the stack is empty.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}
