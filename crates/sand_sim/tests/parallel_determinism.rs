//! S4: 1 thread ≡ N thread bit-bit (sayaçlar dahil).
//!
//! Senaryo: dikiş + kimya + gaz, 600 tick. Yazma `(y,x)` birleşimi +
//! reaksiyon seri (KARAR S4-react).

use sand_core::{PixelWorld, ACID, CHUNK_SIZE, OIL, SAND, SMOKE, WATER, WORLD_CHUNKS_X};
use sand_sim::{step_with_order_threads, with_thread_count, VisitOrder};

fn liquid_reaction_scripted_threads(seed: u64, threads: usize, ticks: u32) -> PixelWorld {
    with_thread_count(threads, || {
        let mut w = PixelWorld::test_scene(seed);
        let seam = CHUNK_SIZE as i32;
        for _ in 0..ticks {
            match w.tick {
                8 => w.paint_disk(seam, 110, 4, WATER),
                30 => w.paint_disk(seam + 6, 118, 3, OIL),
                70 => w.paint_disk(seam - 2, 70, 2, ACID),
                110 => w.paint_disk(seam, 50, 3, SMOKE),
                180 => w.paint_disk(90, 60, 2, SAND),
                240 => w.paint_disk(40, 80, 2, WATER),
                _ => {}
            }
            step_with_order_threads(&mut w, VisitOrder::Spatial, threads);
        }
        w
    })
}

#[test]
fn one_thread_equals_four_threads_600_ticks() {
    const TICKS: u32 = 600;
    const SEED: u64 = 0xF10D_51DE;
    let a = liquid_reaction_scripted_threads(SEED, 1, TICKS);
    let b = liquid_reaction_scripted_threads(SEED, 4, TICKS);
    assert_eq!(
        a, b,
        "1≡4 PixelWorld mismatch (counters, meta, chunks, awake_list)"
    );
    let c = liquid_reaction_scripted_threads(SEED ^ 1, 4, 40);
    let a_short = liquid_reaction_scripted_threads(SEED, 4, 40);
    assert_ne!(a_short.chunks, c.chunks, "different seed must differ");
}

fn run_orders_equal_threads(
    threads: usize,
    seed: u64,
    ticks: u32,
    setup: impl Fn(&mut PixelWorld) + Send + Sync,
) {
    let orders = [
        VisitOrder::Spatial,
        VisitOrder::Reverse,
        VisitOrder::Permute(0xA11D_5EED),
    ];
    let worlds: Vec<PixelWorld> = orders
        .iter()
        .map(|&order| {
            with_thread_count(threads, || {
                let mut w = PixelWorld::new(seed);
                setup(&mut w);
                for _ in 0..ticks {
                    step_with_order_threads(&mut w, order, threads);
                }
                w
            })
        })
        .collect();
    for (i, other) in worlds.iter().enumerate().skip(1) {
        assert_eq!(
            worlds[0], *other,
            "VisitOrder mismatch under {threads} threads: Spatial vs {:?}",
            orders[i]
        );
    }
}

#[test]
fn visit_order_independent_under_four_threads() {
    run_orders_equal_threads(4, 0xF10D, 120, |w| {
        *w = PixelWorld::test_scene(0xF10D);
        let seam = CHUNK_SIZE as i32;
        w.paint_disk(seam, 110, 4, WATER);
        w.paint_disk(seam + 6, 118, 3, OIL);
        w.paint_disk(seam - 2, 70, 2, ACID);
        w.paint_disk(seam, 50, 3, SMOKE);
        w.paint_disk(90, 60, 2, SAND);
        for cx in 0..WORLD_CHUNKS_X {
            w.wake_chunk(cx, 0);
        }
    });
}

#[test]
fn settled_world_visits_nothing_with_four_threads() {
    with_thread_count(4, || {
        let mut w = PixelWorld::test_scene(1);
        for _ in 0..20 {
            step_with_order_threads(&mut w, VisitOrder::Spatial, 4);
        }
        assert_eq!(w.awake_chunk_count(), 0);
        step_with_order_threads(&mut w, VisitOrder::Spatial, 4);
        assert_eq!(w.last_cells_visited, 0);
    });
}
