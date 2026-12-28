//! Crash-safe disk-backed [`KeyValueStore`] using a length-framed WAL and atomic snapshots.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use crate::db::{BatchOp, DbEntries, KeyValueStore, WriteBatch};
use crate::errors::DbError;

const OP_PUT: u8 = 1;
const OP_DELETE: u8 = 2;
const OP_BATCH: u8 = 3;
const HEADER_LEN: usize = 9;
const BATCH_CRC_LEN: usize = 4;
const MAX_RECORD_KEY_BYTES: usize = 1_048_576; // 1 MiB
const MAX_RECORD_VAL_BYTES: usize = 67_108_864; // 64 MiB
const MAX_BATCH_OPS: usize = 1_048_576; // 1M ops per batch frame
const MAX_BATCH_PAYLOAD_BYTES: usize = 268_435_456; // 256 MiB per batch frame

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut j = 0;
        while j < 8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        let idx = ((crc ^ u32::from(byte)) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[idx];
    }
    crc
}

fn crc32_batch_frame(header: &[u8; HEADER_LEN], payload: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    crc = crc32_update(crc, header);
    crc = crc32_update(crc, payload);
    !crc
}

const SNAPSHOT_FILE: &str = "snapshot.db";
const SNAPSHOT_TMP_FILE: &str = "snapshot.db.tmp";
const WAL_FILE: &str = "wal.log";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReplayMode {
    /// Snapshots are written atomically via temp file + rename; any truncation or corruption is fatal.
    Strict,
    /// WALs may end with an incomplete trailing record after an unclean shutdown.
    AllowTruncatedTail,
}

#[inline]
fn backend_err(err: impl std::fmt::Display) -> DbError {
    DbError::Backend(err.to_string())
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> Result<(), DbError> {
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(backend_err)
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> Result<(), DbError> {
    Ok(())
}

/// Thread-safe, crash-resilient disk [`KeyValueStore`] backed by an in-memory `BTreeMap`
/// synchronized to an append-only write-ahead log (`wal.log`) and periodic snapshots (`snapshot.db`).
///
/// Lock order is strictly `wal` → `entries` to guarantee WAL/memory commit order consistency.
#[derive(Debug)]
pub struct DiskStore {
    dir: PathBuf,
    entries: RwLock<BTreeMap<Vec<u8>, Vec<u8>>>,
    wal: Mutex<BufWriter<File>>,
}

impl DiskStore {
    /// Opens or initializes a [`DiskStore`] in `dir`, replaying `snapshot.db` (strictly)
    /// and any committed `wal.log` entries (tolerating an incomplete trailing record).
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, DbError> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir).map_err(backend_err)?;

        let mut map = BTreeMap::new();
        let snap_path = dir.join(SNAPSHOT_FILE);
        if snap_path.exists() {
            let file = File::open(&snap_path).map_err(backend_err)?;
            let file_len = file.metadata().map_err(backend_err)?.len();
            let mut reader = BufReader::new(file);
            let valid_len = replay_records(&mut reader, &mut map, ReplayMode::Strict, file_len)?;
            if valid_len != file_len {
                return Err(backend_err(format!(
                    "truncated snapshot tail: valid={valid_len}, file_len={file_len}"
                )));
            }
        }

        let wal_path = dir.join(WAL_FILE);
        if wal_path.exists() {
            let file = File::open(&wal_path).map_err(backend_err)?;
            let file_len = file.metadata().map_err(backend_err)?.len();
            let mut reader = BufReader::new(file);
            let valid_len = replay_records(
                &mut reader,
                &mut map,
                ReplayMode::AllowTruncatedTail,
                file_len,
            )?;
            drop(reader);
            // Truncate any incomplete or corrupted trailing bytes so subsequent appends remain reachable.
            if valid_len < file_len {
                let trunc_file = OpenOptions::new()
                    .write(true)
                    .open(&wal_path)
                    .map_err(backend_err)?;
                trunc_file.set_len(valid_len).map_err(backend_err)?;
                trunc_file.sync_all().map_err(backend_err)?;
            }
        }

        let wal_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&wal_path)
            .map_err(backend_err)?;

        Ok(Self {
            dir,
            entries: RwLock::new(map),
            wal: Mutex::new(BufWriter::new(wal_file)),
        })
    }

    /// Compacts the current state into `snapshot.db` and resets `wal.log`.
    pub fn compact(&self) -> Result<(), DbError> {
        let mut wal = self.wal.lock().map_err(|_| DbError::LockPoisoned)?;
        wal.flush().map_err(backend_err)?;
        wal.get_ref().sync_data().map_err(backend_err)?;

        let entries = self.entries.read().map_err(|_| DbError::LockPoisoned)?;
        let tmp_path = self.dir.join(SNAPSHOT_TMP_FILE);
        let snap_path = self.dir.join(SNAPSHOT_FILE);
        {
            let tmp_file = File::create(&tmp_path).map_err(backend_err)?;
            let mut writer = BufWriter::new(tmp_file);
            for (k, v) in entries.iter() {
                write_record(&mut writer, OP_PUT, k, v)?;
            }
            writer.flush().map_err(backend_err)?;
            writer.get_ref().sync_all().map_err(backend_err)?;
        }
        drop(entries);

        fs::rename(&tmp_path, &snap_path).map_err(backend_err)?;
        sync_dir(&self.dir)?;

        let wal_path = self.dir.join(WAL_FILE);
        let new_wal = File::create(&wal_path).map_err(backend_err)?;
        new_wal.sync_all().map_err(backend_err)?;
        *wal = BufWriter::new(new_wal);
        sync_dir(&self.dir)?;
        Ok(())
    }

    fn append_and_sync_wal(wal: &mut BufWriter<File>, encoded: &[u8]) -> Result<(), DbError> {
        wal.write_all(encoded).map_err(backend_err)?;
        wal.flush().map_err(backend_err)?;
        wal.get_ref().sync_data().map_err(backend_err)
    }
}

