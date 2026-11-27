use crate::tx::Transaction;
use jio_hashes::Hash;

pub fn hash(tx: &Transaction) -> Hash {
    tx.hash()
}

pub fn id(tx: &Transaction) -> Hash {
    tx.id()
}
