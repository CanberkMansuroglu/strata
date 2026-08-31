//! S3: dirty rect gerçek tarama/upload kutusu. FULL-stamp yok.
//!
//! Envanter (audit 10.3 / 10.4 / 10.6): uyanışta FULL sayesinde tesadüfen
//! doğru kalan yollar — her biri aşağıda ayrı test.

use sand_core::{
    Cell, DirtyRect, PixelWorld, ACID, CHUNK_SIZE, SAND, SMOKE, SMOKE_LIFETIME, STONE, WATER,
};
use sand_sim::step;

fn stone_basin(w: &mut PixelWorld, x0: i32, y0: i32, x1: i32, y1: i32) {
    for x in x0..=x1 {
        w.set(x, y0, STONE, 0);
    }
    for y in y0..=y1 {
        w.set(x0, y, STONE, 0);
        w.set(x1, y, STONE, 0);
    }
}

fn count_id(w: &PixelWorld, id: sand_core::MaterialId) -> u32 {
    let mut n = 0u32;
    for cy in 0..sand_core::WORLD_CHUNKS_Y {
        for cx in 0..sand_core::WORLD_CHUNKS_X {
            n += w.chunk(cx, cy).count_material(id);
        }
    }
    n
}

#[test]
fn single_drop_dirty_is_small_fraction_of_chunk() {
    let mut w = PixelWorld::new(0xD187);
    w.force_sleep_all();
    w.set(40, 80, SAND, 0);
    let d = w.chunk_meta(0, 0).dirty;
    assert!(d.valid);
    assert!(!d.is_full());
    assert!(
        d.pixel_count() < (CHUNK_SIZE * CHUNK_SIZE / 8) as u32,
        "single cell must not stamp FULL, pixel_count={}",
        d.pixel_count()
    );

    let snapshot: Vec<Cell> = {
        let chunk = w.chunk(0, 0);
        (0..CHUNK_SIZE)
            .flat_map(|y| (0..CHUNK_SIZE).map(move |x| chunk.cell(x, y)))
            .collect()
    };
    let scan = d.block_aligned_expanded();
    step(&mut w);

    let chunk = w.chunk(0, 0);
    let mut touched_outside = 0u32;
    for y in 0..CHUNK_SIZE {
        for x in 0..CHUNK_SIZE {
            if scan.contains(x as u8, y as u8) {
                continue;
            }
            if chunk.cell(x, y) != snapshot[y * CHUNK_SIZE + x] {
                touched_outside += 1;
            }
        }
    }
    assert_eq!(
        touched_outside, 0,
        "cells outside expanded dirty must be untouched"
    );
    assert!(w.material(40, 79) == SAND || w.material(40, 80) == SAND);
    let after = w.chunk_meta(0, 0).dirty;
    assert!(!after.is_full());
    assert!(after.pixel_count() < (CHUNK_SIZE * CHUNK_SIZE / 4) as u32);
}

#[test]
fn keep_awake_pending_acid_stays_in_rect() {
    // Audit 10.4: keep_awake_no_dirty dirty açmazdı; FULL tesadüfen tarardı.
    let mut w = PixelWorld::new(0xAC1D);
    for x in 20..40 {
        w.set(x, 4, STONE, 0);
    }
    w.set(30, 5, ACID, 0);
    w.force_sleep_all();
    w.set(30, 5, ACID, 0);
    let d0 = w.chunk_meta(0, 0).dirty;
    assert!(d0.contains(30, 5));
    assert!(!d0.is_full());

    let stone0 = count_id(&w, STONE);
    let mut ate = false;
    for _ in 0..2000 {
        step(&mut w);
        if count_id(&w, STONE) < stone0 {
            ate = true;
            break;
        }
        if w.awake_chunk_count() == 0 {
            break;
        }
    }
    assert!(
        ate || count_id(&w, ACID) > 0 && w.awake_chunk_count() > 0,
        "pending acid must remain scannable (not frozen outside dirty); stone {stone0}→{} acid={} awake={}",
        count_id(&w, STONE),
        count_id(&w, ACID),
        w.awake_chunk_count()
    );
}

#[test]
fn distant_wake_still_ages_gas_in_same_chunk() {
    // Audit 10.6: gaz dirty dışında kalırsa ölümsüzdü; FULL kapsardı.
    let mut w = PixelWorld::new(0x6A5E);
    w.set(16, 16, SMOKE, SMOKE_LIFETIME);
    w.force_sleep_all();
    assert_eq!(w.chunk(0, 0).count_material(SMOKE), 1);
    w.set(100, 100, SAND, 0);
    assert!(w.chunk_meta(0, 0).awake);
    let sand_dirty = w.chunk_meta(0, 0).dirty;
    assert!(
        !sand_dirty.contains(16, 16) || sand_dirty.pixel_count() < 32,
        "sand wake rect should not be FULL covering the smoke by accident"
    );
    for _ in 0..(u32::from(SMOKE_LIFETIME) + 8) {
        step(&mut w);
    }
    assert_eq!(
        count_id(&w, SMOKE),
        0,
        "gas in an awake chunk must age even if outside the waking write rect"
    );
}

#[test]
fn settled_lake_drop_does_not_full_scan() {
    let mut w = PixelWorld::new(0x7A7E);
    stone_basin(&mut w, 16, 4, 80, 50);
    w.paint_disk(48, 20, 6, WATER);
    for _ in 0..400 {
        step(&mut w);
    }
    assert_eq!(w.awake_chunk_count(), 0);
    w.paint_disk(48, 26, 1, SAND);
    let d = w.chunk_meta(0, 0).dirty;
    assert!(d.valid);
    assert!(!d.is_full());
    assert!(
        d.pixel_count() < (CHUNK_SIZE * CHUNK_SIZE / 4) as u32,
        "drop on slept lake must not FULL-stamp, count={}",
        d.pixel_count()
    );
    step(&mut w);
    assert!(w.last_cells_visited > 0);
    assert!(
        w.last_cells_visited < (CHUNK_SIZE * CHUNK_SIZE) as u64,
        "must not visit a full chunk of blocks, visited={}",
        w.last_cells_visited
    );
}

#[test]
fn upload_rect_matches_dirty_not_full() {
    let mut w = PixelWorld::new(1);
    w.set(12, 34, SAND, 0);
    let d = w.chunk_meta(0, 0).dirty;
    assert_eq!(
        d,
        DirtyRect {
            min_x: 12,
            min_y: 34,
            max_x: 12,
            max_y: 34,
            valid: true,
        }
    );
}
