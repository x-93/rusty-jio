//! Test DAG generator and ground-truth reachability oracle helpers.

use std::collections::{HashMap, HashSet, VecDeque};

use jio_hashes::Hash;

use crate::processes::reachability::interval::Interval;

/// Returns a root reachability interval covering `[1, u64::MAX]`.
pub const fn root_interval() -> Interval {
    Interval {
        start: 1,
        end: u64::MAX,
    }
}

/// Deterministic xorshift64 PRNG for reproducible randomized DAG tests.
#[derive(Debug, Clone)]
pub struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    /// Creates a new generator from a non-zero seed (zero is remapped).
    pub const fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    /// Returns the next pseudo-random `u64`.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    /// Returns a pseudo-random index in `0..upper` (requires `upper > 0`).
    pub fn next_index(&mut self, upper: usize) -> usize {
        (self.next_u64() as usize) % upper
    }
}

/// Simple naive DAG representation serving as an exact DFS/BFS ground-truth oracle.
#[derive(Debug, Default)]
pub struct DagOracle {
    parents: HashMap<Hash, Vec<Hash>>,
    order: Vec<Hash>,
}

impl DagOracle {
    /// Creates an empty oracle.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a node with its direct DAG parents.
    pub fn add_node(&mut self, hash: Hash, parents: &[Hash]) {
        self.parents.insert(hash, parents.to_vec());
        self.order.push(hash);
    }

    /// Returns all nodes inserted in topological order.
    pub fn nodes(&self) -> &[Hash] {
        &self.order
    }

    /// Exact BFS check returning `true` if `ancestor` is in `past(descendant)` (inclusive).
    pub fn is_ancestor(&self, ancestor: Hash, descendant: Hash) -> bool {
        if ancestor == descendant {
            return self.parents.contains_key(&ancestor);
        }
        let mut visited: HashSet<Hash> = HashSet::new();
        let mut queue: VecDeque<Hash> = VecDeque::new();
        visited.insert(descendant);
        queue.push_back(descendant);

        while let Some(cur) = queue.pop_front() {
            let Some(ps) = self.parents.get(&cur) else {
                continue;
            };
            for &p in ps {
                if p == ancestor {
                    return true;
                }
                if visited.insert(p) {
                    queue.push_back(p);
                }
            }
        }
        false
    }

    /// Computes the exact non-chain mergeset `past(selected_parent) ^ ...` =
    /// `past({selected_parent} U other_parents) \ past(selected_parent) \ {selected_parent}`.
    pub fn compute_mergeset(&self, selected_parent: Hash, other_parents: &[Hash]) -> Vec<Hash> {
        let mut sp_past: HashSet<Hash> = HashSet::new();
        let mut queue: VecDeque<Hash> = VecDeque::new();
        sp_past.insert(selected_parent);
        queue.push_back(selected_parent);
        while let Some(cur) = queue.pop_front() {
            if let Some(ps) = self.parents.get(&cur) {
                for &p in ps {
                    if sp_past.insert(p) {
                        queue.push_back(p);
                    }
                }
            }
        }

        let mut visited: HashSet<Hash> = HashSet::new();
        let mut mergeset: Vec<Hash> = Vec::new();
        for &op in other_parents {
            if op != selected_parent && !sp_past.contains(&op) && visited.insert(op) {
                queue.push_back(op);
            }
        }
        while let Some(cur) = queue.pop_front() {
            mergeset.push(cur);
            if let Some(ps) = self.parents.get(&cur) {
                for &p in ps {
                    if !sp_past.contains(&p) && visited.insert(p) {
                        queue.push_back(p);
                    }
                }
            }
        }
        mergeset
    }
}

/// Generates a random layered DAG with `num_blocks` nodes (hashes `1..=num_blocks`)
/// returning `(selected_parent, other_parents)` pairs for blocks `2..=num_blocks`.
pub fn generate_random_dag(
    seed: u64,
    num_blocks: usize,
    max_extra_parents: usize,
    recent_window: usize,
) -> (Hash, Vec<(Hash, Hash, Vec<Hash>)>) {
    let mut rng = DeterministicRng::new(seed);
    let genesis = Hash::from_u64_word(1);
    let mut nodes: Vec<Hash> = vec![genesis];
    let mut edges: Vec<(Hash, Hash, Vec<Hash>)> = Vec::with_capacity(num_blocks.saturating_sub(1));

    for i in 2..=num_blocks {
        let block = Hash::from_u64_word(i as u64);
        let window_start = nodes.len().saturating_sub(recent_window);
        let window_len = nodes.len() - window_start;

        let sp_idx = window_start + rng.next_index(window_len);
        let selected_parent = nodes[sp_idx];

        let extra_count = rng.next_index(max_extra_parents + 1);
        let mut other_parents: Vec<Hash> = Vec::with_capacity(extra_count);
        for _ in 0..extra_count {
            let p_idx = window_start + rng.next_index(window_len);
            let p = nodes[p_idx];
            if p != selected_parent && !other_parents.contains(&p) {
                other_parents.push(p);
            }
        }

        edges.push((block, selected_parent, other_parents));
        nodes.push(block);
    }

    (genesis, edges)
}
