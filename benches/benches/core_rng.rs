use criterion::{criterion_group, criterion_main, Criterion};
use sand_core::positional_rand;

fn positional_rand_throughput(c: &mut Criterion) {
    c.bench_function("positional_rand", |b| {
        b.iter(|| {
            let mut acc = 0u64;
            for y in 0..128 {
                for x in 0..128 {
                    acc ^= positional_rand(0x51ED, x, y, 7);
                }
            }
            acc
        });
    });
}

criterion_group!(benches, positional_rand_throughput);
criterion_main!(benches);
