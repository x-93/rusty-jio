use consensus_core::tx::{Transaction, TransactionId};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

#[derive(Debug)]
pub struct OrphanPool {
    limit: usize,
    by_id: HashMap<TransactionId, Arc<Transaction>>,
    by_parent: HashMap<TransactionId, HashSet<TransactionId>>,
    insertion_order: VecDeque<TransactionId>,
}

impl OrphanPool {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            by_id: HashMap::new(),
            by_parent: HashMap::new(),
            insertion_order: VecDeque::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    pub fn contains(&self, id: &TransactionId) -> bool {
        self.by_id.contains_key(id)
    }

    pub fn get(&self, id: &TransactionId) -> Option<&Arc<Transaction>> {
        self.by_id.get(id)
    }

    pub fn insert(
        &mut self,
        tx: Arc<Transaction>,
        missing_parents: HashSet<TransactionId>,
    ) -> Option<TransactionId> {
        let id = tx.id();

        // Evict oldest if limit reached
        let mut evicted = None;
        if self.by_id.len() >= self.limit && !self.by_id.contains_key(&id) {
            if let Some(oldest_id) = self.insertion_order.pop_front() {
                self.remove(&oldest_id);
                evicted = Some(oldest_id);
            }
        }

        for parent in missing_parents {
            self.by_parent.entry(parent).or_default().insert(id);
        }

        self.insertion_order.push_back(id);
        self.by_id.insert(id, tx);
        evicted
    }

    pub fn remove(&mut self, id: &TransactionId) -> Option<Arc<Transaction>> {
        let tx = self.by_id.remove(id)?;

        // Remove from by_parent references
        for input in &tx.inputs {
            let parent_id = input.previous_outpoint.transaction_id;
            if let Some(children) = self.by_parent.get_mut(&parent_id) {
                children.remove(id);
                if children.is_empty() {
                    self.by_parent.remove(&parent_id);
                }
            }
        }

        self.insertion_order.retain(|i| i != id);
        Some(tx)
    }

    /// Returns all orphan transactions that were waiting on `parent_id`.
    pub fn get_children_of(&mut self, parent_id: &TransactionId) -> Vec<Arc<Transaction>> {
        if let Some(children_ids) = self.by_parent.remove(parent_id) {
            let mut result = Vec::new();
            for child_id in children_ids {
                if let Some(tx) = self.remove(&child_id) {
                    result.push(tx);
                }
            }
            result
        } else {
            Vec::new()
        }
    }
}
