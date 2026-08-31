use criterion::{criterion_group, criterion_main, BatchSize, BenchmarkId, Criterion};
use sand_core::{PixelWorld, CHUNK_SIZE, SAND, STONE, WATER};
use sand_sim::{step_with_order_threads, VisitOrder};

fn step1(world: &mut PixelWorld) {
    step_with_order_threads(world, VisitOrder::Spatial, 1);
}

fn half_chunk_falling(seed: u64) -> PixelWorld {
    let mut world = PixelWorld::new(seed);
    for y in CHUNK_SIZE / 2..CHUNK_SIZE {
        for x in 0..CHUNK_SIZE {
            world.set(x as i32, y as i32, SAND, 0);
        }
    }
    world.wake_chunk(0, 0);
    world
}

fn settled_world(seed: u64) -> PixelWorld {
    let mut world = PixelWorld::test_scene(seed);
    for _ in 0..30 {
        step1(&mut world);
    }
    world
}

fn one_active_chunk(seed: u64) -> PixelWorld {
    let mut world = PixelWorld::test_scene(seed);
    world.force_sleep_all();
    world.wake_only(3, 2);
    world.paint_disk(
        3 * CHUNK_SIZE as i32 + 64,
        2 * CHUNK_SIZE as i32 + 64,
        6,
        SAND,
    );
    world
}

fn water_basin_settling(seed: u64) -> PixelWorld {
    let mut world = PixelWorld::new(seed);
    for x in 16..=90 {
        world.set(x, 8, STONE, 0);
    }
    for y in 8..=36 {
        world.set(16, y, STONE, 0);
        world.set(90, y, STONE, 0);
    }
    world.paint_disk(53, 28, 10, WATER);
    world
}

fn settled_lake(seed: u64) -> PixelWorld {
    let mut world = water_basin_settling(seed);
    for _ in 0..450 {
        step1(&mut world);
    }
    world
}

fn tick_half_chunk_falling_sand(c: &mut Criterion) {
    c.bench_function("tick_half_chunk_falling_sand", |b| {
        b.iter_batched(
            || half_chunk_falling(0xA11),
            |mut world| step1(&mut world),
            BatchSize::SmallInput,
        );
    });
}

fn tick_settled_world(c: &mut Criterion) {
    c.bench_function("tick_settled_world", |b| {
        b.iter_batched(
            || settled_world(0xBEEF),
            |mut world| step1(&mut world),
            BatchSize::SmallInput,
        );
    });
}

fn tick_one_active_chunk(c: &mut Criterion) {
    c.bench_function("tick_one_active_chunk", |b| {
        b.iter_batched(
            || one_active_chunk(0xCAFE),
            |mut world| step1(&mut world),
            BatchSize::SmallInput,
        );
    });
}

fn tick_water_basin_settling(c: &mut Criterion) {
    c.bench_function("tick_water_basin_settling", |b| {
        b.iter_batched(
            || water_basin_settling(0xA11A),
            |mut world| step1(&mut world),
            BatchSize::SmallInput,
        );
    });
}

fn tick_settled_lake(c: &mut Criterion) {
    c.bench_function("tick_settled_lake", |b| {
        b.iter_batched(
            || settled_lake(0x1A7E),
            |mut world| step1(&mut world),
            BatchSize::SmallInput,
        );
    });
}

fn tick_half_chunk_thread_scaling(c: &mut Criterion) {
    let mut group = c.benchmark_group("tick_half_chunk_falling_sand_threads");
    for n in [1usize, 2, 4, 8] {
        let pool = (n > 1).then(|| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(n)
                .build()
                .expect("bench pool")
        });
        group.bench_with_input(BenchmarkId::from_parameter(n), &n, move |b, &n| {
            b.iter_batched(
                || half_chunk_falling(0xA11),
                |mut world| {
                    if let Some(ref p) = pool {
                        p.install(|| {
                            step_with_order_threads(&mut world, VisitOrder::Spatial, n);
                        });
                    } else {
                        step1(&mut world);
                    }
                },
                BatchSize::SmallInput,
            );
        });
    }
    group.finish();
}

fn tick_water_basin_thread_scaling(c: &mut Criterion) {
    let mut group = c.benchmark_group("tick_water_basin_settling_threads");
    for n in [1usize, 2, 4, 8] {
        let pool = (n > 1).then(|| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(n)
                .build()
                .expect("bench pool")
        });
        group.bench_with_input(BenchmarkId::from_parameter(n), &n, move |b, &n| {
            b.iter_batched(
                || water_basin_settling(0xA11A),
                |mut world| {
                    if let Some(ref p) = pool {
                        p.install(|| {
                            step_with_order_threads(&mut world, VisitOrder::Spatial, n);
                        });
                    } else {
                        step1(&mut world);
                    }
                },
                BatchSize::SmallInput,
            );
        });
    }
    group.finish();
}

criterion_group!(
    benches,
    tick_half_chunk_falling_sand,
    tick_settled_world,
    tick_one_active_chunk,
    tick_water_basin_settling,
    tick_settled_lake,
    tick_half_chunk_thread_scaling,
    tick_water_basin_thread_scaling
);
criterion_main!(benches);