fn encode_record(out: &mut Vec<u8>, op: u8, key: &[u8], val: &[u8]) -> Result<(), DbError> {
    let klen = u32::try_from(key.len()).map_err(|_| backend_err("key too large"))?;
    let vlen = u32::try_from(val.len()).map_err(|_| backend_err("value too large"))?;
    let mut header = [0u8; HEADER_LEN];
    header[0] = op;
    header[1..5].copy_from_slice(&klen.to_le_bytes());
    header[5..9].copy_from_slice(&vlen.to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(key);
    out.extend_from_slice(val);
    Ok(())
}

fn write_record<W: Write>(writer: &mut W, op: u8, key: &[u8], val: &[u8]) -> Result<(), DbError> {
    let klen = u32::try_from(key.len()).map_err(|_| backend_err("key too large"))?;
    let vlen = u32::try_from(val.len()).map_err(|_| backend_err("value too large"))?;
    let mut header = [0u8; HEADER_LEN];
    header[0] = op;
    header[1..5].copy_from_slice(&klen.to_le_bytes());
    header[5..9].copy_from_slice(&vlen.to_le_bytes());
    writer
        .write_all(&header)
        .and_then(|()| writer.write_all(key))
        .and_then(|()| writer.write_all(val))
        .map_err(backend_err)
}

fn read_exact_or_eof<R: Read>(reader: &mut R, buf: &mut [u8]) -> Result<bool, io::Error> {
    match reader.read_exact(buf) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e),
    }
}

