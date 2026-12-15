//! Bütün materyallerle rastgele döküm: dünya sakinleşip uyumalı, 1≡4 thread korunmalı.
//!
//! Debug derlemesinde `step` her tick INV-A/INV-B uyku değişmezlerini de denetler
//! (`cargo test -p sand_sim --test materials_fuzz`).

use sand_core::{positional_rand, PixelWorld, ALL_MATERIALS, EMPTY, STONE};
use sand_sim::{step_with_order_threads, VisitOrder};

const SEED: u64 = 0x0A11_4A7E;
const PAINT_TICKS: u32 = 300;
/// Döküm bittikten sonra uyuma için tanınan süre. Ölçülen: ~2000-2500 tick; en uzun
/// süren, kalan asidin kutunun taş zeminini yavaş yavaş yemesi (taş zarı 10/256).
const SETTLE_TICKS: u32 = 3200;

fn world() -> PixelWorld {
    let mut w = PixelWorld::new(SEED);
    // İki chunk genişliğinde kutu: dikişte (x=128) de döküm olsun.
    for x in 0..256 {
        w.set(x, 0, STONE, 0);
    }
    for y in 0..200 {
        w.set(0, y, STONE, 0);
        w.set(255, y, STONE, 0);
    }
    w
}

fn run(threads: usize) -> (PixelWorld, Option<u32>) {
    let mut w = world();
    let mut slept_at = None;
    for t in 0..PAINT_TICKS + SETTLE_TICKS {
        if t < PAINT_TICKS && t % 3 == 0 {
            let r = positional_rand(SEED, t as i32, 7, 0);
            let x = 8 + (r % 240) as i32;
            let y = 20 + ((r >> 16) % 160) as i32;
            let slot = (r >> 32) as usize % (ALL_MATERIALS.len() + 1);
            let id = if slot == 0 {
                EMPTY
            } else {
                ALL_MATERIALS[slot - 1]
            };
            w.paint_disk(x, y, 3, id);
        }
        step_with_order_threads(&mut w, VisitOrder::Spatial, threads);
        if t >= PAINT_TICKS && slept_at.is_none() && w.awake_chunk_count() == 0 {
            slept_at = Some(t - PAINT_TICKS);
        }
    }
    (w, slept_at)
}

#[test]
fn all_materials_settle_sleep_and_stay_thread_independent() {
    let (a, slept) = run(1);
    assert!(
        slept.is_some(),
        "döküm bittikten sonra {SETTLE_TICKS} tick içinde dünya uyumalı (uyanık: {})",
        a.awake_chunk_count()
    );
    let (b, _) = run(4);
    assert_eq!(a, b, "1 thread ≡ 4 thread");
}
