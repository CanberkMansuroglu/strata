//! S2: bir fazın çıktısı blok gezim/yazma sırasından bağımsızdır.
//!
//! Üç sıra (`Spatial`, `Reverse`, `Permute`) aynı seed + aynı input →
//! bit-bit aynı dünya. S4 rayon 1≡N provası.

use sand_core::{PixelWorld, ACID, CHUNK_SIZE, OIL, SAND, SMOKE, STONE, WATER, WORLD_CHUNKS_X};
use sand_sim::{step_with_order, VisitOrder};

fn run_orders_equal(seed: u64, ticks: u32, setup: impl Fn(&mut PixelWorld)) {
    let orders = [
        VisitOrder::Spatial,
        VisitOrder::Reverse,
        VisitOrder::Permute(0xA11D_5EED),
        VisitOrder::Permute(0xC0FF_EE42),
    ];
    let mut worlds = Vec::with_capacity(orders.len());
    for &order in &orders {
        let mut w = PixelWorld::new(seed);
        setup(&mut w);
        for _ in 0..ticks {
            step_with_order(&mut w, order);
        }
        worlds.push(w);
    }
    let spatial = &worlds[0];
    for (i, other) in worlds.iter().enumerate().skip(1) {
        assert_eq!(
            spatial, other,
            "VisitOrder mismatch: Spatial vs {:?} (index {i})",
            orders[i]
        );
    }
}

fn stone_floor(w: &mut PixelWorld, y: i32, x0: i32, x1: i32) {
    for x in x0..=x1 {
        w.set(x, y, STONE, 0);
    }
}

fn stone_basin(w: &mut PixelWorld, x0: i32, y0: i32, x1: i32, y1: i32) {
    for x in x0..=x1 {
        w.set(x, y0, STONE, 0);
    }
    for y in y0..=y1 {
        w.set(x0, y, STONE, 0);
        w.set(x1, y, STONE, 0);
    }
}

#[test]
fn order_independent_single_grain() {
    run_orders_equal(1, 40, |w| {
        w.set(64, 50, SAND, 0);
        w.wake_chunk(0, 0);
    });
}

#[test]
fn order_independent_sand_pile_on_column() {
    run_orders_equal(3, 250, |w| {
        for y in 0..16 {
            w.set(64, y, STONE, 0);
        }
        w.wake_chunk(0, 0);
        w.paint_disk(64, 28, 3, SAND);
    });
}

#[test]
fn order_independent_adjacent_diagonals() {
    // KARAR 6'nın çekirdeği: aynı satırda komşu bloklar çapraz peek paylaşır.
    run_orders_equal(0xD1A6, 80, |w| {
        stone_floor(w, 8, 20, 90);
        for x in 30..80 {
            w.set(x, 12, SAND, 0);
            w.set(x, 13, SAND, 0);
        }
        w.wake_chunk(0, 0);
    });
}

#[test]
fn order_independent_chunk_seam() {
    run_orders_equal(42, 200, |w| {
        let bx = CHUNK_SIZE as i32;
        for x in 0..bx + 24 {
            w.set(x, 40, STONE, 0);
        }
        w.wake_chunk(0, 0);
        w.wake_chunk(1, 0);
        w.paint_disk(bx - 1, 55, 4, SAND);
    });
}

#[test]
fn order_independent_borrowed_seam() {
    run_orders_equal(1, 30, |w| {
        let seam = CHUNK_SIZE as i32;
        for x in seam - 4..seam + 4 {
            w.set(x, 0, STONE, 0);
        }
        w.set(seam - 1, 10, SAND, 0);
        w.force_sleep_all();
        w.wake_chunk(1, 0);
    });
}

#[test]
fn order_independent_water_basin() {
    run_orders_equal(0x11, 360, |w| {
        stone_basin(w, 20, 8, 68, 40);
        w.paint_disk(44, 32, 7, WATER);
    });
}

#[test]
fn order_independent_density_and_gas() {
    run_orders_equal(0x44, 200, |w| {
        stone_basin(w, 16, 6, 56, 30);
        for y in 7..20 {
            for x in 17..56 {
                w.set(x, y, WATER, 0);
            }
        }
        w.paint_disk(36, 22, 3, SAND);
        w.paint_disk(40, 10, 2, OIL);
        w.paint_disk(28, 8, 2, SMOKE);
    });
}

#[test]
fn order_independent_liquid_reaction_seam() {
    run_orders_equal(0xF10D, 180, |w| {
        *w = PixelWorld::test_scene(0xF10D);
        let seam = CHUNK_SIZE as i32;
        // Paint happens mid-script in the original test; here we front-load
        // a mixed seam so every tick still stresses peek + chemistry.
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
fn order_independent_scripted_paints_between_ticks() {
    let orders = [
        VisitOrder::Spatial,
        VisitOrder::Reverse,
        VisitOrder::Permute(0x51DE),
    ];
    let mut worlds = Vec::new();
    for &order in &orders {
        let mut w = PixelWorld::new(0xC0FFEE);
        for y in 0..2 {
            for x in 0..CHUNK_SIZE {
                w.set(x as i32, y, STONE, 1);
            }
        }
        w.wake_chunk(0, 0);
        for _ in 0..200 {
            match w.tick {
                5 => w.paint_disk(30, 10, 0, SAND),
                12 => w.paint_disk(40, 90, 2, SAND),
                40 => w.paint_disk(50, 20, 1, STONE),
                80 => w.paint_disk(70, 100, 3, SAND),
                _ => {}
            }
            step_with_order(&mut w, order);
        }
        worlds.push(w);
    }
    assert_eq!(worlds[0], worlds[1]);
    assert_eq!(worlds[0], worlds[2]);
}