fn encode_batch_frame(ops: &[BatchOp]) -> Result<Vec<u8>, DbError> {
    if ops.len() > MAX_BATCH_OPS {
        return Err(backend_err(format!(
            "batch operation count exceeds limit: {} > {MAX_BATCH_OPS}",
            ops.len()
        )));
    }
    let op_count = u32::try_from(ops.len()).map_err(|_| backend_err("too many batch ops"))?;

    let mut payload_len_usize: usize = 0;
    for op in ops {
        let (klen, vlen) = match op {
            BatchOp::Put(k, v) => (k.len(), v.len()),
            BatchOp::Delete(k) => (k.len(), 0),
        };
        if klen > MAX_RECORD_KEY_BYTES || vlen > MAX_RECORD_VAL_BYTES {
            return Err(backend_err(format!(
                "batch record exceeds size limit: key={klen}, val={vlen}"
            )));
        }
        payload_len_usize = payload_len_usize
            .checked_add(HEADER_LEN)
            .and_then(|n| n.checked_add(klen))
            .and_then(|n| n.checked_add(vlen))
            .ok_or_else(|| backend_err("batch payload size overflow"))?;
        if payload_len_usize > MAX_BATCH_PAYLOAD_BYTES {
            return Err(backend_err(format!(
                "batch payload exceeds limit: {payload_len_usize} > {MAX_BATCH_PAYLOAD_BYTES}"
            )));
        }
    }
    let payload_len =
        u32::try_from(payload_len_usize).map_err(|_| backend_err("batch payload too large"))?;

    let mut header = [0u8; HEADER_LEN];
    header[0] = OP_BATCH;
    header[1..5].copy_from_slice(&op_count.to_le_bytes());
    header[5..9].copy_from_slice(&payload_len.to_le_bytes());

    let mut frame = Vec::with_capacity(HEADER_LEN + BATCH_CRC_LEN + payload_len_usize);
    frame.extend_from_slice(&header);
    frame.extend_from_slice(&[0u8; BATCH_CRC_LEN]);
    let payload_start = frame.len();
    for op in ops {
        match op {
            BatchOp::Put(k, v) => encode_record(&mut frame, OP_PUT, k, v)?,
            BatchOp::Delete(k) => encode_record(&mut frame, OP_DELETE, k, &[])?,
        }
    }
    let crc = crc32_batch_frame(&header, &frame[payload_start..]);
    frame[HEADER_LEN..HEADER_LEN + BATCH_CRC_LEN].copy_from_slice(&crc.to_le_bytes());
    Ok(frame)
}

fn decode_batch_payload(op_count: usize, payload: &[u8]) -> Result<Vec<BatchOp>, DbError> {
    let mut ops = Vec::with_capacity(op_count.min(4_096));
    let mut cursor = 0usize;
    for _ in 0..op_count {
        let header_end = cursor
            .checked_add(HEADER_LEN)
            .filter(|&end| end <= payload.len())
            .ok_or_else(|| backend_err("truncated record header in batch payload"))?;
        let header = &payload[cursor..header_end];
        let op = header[0];
        let klen = u32::from_le_bytes([header[1], header[2], header[3], header[4]]) as usize;
        let vlen = u32::from_le_bytes([header[5], header[6], header[7], header[8]]) as usize;
        if klen > MAX_RECORD_KEY_BYTES || vlen > MAX_RECORD_VAL_BYTES {
            return Err(backend_err(format!(
                "corrupted batch record size: key={klen}, val={vlen}"
            )));
        }
        let key_start = header_end;
        let key_end = key_start
            .checked_add(klen)
            .filter(|&end| end <= payload.len())
            .ok_or_else(|| backend_err("truncated record key in batch payload"))?;
        let val_end = key_end
            .checked_add(vlen)
            .filter(|&end| end <= payload.len())
            .ok_or_else(|| backend_err("truncated record value in batch payload"))?;
        let key = payload[key_start..key_end].to_vec();
        match op {
            OP_PUT => {
                let val = payload[key_end..val_end].to_vec();
                ops.push(BatchOp::Put(key, val));
            }
            OP_DELETE => {
                if vlen != 0 {
                    return Err(backend_err(format!(
                        "corrupted delete record value length in batch: {vlen}"
                    )));
                }
                ops.push(BatchOp::Delete(key));
            }
            other => {
                return Err(backend_err(format!(
                    "corrupted opcode inside batch payload: {other}"
                )));
            }
        }
        cursor = val_end;
    }
    if cursor != payload.len() {
        return Err(backend_err(format!(
            "trailing bytes in batch payload: consumed={cursor}, total={}",
            payload.len()
        )));
    }
    Ok(ops)
}

