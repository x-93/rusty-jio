use crate::prelude::DB;
use rocksdb::WriteBatch;

/// Trait defining common write operations for immediate and batched database mutations.
pub trait DbWriter {
    fn put(&mut self, key: &[u8], value: &[u8]) -> Result<(), rocksdb::Error>;
    fn delete(&mut self, key: &[u8]) -> Result<(), rocksdb::Error>;
    fn delete_range(&mut self, from: &[u8], to: &[u8]) -> Result<(), rocksdb::Error>;
}

/// A writer that applies changes directly and immediately to the database.
pub struct DirectDbWriter<'a> {
    db: &'a DB,
}

pub type DirectWriter<'a> = DirectDbWriter<'a>;

impl<'a> DirectDbWriter<'a> {
    pub fn new(db: &'a DB) -> Self {
        Self { db }
    }
}

impl DbWriter for DirectDbWriter<'_> {
    #[inline(always)]
    fn put(&mut self, key: &[u8], value: &[u8]) -> Result<(), rocksdb::Error> {
        self.db.put(key, value)
    }

    #[inline(always)]
    fn delete(&mut self, key: &[u8]) -> Result<(), rocksdb::Error> {
        self.db.delete(key)
    }

    #[inline(always)]
    fn delete_range(&mut self, from: &[u8], to: &[u8]) -> Result<(), rocksdb::Error> {
        let mut batch = WriteBatch::default();
        batch.delete_range(from, to);
        self.db.write(batch)
    }
}

/// A writer that collects changes into an atomic `WriteBatch` reference.
pub struct BatchDbWriter<'a> {
    pub batch: &'a mut WriteBatch,
}

pub type MemoryWriter<'a> = BatchDbWriter<'a>;

impl<'a> BatchDbWriter<'a> {
    pub fn new(batch: &'a mut WriteBatch) -> Self {
        Self { batch }
    }
}

impl DbWriter for BatchDbWriter<'_> {
    #[inline(always)]
    fn put(&mut self, key: &[u8], value: &[u8]) -> Result<(), rocksdb::Error> {
        self.batch.put(key, value);
        Ok(())
    }

    #[inline(always)]
    fn delete(&mut self, key: &[u8]) -> Result<(), rocksdb::Error> {
        self.batch.delete(key);
        Ok(())
    }

    #[inline(always)]
    fn delete_range(&mut self, from: &[u8], to: &[u8]) -> Result<(), rocksdb::Error> {
        self.batch.delete_range(from, to);
        Ok(())
    }
}

impl DbWriter for WriteBatch {
    #[inline(always)]
    fn put(&mut self, key: &[u8], value: &[u8]) -> Result<(), rocksdb::Error> {
        self.put(key, value);
        Ok(())
    }

    #[inline(always)]
    fn delete(&mut self, key: &[u8]) -> Result<(), rocksdb::Error> {
        self.delete(key);
        Ok(())
    }

    #[inline(always)]
    fn delete_range(&mut self, from: &[u8], to: &[u8]) -> Result<(), rocksdb::Error> {
        self.delete_range(from, to);
        Ok(())
    }
}

impl<W: DbWriter + ?Sized> DbWriter for &mut W {
    #[inline(always)]
    fn put(&mut self, key: &[u8], value: &[u8]) -> Result<(), rocksdb::Error> {
        (**self).put(key, value)
    }

    #[inline(always)]
    fn delete(&mut self, key: &[u8]) -> Result<(), rocksdb::Error> {
        (**self).delete(key)
    }

    #[inline(always)]
    fn delete_range(&mut self, from: &[u8], to: &[u8]) -> Result<(), rocksdb::Error> {
        (**self).delete_range(from, to)
    }
}
