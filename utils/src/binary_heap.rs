use std::collections::BinaryHeap;

pub trait BinaryHeapExtensions<T> {
    fn into_sorted_iter(self) -> std::vec::IntoIter<T>;
}

impl<T: Ord> BinaryHeapExtensions<T> for BinaryHeap<T> {
    fn into_sorted_iter(self) -> std::vec::IntoIter<T> {
        self.into_sorted_vec().into_iter()
    }
}