fn replay_records<R: Read>(
    reader: &mut R,
    map: &mut BTreeMap<Vec<u8>, Vec<u8>>,
    mode: ReplayMode,
    file_len: u64,
) -> Result<u64, DbError> {
    let mut header = [0u8; HEADER_LEN];
    let mut valid_offset: u64 = 0;
    loop {
        if !read_exact_or_eof(reader, &mut header).map_err(backend_err)? {
            break;
        }
        let [op, a0, a1, a2, a3, b0, b1, b2, b3] = header;
        let field_a = u32::from_le_bytes([a0, a1, a2, a3]) as usize;
        let field_b = u32::from_le_bytes([b0, b1, b2, b3]) as usize;
        let remaining_after_header =
            file_len.saturating_sub(valid_offset.saturating_add(HEADER_LEN as u64));
        match op {
            OP_PUT | OP_DELETE => {
                let (klen, vlen) = (field_a, field_b);
                if klen > MAX_RECORD_KEY_BYTES || vlen > MAX_RECORD_VAL_BYTES {
                    if mode == ReplayMode::AllowTruncatedTail {
                        break;
                    }
                    return Err(backend_err(format!(
                        "corrupted WAL/snapshot record size: key={klen}, val={vlen}"
                    )));
                }
                let record_body_len = (klen as u64).saturating_add(vlen as u64);
                if record_body_len > remaining_after_header {
                    if mode == ReplayMode::AllowTruncatedTail {
                        break;
                    }
                    return Err(backend_err(format!(
                        "truncated WAL/snapshot record body: declared={record_body_len}, remaining={remaining_after_header}"
                    )));
                }
                let mut key = vec![0u8; klen];
                let mut val = vec![0u8; vlen];
                if let Err(err) = reader
                    .read_exact(&mut key)
                    .and_then(|()| reader.read_exact(&mut val))
                {
                    if mode == ReplayMode::AllowTruncatedTail
                        && err.kind() == io::ErrorKind::UnexpectedEof
                    {
                        break;
                    }
                    return Err(backend_err(err));
                }
                if op == OP_PUT {
                    map.insert(key, val);
                } else {
                    map.remove(&key);
                }
                valid_offset = valid_offset
                    .saturating_add(HEADER_LEN as u64)
                    .saturating_add(record_body_len);
            }
            OP_BATCH => {
                if mode == ReplayMode::Strict {
                    return Err(backend_err("unexpected batch record in snapshot"));
                }
                let (op_count, payload_len) = (field_a, field_b);
                if op_count > MAX_BATCH_OPS || payload_len > MAX_BATCH_PAYLOAD_BYTES {
                    break;
                }
                let frame_body_len = (BATCH_CRC_LEN as u64).saturating_add(payload_len as u64);
                if frame_body_len > remaining_after_header {
                    // Reject truncated or corrupted length header before allocating payload buffer.
                    break;
                }
                let mut crc_bytes = [0u8; BATCH_CRC_LEN];
                if let Err(err) = reader.read_exact(&mut crc_bytes) {
                    if err.kind() == io::ErrorKind::UnexpectedEof {
                        break;
                    }
                    return Err(backend_err(err));
                }
                let expected_crc = u32::from_le_bytes(crc_bytes);
                let mut payload = vec![0u8; payload_len];
                if let Err(err) = reader.read_exact(&mut payload) {
                    if err.kind() == io::ErrorKind::UnexpectedEof {
                        break;
                    }
                    return Err(backend_err(err));
                }
                if crc32_batch_frame(&header, &payload) != expected_crc {
                    // Corrupted or torn trailing batch frame: discard atomically.
                    break;
                }
                let Ok(ops) = decode_batch_payload(op_count, &payload) else {
                    break;
                };
                for batch_op in ops {
                    match batch_op {
                        BatchOp::Put(k, v) => {
                            map.insert(k, v);
                        }
                        BatchOp::Delete(k) => {
                            map.remove(&k);
                        }
                    }
                }
                valid_offset = valid_offset
                    .saturating_add(HEADER_LEN as u64)
                    .saturating_add(BATCH_CRC_LEN as u64)
                    .saturating_add(payload_len as u64);
            }
            other if mode == ReplayMode::Strict => {
                return Err(backend_err(format!("corrupted snapshot opcode: {other}")));
            }
            _ => break,
        }
    }
    Ok(valid_offset)
}

impl KeyValueStore for DiskStore {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, DbError> {
        let guard = self.entries.read().map_err(|_| DbError::LockPoisoned)?;
        Ok(guard.get(key).cloned())
    }

    fn put(&self, key: &[u8], value: &[u8]) -> Result<(), DbError> {
        let mut encoded = Vec::with_capacity(HEADER_LEN + key.len() + value.len());
        encode_record(&mut encoded, OP_PUT, key, value)?;

        let mut wal = self.wal.lock().map_err(|_| DbError::LockPoisoned)?;
        Self::append_and_sync_wal(&mut wal, &encoded)?;
        let mut guard = self.entries.write().map_err(|_| DbError::LockPoisoned)?;
        guard.insert(key.to_vec(), value.to_vec());
        Ok(())
    }

