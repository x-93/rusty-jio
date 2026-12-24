use std::hint::black_box;
use std::sync::Arc;

use criterion::{Criterion, criterion_group, criterion_main};
use jio_consensus_core::BlueWorkType;
use jio_consensus_core::constants::BLOCK_VERSION;
use jio_consensus_core::header::Header;
use jio_hashes::Hash;
use jio_pow::{EpochScratchpad, PowState};

fn bench_pow(c: &mut Criterion) {
    let epoch_seed = Hash::from_u64_word(42);
    let scratchpad = Arc::new(EpochScratchpad::new(epoch_seed));
    let header = Header::new_finalized(
        BLOCK_VERSION,
        vec![vec![Hash::from_u64_word(1)]],
        Hash::ZERO,
        Hash::ZERO,
        Hash::ZERO,
        1_700_000_000_000,
        0x207f_ffff,
        0,
        1,
        BlueWorkType::from_u64(1),
        1,
        Hash::ZERO,
    );
    let state = PowState::with_epoch(&header, Arc::clone(&scratchpad)).expect("pow state");

    c.bench_function("pow/epoch_scratchpad_4mib_gen", |b| {
        b.iter(|| EpochScratchpad::new(black_box(epoch_seed)))
    });
    c.bench_function("pow/check_pow_nonce", |b| {
        let mut nonce = 0_u64;
        b.iter(|| {
            nonce = nonce.wrapping_add(1);
            state.check_pow(black_box(nonce))
        })
    });
}

criterion_group!(benches, bench_pow);
criterion_main!(benches);
