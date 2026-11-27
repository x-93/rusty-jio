use rocksdb::{DBWithThreadMode, MultiThreaded};
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;

pub use conn_builder::ConnBuilder;
use jio_utils::fd_budget::FDGuard;

mod conn_builder;

/// The DB type used for Jiopad stores
pub struct DB {
    inner: DBWithThreadMode<MultiThreaded>,
    _fd_guard: FDGuard,
}

impl DB {
    pub fn new(inner: DBWithThreadMode<MultiThreaded>, fd_guard: FDGuard) -> Self {
        Self { inner, _fd_guard: fd_guard }
    }

    pub fn open_default<P: AsRef<std::path::Path>>(path: P) -> Result<Self, rocksdb::Error> {
        let guard = jio_utils::fd_budget::acquire_guard(jio_utils::fd_budget::limit()).unwrap();
        let inner = <DBWithThreadMode<MultiThreaded>>::open_default(path.as_ref().to_str().unwrap())?;
        Ok(Self::new(inner, guard))
    }

    pub fn destroy(options: &rocksdb::Options, path: &str) -> Result<(), rocksdb::Error> {
        <DBWithThreadMode<MultiThreaded>>::destroy(options, path)
    }
}

impl DerefMut for DB {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

impl Deref for DB {
    type Target = DBWithThreadMode<MultiThreaded>;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

use std::sync::Arc;

pub fn open_db<P: AsRef<std::path::Path>>(db_dir: P, create_if_missing: bool, parallelism: usize) -> Arc<DB> {
    let path = db_dir.as_ref().to_path_buf();
    ConnBuilder::default()
        .with_db_path(path)
        .with_create_if_missing(create_if_missing)
        .with_parallelism(parallelism)
        .with_files_limit(64)
        .build()
        .unwrap()
}

/// Deletes an existing DB if it exists
pub fn delete_db(db_dir: PathBuf) {
    if !db_dir.exists() {
        return;
    }
    let options = rocksdb::Options::default();
    let path = db_dir.to_str().unwrap();
    <DBWithThreadMode<MultiThreaded>>::destroy(&options, path).expect("DB is expected to be deletable");
}