    fn delete(&self, key: &[u8]) -> Result<(), DbError> {
        let mut encoded = Vec::with_capacity(HEADER_LEN + key.len());
        encode_record(&mut encoded, OP_DELETE, key, &[])?;

        let mut wal = self.wal.lock().map_err(|_| DbError::LockPoisoned)?;
        Self::append_and_sync_wal(&mut wal, &encoded)?;
        let mut guard = self.entries.write().map_err(|_| DbError::LockPoisoned)?;
        guard.remove(key);
        Ok(())
    }

    fn write_batch(&self, batch: WriteBatch) -> Result<(), DbError> {
        let ops = batch.into_ops();
        if ops.is_empty() {
            return Ok(());
        }

        // Encode the entire batch into one checksummed WAL frame before acquiring locks.
        let frame = encode_batch_frame(&ops)?;

        let mut wal = self.wal.lock().map_err(|_| DbError::LockPoisoned)?;
        Self::append_and_sync_wal(&mut wal, &frame)?;
        let mut guard = self.entries.write().map_err(|_| DbError::LockPoisoned)?;
        for op in ops {
            match op {
                BatchOp::Put(k, v) => {
                    guard.insert(k, v);
                }
                BatchOp::Delete(k) => {
                    guard.remove(&k);
                }
            }
        }
        Ok(())
    }

    fn prefix_scan(&self, prefix: &[u8]) -> Result<DbEntries, DbError> {
        let guard = self.entries.read().map_err(|_| DbError::LockPoisoned)?;
        let out = guard
            .range::<[u8], _>((
                std::ops::Bound::Included(prefix),
                std::ops::Bound::Unbounded,
            ))
            .take_while(|(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("rusty-jio-{name}-{nanos}"))
    }

    #[test]
    fn disk_store_persists_batches_and_compacts_across_reopen() {
        let dir = temp_dir("disk-store");
        {
            let store = DiskStore::open(&dir).unwrap();
            let mut batch = WriteBatch::new();
            batch.put(b"k1".to_vec(), b"v1".to_vec());
            batch.put(b"k2".to_vec(), b"v2".to_vec());
            batch.delete(b"k1".to_vec());
            store.write_batch(batch).unwrap();
            store.put(b"k3", b"v3").unwrap();
            store.compact().unwrap();
            store.put(b"k4", b"v4").unwrap();
            assert_eq!(store.prefix_scan(b"k").unwrap().len(), 3);
        }
        {
            let reopened = DiskStore::open(&dir).unwrap();
            assert_eq!(reopened.get(b"k1").unwrap(), None);
            assert_eq!(
                reopened.get(b"k2").unwrap().as_deref(),
                Some(b"v2".as_slice())
            );
            assert_eq!(
                reopened.get(b"k3").unwrap().as_deref(),
                Some(b"v3".as_slice())
            );
            assert_eq!(
                reopened.get(b"k4").unwrap().as_deref(),
                Some(b"v4".as_slice())
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_store_rejects_corrupted_snapshot_and_tolerates_truncated_wal_tail() {
        let dir = temp_dir("disk-corrupt");
        fs::create_dir_all(&dir).unwrap();
        let snap_path = dir.join(SNAPSHOT_FILE);
        // Header declares 4-byte key and 4-byte value, followed by only 2 bytes.
        let mut bad_snap = vec![OP_PUT];
        bad_snap.extend_from_slice(&4u32.to_le_bytes());
        bad_snap.extend_from_slice(&4u32.to_le_bytes());
        bad_snap.extend_from_slice(b"ab");
        fs::write(&snap_path, &bad_snap).unwrap();
        assert!(DiskStore::open(&dir).is_err());

        // Valid snapshot + truncated trailing WAL record must recover cleanly.
        fs::remove_file(&snap_path).unwrap();
        let store = DiskStore::open(&dir).unwrap();
        store.put(b"ok", b"val").unwrap();
        drop(store);

        let wal_path = dir.join(WAL_FILE);
        let mut wal = OpenOptions::new().append(true).open(&wal_path).unwrap();
        wal.write_all(&bad_snap).unwrap();
        wal.sync_all().unwrap();

        let recovered = DiskStore::open(&dir).unwrap();
        assert_eq!(
            recovered.get(b"ok").unwrap().as_deref(),
            Some(b"val".as_slice())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_store_rejects_invalid_snapshot_opcode() {
        let dir = temp_dir("disk-bad-op");
        fs::create_dir_all(&dir).unwrap();
        let mut bad_snap = vec![99u8];
        bad_snap.extend_from_slice(&0u32.to_le_bytes());
        bad_snap.extend_from_slice(&0u32.to_le_bytes());
        fs::write(dir.join(SNAPSHOT_FILE), &bad_snap).unwrap();
        assert!(DiskStore::open(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_store_batch_wal_frame_atomic_on_truncated_tail_and_resumes_cleanly() {
        let dir = temp_dir("disk-batch-trunc");
        {
            let store = DiskStore::open(&dir).unwrap();
            store.put(b"base", b"v0").unwrap();
            let mut batch = WriteBatch::new();
            batch.put(b"b1".to_vec(), b"1".to_vec());
            batch.put(b"b2".to_vec(), b"2".to_vec());
            batch.delete(b"base".to_vec());
            store.write_batch(batch).unwrap();
        }

        // Append a valid batch frame truncated before its final bytes.
        let ops = vec![
            BatchOp::Put(b"c1".to_vec(), b"one".to_vec()),
            BatchOp::Put(b"c2".to_vec(), b"two".to_vec()),
        ];
        let full_frame = encode_batch_frame(&ops).unwrap();
        let truncated = &full_frame[..full_frame.len() - 3];
        let wal_path = dir.join(WAL_FILE);
        let mut wal = OpenOptions::new().append(true).open(&wal_path).unwrap();
        wal.write_all(truncated).unwrap();
        wal.sync_all().unwrap();
        drop(wal);

        // Neither op from the truncated batch may be applied, and subsequent writes must persist.
        {
            let recovered = DiskStore::open(&dir).unwrap();
            assert_eq!(recovered.get(b"base").unwrap(), None);
            assert_eq!(
                recovered.get(b"b1").unwrap().as_deref(),
                Some(b"1".as_slice())
            );
            assert_eq!(
                recovered.get(b"b2").unwrap().as_deref(),
                Some(b"2".as_slice())
            );
            assert_eq!(recovered.get(b"c1").unwrap(), None);
            assert_eq!(recovered.get(b"c2").unwrap(), None);
            recovered.put(b"after", b"ok").unwrap();
        }

        let reopened = DiskStore::open(&dir).unwrap();
        assert_eq!(
            reopened.get(b"after").unwrap().as_deref(),
            Some(b"ok".as_slice())
        );
        assert_eq!(reopened.get(b"c1").unwrap(), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_store_batch_wal_frame_discards_corrupted_crc() {
        let dir = temp_dir("disk-batch-crc");
        {
            let store = DiskStore::open(&dir).unwrap();
            store.put(b"keep", b"alive").unwrap();
        }

        let ops = vec![
            BatchOp::Put(b"x".to_vec(), b"1".to_vec()),
            BatchOp::Put(b"y".to_vec(), b"2".to_vec()),
        ];
        let mut frame = encode_batch_frame(&ops).unwrap();
        let last = frame.len() - 1;
        frame[last] ^= 0x01;

        let mut wal = OpenOptions::new()
            .append(true)
            .open(dir.join(WAL_FILE))
            .unwrap();
        wal.write_all(&frame).unwrap();
        wal.sync_all().unwrap();
        drop(wal);

        let recovered = DiskStore::open(&dir).unwrap();
        assert_eq!(
            recovered.get(b"keep").unwrap().as_deref(),
            Some(b"alive".as_slice())
        );
        assert_eq!(recovered.get(b"x").unwrap(), None);
        assert_eq!(recovered.get(b"y").unwrap(), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_store_replays_legacy_single_op_wal_and_rejects_snapshot_batch_op() {
        let dir = temp_dir("disk-legacy-wal");
        fs::create_dir_all(&dir).unwrap();

        let mut legacy = Vec::new();
        encode_record(&mut legacy, OP_PUT, b"old", b"val").unwrap();
        encode_record(&mut legacy, OP_PUT, b"tmp", b"gone").unwrap();
        encode_record(&mut legacy, OP_DELETE, b"tmp", &[]).unwrap();
        let batch_frame =
            encode_batch_frame(&[BatchOp::Put(b"new".to_vec(), b"ok".to_vec())]).unwrap();
        legacy.extend_from_slice(&batch_frame);
        fs::write(dir.join(WAL_FILE), &legacy).unwrap();

        let store = DiskStore::open(&dir).unwrap();
        assert_eq!(
            store.get(b"old").unwrap().as_deref(),
            Some(b"val".as_slice())
        );
        assert_eq!(store.get(b"tmp").unwrap(), None);
        assert_eq!(
            store.get(b"new").unwrap().as_deref(),
            Some(b"ok".as_slice())
        );
        drop(store);

        // Snapshot files must strictly reject OP_BATCH frames.
        fs::write(dir.join(SNAPSHOT_FILE), &batch_frame).unwrap();
        assert!(DiskStore::open(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_store_rejects_truncated_snapshot_header() {
        let dir = temp_dir("disk-snap-hdr");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(SNAPSHOT_FILE), [OP_PUT, 1, 2]).unwrap();
        assert!(DiskStore::open(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_store_batch_oversized_payload_len_discards_without_alloc() {
        let dir = temp_dir("disk-batch-oversized");
        {
            let store = DiskStore::open(&dir).unwrap();
            store.put(b"keep", b"alive").unwrap();
        }

        // Valid opcode & bounds (250 MiB < MAX_BATCH_PAYLOAD_BYTES), far larger than file tail.
        let declared_payload: u32 = 250 * 1024 * 1024;
        let mut bad_frame = Vec::with_capacity(HEADER_LEN + BATCH_CRC_LEN);
        bad_frame.push(OP_BATCH);
        bad_frame.extend_from_slice(&1u32.to_le_bytes());
        bad_frame.extend_from_slice(&declared_payload.to_le_bytes());
        bad_frame.extend_from_slice(&0u32.to_le_bytes());

        let wal_path = dir.join(WAL_FILE);
        let mut wal = OpenOptions::new().append(true).open(&wal_path).unwrap();
        wal.write_all(&bad_frame).unwrap();
        wal.sync_all().unwrap();
        drop(wal);

        let expected_valid_len = (HEADER_LEN + b"keep".len() + b"alive".len()) as u64;
        {
            let recovered = DiskStore::open(&dir).unwrap();
            assert_eq!(
                recovered.get(b"keep").unwrap().as_deref(),
                Some(b"alive".as_slice())
            );
            assert_eq!(fs::metadata(&wal_path).unwrap().len(), expected_valid_len);
            recovered.put(b"next", b"ok").unwrap();
        }

        let reopened = DiskStore::open(&dir).unwrap();
        assert_eq!(
            reopened.get(b"next").unwrap().as_deref(),
            Some(b"ok".as_slice())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_store_torn_oversized_single_op_header_wal_truncates_and_snapshot_rejects() {
        let dir = temp_dir("disk-single-oversized");
        {
            let store = DiskStore::open(&dir).unwrap();
            store.put(b"ok", b"val").unwrap();
        }

        let oversized_klen = u32::try_from(MAX_RECORD_KEY_BYTES + 1).unwrap();
        let oversized_vlen = u32::try_from(MAX_RECORD_VAL_BYTES + 1).unwrap();

        let mut bad_put = vec![OP_PUT];
        bad_put.extend_from_slice(&oversized_klen.to_le_bytes());
        bad_put.extend_from_slice(&0u32.to_le_bytes());

        let mut bad_del = vec![OP_DELETE];
        bad_del.extend_from_slice(&4u32.to_le_bytes());
        bad_del.extend_from_slice(&oversized_vlen.to_le_bytes());

        // WAL must recover cleanly and truncate torn oversized single-op headers.
        let wal_path = dir.join(WAL_FILE);
        for bad_hdr in [&bad_put, &bad_del] {
            let mut wal = OpenOptions::new().append(true).open(&wal_path).unwrap();
            wal.write_all(bad_hdr).unwrap();
            wal.sync_all().unwrap();
            drop(wal);

            let recovered = DiskStore::open(&dir).unwrap();
            assert_eq!(
                recovered.get(b"ok").unwrap().as_deref(),
                Some(b"val".as_slice())
            );
            assert_eq!(
                fs::metadata(&wal_path).unwrap().len(),
                (HEADER_LEN + b"ok".len() + b"val".len()) as u64
            );
        }

        // Snapshot mode must strictly reject oversized single-op headers.
        fs::write(dir.join(SNAPSHOT_FILE), &bad_put).unwrap();
        assert!(DiskStore::open(&dir).is_err());
        fs::write(dir.join(SNAPSHOT_FILE), &bad_del).unwrap();
        assert!(DiskStore::open(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
