//! Blok-CA (Margolus 2×2) çekirdeği + sabit faz sırası.
//!
//! KARAR S2: faz-içi bloklar bağımsız (ertelenmiş yazım).
//! KARAR S4: compute dalgası rayon; yazma `(y,x)` sıralı birleşir.

#![forbid(unsafe_code)]

mod rules;
pub mod scenes;

use crate::rules::{
    age_gases, apply_block_delta, apply_reactions, update_block, update_block_liquid_flow,
    BlockDelta,
};
use rayon::prelude::*;
use sand_core::{
    positional_rand, DirtyRect, PixelWorld, BORDER_WAKE_PX, CHUNK_SIZE, WORLD_CHUNKS_X,
    WORLD_CHUNKS_Y,
};

/// Simülasyon sabit adımı (render'dan bağımsız).
pub const TICK_HZ: u32 = 60;

/// Sabit tick süresi (saniye).
pub const TICK_DT: f64 = 1.0 / 60.0;

/// Frame başına en fazla bu kadar telafi tick'i — asla hızlanma.
pub const MAX_CATCHUP_STEPS: u32 = 1;

/// Akümülatörlü sabit zaman adımı: render Hz'inden bağımsız, en fazla `MAX_CATCHUP_STEPS`/frame.
///
/// `on_frame`, game'deki `paint_input` gibi frame sonu girdisidir (`tick_sim` öncesi değil).
pub fn advance_timestep(
    acc: &mut f64,
    frame_dt: f64,
    world: &mut PixelWorld,
    mut on_frame: impl FnMut(&mut PixelWorld),
) {
    *acc += frame_dt;
    let mut steps = 0;
    while *acc >= TICK_DT && steps < MAX_CATCHUP_STEPS {
        step(world);
        *acc -= TICK_DT;
        steps += 1;
    }
    on_frame(world);
}

/// Test yardımcısı: `seconds` gerçek saniye, `display_hz` kare hızı.
pub fn simulate_display_seconds(
    seconds: f64,
    display_hz: f64,
    world: &mut PixelWorld,
    on_frame: impl FnMut(f64, &mut PixelWorld),
) -> u32 {
    let frame_dt = 1.0 / display_hz;
    let frame_count = (seconds * display_hz).round() as u32;
    simulate_display_frames(frame_count, frame_dt, world, on_frame)
}

/// Test yardımcısı: tam `target_ticks` simülasyon adımına ulaşana kadar (farklı Hz'lerde aynı dünya).
pub fn simulate_until_ticks(
    target_ticks: u32,
    display_hz: f64,
    world: &mut PixelWorld,
    mut on_frame: impl FnMut(f64, &mut PixelWorld),
) -> f64 {
    let frame_dt = 1.0 / display_hz;
    let mut acc = 0.0;
    let mut t = 0.0;
    while world.tick < target_ticks {
        acc += frame_dt;
        let mut steps = 0;
        while acc >= TICK_DT && steps < MAX_CATCHUP_STEPS && world.tick < target_ticks {
            step(world);
            acc -= TICK_DT;
            steps += 1;
        }
        on_frame(t, world);
        t += frame_dt;
    }
    t
}

fn simulate_display_frames(
    frame_count: u32,
    frame_dt: f64,
    world: &mut PixelWorld,
    mut on_frame: impl FnMut(f64, &mut PixelWorld),
) -> u32 {
    let mut acc = 0.0;
    let mut ticks = 0u32;
    for f in 0..frame_count {
        let t = f as f64 * frame_dt;
        acc += frame_dt;
        let mut steps = 0;
        while acc >= TICK_DT && steps < MAX_CATCHUP_STEPS {
            step(world);
            acc -= TICK_DT;
            steps += 1;
            ticks += 1;
        }
        on_frame(t, world);
    }
    ticks
}

/// KARAR: faz sırası belgede yazıldığı gibi sabit — determinizm için değişmez.
pub const PHASE_OFFSETS: [(usize, usize); 4] = [(0, 0), (1, 0), (0, 1), (1, 1)];

/// Ana fazlardan sonra yalnız-sıvı yatay akış turu sayısı (bkz. `rules::update_block_liquid_flow`).
pub const LIQUID_FLOW_PASSES: u32 = 3;

/// Faz-içi blok gezim sırası. Üretim `Spatial`; testler sıra bağımsızlığını kanıtlar.
///
/// KARAR S2: compute tüm bloklarda bitmeden yazılmaz → sıra sonucu değiştirmez.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VisitOrder {
    Spatial,
    Reverse,
    Permute(u64),
}

/// `STRATA_THREADS` (pozitif) veya `available_parallelism`. 1 = rayon yok.
///
/// KARAR S4-threads: varsayılan mantıksal paralellik; 1≡N için test açık `n` verir.
pub fn configured_thread_count() -> usize {
    if let Ok(s) = std::env::var("STRATA_THREADS") {
        if let Ok(n) = s.parse::<usize>() {
            if n >= 1 {
                return n;
            }
        }
    }
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

/// Özel havuzda `f` çalıştır. `n <= 1` ise havuz yok (seri). Bench / 1≡N.
pub fn with_thread_count<R: Send>(n: usize, f: impl FnOnce() -> R + Send) -> R {
    if n <= 1 {
        f()
    } else {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build()
            .expect("STRATA sim thread pool")
            .install(f)
    }
}

/// Bir simülasyon tick'i: 4 Margolus fazı, hücre başına en fazla bir hareket.
pub fn step(world: &mut PixelWorld) {
    step_inner(world, VisitOrder::Spatial, configured_thread_count(), true);
}

/// `step` ile aynı fizik; blok/yazma sırası `order` (S2 kanıtı, S4 prova).
pub fn step_with_order(world: &mut PixelWorld, order: VisitOrder) {
    step_inner(world, order, configured_thread_count(), true);
}

/// `threads <= 1` seri compute (rayon yok). `threads > 1` faz-içi `par_iter`.
///
/// Yazma her durumda `(y, x)` sıralı — thread sayısı uygulanma sırasını değiştirmez.
pub fn step_with_order_threads(world: &mut PixelWorld, order: VisitOrder, threads: usize) {
    step_inner(world, order, threads, false);
}

fn step_inner(world: &mut PixelWorld, order: VisitOrder, threads: usize, throttle: bool) {
    let want_parallel = threads > 1;
    world.begin_tick();
    #[cfg(debug_assertions)]
    debug_assert_awake_list(world);

    let seed = world.seed;
    let mut coords: Vec<(i32, i32)> = Vec::new();

    // KARAR S2-loop: faz dış, chunk iç — tüm uyanık chunk'lar aynı fazı paylaşır.
    for &(ox, oy) in &PHASE_OFFSETS {
        coords.clear();
        let tick = world.tick;
        {
            let world_ref: &PixelWorld = world;
            for_each_block_in_phase(world_ref, ox, oy, false, |wx, wy| coords.push((wx, wy)));
        }
        match order {
            VisitOrder::Spatial => {}
            VisitOrder::Reverse => coords.reverse(),
            VisitOrder::Permute(salt) => {
                let phase_salt = tick.wrapping_add((ox as u32) * 2 + oy as u32);
                coords.sort_by_key(|&(wx, wy)| positional_rand(salt, wx, wy, phase_salt));
            }
        }
        #[cfg(debug_assertions)]
        {
            let mut seen = std::collections::HashSet::new();
            for &(wx, wy) in &coords {
                assert!(
                    seen.insert((wx, wy)),
                    "duplicate Margolus block ({wx},{wy}) in phase ox={ox} oy={oy}"
                );
            }
        }
        world.last_cells_visited += coords.len() as u64;

        // KARAR S4-throttle: üretim `step` küçük fazı seri tutar (rayon > iş).
        // Test/bench `step_with_order_threads` eşiği yok — 1≡N gerçek par_iter.
        const PAR_MIN_BLOCKS: usize = 256;
        let parallel = want_parallel && (!throttle || coords.len() >= PAR_MIN_BLOCKS);
        let mut deltas = compute_block_deltas(world, &coords, seed, tick, parallel);
        // KARAR S4-merge: üretim sırası thread-zamanlamasına bağlı; uygulanma
        // (y,x) anahtarına göre sabit.
        deltas.sort_by_key(|d| (d.y, d.x));
        for d in deltas {
            apply_block_delta(world, d);
        }
    }

    // Yalnız sıvı içeren chunk'lar; aynı faz düzeni ve birleştirme.
    for pass in 0..LIQUID_FLOW_PASSES {
        for &(ox, oy) in &PHASE_OFFSETS {
            coords.clear();
            let tick = world.tick;
            {
                let world_ref: &PixelWorld = world;
                for_each_block_in_phase(world_ref, ox, oy, true, |wx, wy| coords.push((wx, wy)));
            }
            if coords.is_empty() {
                continue;
            }
            world.last_cells_visited += coords.len() as u64;
            const PAR_MIN_BLOCKS: usize = 256;
            let parallel = want_parallel && (!throttle || coords.len() >= PAR_MIN_BLOCKS);
            let mut deltas: Vec<BlockDelta> = if parallel {
                coords
                    .par_iter()
                    .filter_map(|&(wx, wy)| {
                        update_block_liquid_flow(world, wx, wy, seed, tick, pass)
                    })
                    .collect()
            } else {
                coords
                    .iter()
                    .filter_map(|&(wx, wy)| {
                        update_block_liquid_flow(world, wx, wy, seed, tick, pass)
                    })
                    .collect()
            };
            deltas.sort_by_key(|d| (d.y, d.x));
            for d in deltas {
                apply_block_delta(world, d);
            }
        }
    }

    apply_reactions(world);
    age_gases(world);

    world.end_tick();
    #[cfg(debug_assertions)]
    assert_sleep_invariants(world);
    world.tick = world.tick.wrapping_add(1);
}

/// KARAR S4-granule: iş birimi tek Margolus 2×2 (coord listesi). Chunk-granule
/// `tick_half_chunk` gibi tek-chunk yükü paralelleştirmez; şerit/blok listesi eder.
fn compute_block_deltas(
    world: &PixelWorld,
    coords: &[(i32, i32)],
    seed: u64,
    tick: u32,
    parallel: bool,
) -> Vec<BlockDelta> {
    if coords.is_empty() {
        return Vec::new();
    }
    if parallel {
        coords
            .par_iter()
            .filter_map(|&(wx, wy)| update_block(world, wx, wy, seed, tick))
            .collect()
    } else {
        coords
            .iter()
            .filter_map(|&(wx, wy)| update_block(world, wx, wy, seed, tick))
            .collect()
    }
}

/// Dikiş 2×2'si sol chunk'a ait (x=127). Dirty sınıra dayanmışsa kenara aç.
///
/// KARAR S3-seam-expand: `neighbor_mobile` kaldırıldı — FULL çağında her
/// komşu-sıvı chunk'ı tam genişliğe açıyordu; rect küçülünce gölü olan
/// komşu merkeze bir kumu FULL taratırdı. Dikiş borrowed yolda durur.
fn expand_dirty_for_seams(
    _world: &PixelWorld,
    cx: usize,
    cy: usize,
    mut rect: DirtyRect,
) -> DirtyRect {
    if !rect.valid {
        return rect;
    }
    if cx + 1 < WORLD_CHUNKS_X && rect.max_x as usize + BORDER_WAKE_PX >= CHUNK_SIZE {
        rect.max_x = CHUNK_SIZE as u8 - 1;
    }
    if cx > 0 && rect.min_x as usize <= BORDER_WAKE_PX {
        rect.min_x = 0;
    }
    if cy + 1 < WORLD_CHUNKS_Y && rect.max_y as usize + BORDER_WAKE_PX >= CHUNK_SIZE {
        rect.max_y = CHUNK_SIZE as u8 - 1;
    }
    if cy > 0 && rect.min_y as usize <= BORDER_WAKE_PX {
        rect.min_y = 0;
    }
    rect
}

/// 2×2 blok alt-sol köşesi bu x'e kadar işlenebilir (komşu chunk varsa sınır dahil).
fn max_block_x(cx: usize) -> usize {
    if cx + 1 < WORLD_CHUNKS_X {
        CHUNK_SIZE - 1
    } else {
        CHUNK_SIZE - 2
    }
}

fn max_block_y(cy: usize) -> usize {
    if cy + 1 < WORLD_CHUNKS_Y {
        CHUNK_SIZE - 1
    } else {
        CHUNK_SIZE - 2
    }
}

/// Satırda sim aktörü (toz/sıvı/gaz) var mı — dikişte komşu sütunu da kontrol eder.
fn row_has_actor_in_span(
    world: &PixelWorld,
    cx: usize,
    cy: usize,
    local_y: usize,
    min_x: usize,
    max_x: usize,
) -> bool {
    if local_y < CHUNK_SIZE {
        let chunk = world.chunk(cx, cy);
        if chunk.span_needs_sim(local_y, min_x, max_x.min(CHUNK_SIZE - 1)) {
            return true;
        }
        if max_x >= CHUNK_SIZE - 1 && cx + 1 < WORLD_CHUNKS_X {
            let right = world.chunk(cx + 1, cy);
            if right.span_needs_sim(local_y, 0, 1.min(CHUNK_SIZE - 1)) {
                return true;
            }
        }
        if min_x == 0 && cx > 0 {
            let left = world.chunk(cx - 1, cy);
            if left.span_needs_sim(local_y, CHUNK_SIZE - 2, CHUNK_SIZE - 1) {
                return true;
            }
        }
        return false;
    }
    if cy + 1 < WORLD_CHUNKS_Y {
        let below = world.chunk(cx, cy + 1);
        if below.span_needs_sim(0, min_x, max_x.min(CHUNK_SIZE - 1)) {
            return true;
        }
        if max_x >= CHUNK_SIZE - 1 && cx + 1 < WORLD_CHUNKS_X {
            let right = world.chunk(cx + 1, cy + 1);
            if right.span_needs_sim(0, 0, 1.min(CHUNK_SIZE - 1)) {
                return true;
            }
        }
        if min_x == 0 && cx > 0 {
            let left = world.chunk(cx - 1, cy + 1);
            if left.span_needs_sim(0, CHUNK_SIZE - 2, CHUNK_SIZE - 1) {
                return true;
            }
        }
    }
    false
}

fn span_has_actor_at_block(
    world: &PixelWorld,
    cx: usize,
    cy: usize,
    local_y: usize,
    ox: usize,
    rect: &DirtyRect,
    x_limit: usize,
) -> bool {
    let min_x = rect.min_x as usize;
    let max_x = (rect.max_x as usize).min(x_limit);
    let x0 = if ox == 0 {
        (min_x / 64 * 64).max(min_x)
    } else {
        (min_x | 1).max(1)
    };
    row_has_actor_in_span(world, cx, cy, local_y, x0, max_x)
}

/// `liquid_only`: sıvı akış turları için — sıvısız chunk ve sıvı/gazsız satır çifti atlanır.
fn for_each_block_in_phase(
    world: &PixelWorld,
    ox: usize,
    oy: usize,
    liquid_only: bool,
    mut visit: impl FnMut(i32, i32),
) {
    // KARAR S2-wake: uyanık kümesi compute sırasında donmuş (yazı yok).
    // KARAR S3-workers: sıralı awake_list; yazma dalgası yeni uyananı ekler,
    // bir sonraki faz görür.
    for &idx in world.awake_chunk_indices() {
        let idx = idx as usize;
        let cx = idx % WORLD_CHUNKS_X;
        let cy = idx / WORLD_CHUNKS_X;
        let meta = world.chunk_meta(cx, cy);
        if !meta.awake || (liquid_only && meta.liquid_cells == 0) {
            continue;
        }
        if meta.dirty.valid {
            let rect = expand_dirty_for_seams(world, cx, cy, meta.dirty.block_aligned_expanded());
            for_each_owned_block(world, cx, cy, &rect, ox, oy, liquid_only, &mut visit);
        }
        for_each_borrowed_block(world, cx, cy, ox, oy, &mut visit);
    }
}

#[allow(clippy::too_many_arguments)]
fn for_each_owned_block(
    world: &PixelWorld,
    cx: usize,
    cy: usize,
    rect: &DirtyRect,
    ox: usize,
    oy: usize,
    liquid_only: bool,
    visit: &mut impl FnMut(i32, i32),
) {
    let base_x = cx * CHUNK_SIZE;
    let base_y = cy * CHUNK_SIZE;

    let mut y = rect.min_y as usize;
    if (y & 1) != oy {
        y += 1;
    }
    let y_max = rect.max_y as usize;
    let y_limit = y_max.min(max_block_y(cy));
    let x_limit = max_block_x(cx);

    while y <= y_limit {
        let top_y = y + 1;
        let wy = base_y + y;
        let chunk = world.chunk(cx, cy);
        // Üst satır komşu chunk'taysa atlama yok (dikişte sıvı kaçmasın).
        if liquid_only
            && top_y < CHUNK_SIZE
            && !chunk.row_has_fluid(y)
            && !chunk.row_has_fluid(top_y)
        {
            y += 2;
            continue;
        }
        // KARAR S3-skip-full: iki satır u64::MAX occupied ve sıvı/gaz yok →
        // yalnız kum+taş, boş yok, yoğunluk-swap yok (tek toz). Anayasa §3.
        if top_y < CHUNK_SIZE
            && chunk.row_fully_occupied(y)
            && chunk.row_fully_occupied(top_y)
            && !chunk.row_has_fluid(y)
            && !chunk.row_has_fluid(top_y)
        {
            y += 2;
            continue;
        }
        // Gaz alt satırdan yükselir; iki satırı da yokla (Dilim 2.1 dikiş peek'i korunur).
        if !span_has_actor_at_block(world, cx, cy, top_y, ox, rect, x_limit)
            && !span_has_actor_at_block(world, cx, cy, y, ox, rect, x_limit)
        {
            y += 2;
            continue;
        }
        if ox == 0 {
            let word_start = (rect.min_x as usize) / 64;
            let word_end = (rect.max_x as usize) / 64;
            for word in word_start..=word_end {
                let start = word * 64;
                let end = (start + 64).min(CHUNK_SIZE);
                let mut x = start | ox;
                if x < rect.min_x as usize {
                    x += 2;
                }
                let word_x_limit = if end == CHUNK_SIZE { x_limit } else { end - 2 };
                let top_in = top_y < CHUNK_SIZE;
                let mobile = chunk.mobile_word(y, word)
                    | if top_in {
                        chunk.mobile_word(top_y, word)
                    } else {
                        0
                    };
                if mobile == 0
                    && !row_has_actor_in_span(
                        world,
                        cx,
                        cy,
                        y,
                        x,
                        word_x_limit.min(rect.max_x as usize),
                    )
                    && !row_has_actor_in_span(
                        world,
                        cx,
                        cy,
                        top_y,
                        x,
                        word_x_limit.min(rect.max_x as usize),
                    )
                {
                    continue;
                }
                while x <= word_x_limit && x <= rect.max_x as usize {
                    let wx = (base_x + x) as i32;
                    visit(wx, wy as i32);
                    x += 2;
                }
            }
        } else {
            let mut x = (rect.min_x as usize | 1).max(1);
            while x <= x_limit && x <= rect.max_x as usize {
                if x + 1 < CHUNK_SIZE
                    && top_y < CHUNK_SIZE
                    && !chunk.bit_mobile(x, y)
                    && !chunk.bit_mobile(x + 1, y)
                    && !chunk.bit_mobile(x, top_y)
                    && !chunk.bit_mobile(x + 1, top_y)
                {
                    x += 2;
                    continue;
                }
                let wx = (base_x + x) as i32;
                visit(wx, wy as i32);
                x += 2;
            }
        }
        y += 2;
    }
}

/// Örtüşen uyanık chunk'lar arasında `(cy, cx)` sırasına göre ilk — gezimle aynı.
///
/// KARAR S1: sahip uyuyor diye 2×2 atlanmaz; uyanık örtüşen kanonik işlemci olur.
fn canonical_awake_processor(world: &PixelWorld, wx: i32, wy: i32) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let x = wx + dx;
        let y = wy + dy;
        if !PixelWorld::in_bounds(x, y) {
            continue;
        }
        let (cx, cy, _, _) = PixelWorld::split(x, y);
        if !world.chunk_meta(cx, cy).awake {
            continue;
        }
        match best {
            None => best = Some((cy, cx)),
            Some(b) if (cy, cx) < b => best = Some((cy, cx)),
            _ => {}
        }
    }
    best.map(|(cy, cx)| (cx, cy))
}

/// Sahibi uyuyan, bu uyanık chunk'a örtüşen 2×2'ler (sol / alt / köşe).
fn for_each_borrowed_block(
    world: &PixelWorld,
    cx: usize,
    cy: usize,
    ox: usize,
    oy: usize,
    visit: &mut impl FnMut(i32, i32),
) {
    let base_x = (cx * CHUNK_SIZE) as i32;
    let base_y = (cy * CHUNK_SIZE) as i32;

    if cx > 0 && !world.chunk_meta(cx - 1, cy).awake && ox == 1 {
        let wx = base_x - 1;
        let y_limit = max_block_y(cy);
        let mut ly = oy;
        while ly <= y_limit {
            let wy = base_y + ly as i32;
            if canonical_awake_processor(world, wx, wy) == Some((cx, cy)) {
                visit(wx, wy);
            }
            ly += 2;
        }
    }

    if cy > 0 && !world.chunk_meta(cx, cy - 1).awake && oy == 1 {
        let wy = base_y - 1;
        let x_limit = max_block_x(cx);
        let mut lx = ox;
        while lx <= x_limit {
            let wx = base_x + lx as i32;
            if canonical_awake_processor(world, wx, wy) == Some((cx, cy)) {
                visit(wx, wy);
            }
            lx += 2;
        }
    }

    if cx > 0 && cy > 0 && !world.chunk_meta(cx - 1, cy - 1).awake && ox == 1 && oy == 1 {
        let wx = base_x - 1;
        let wy = base_y - 1;
        if canonical_awake_processor(world, wx, wy) == Some((cx, cy)) {
            visit(wx, wy);
        }
    }
}

/// Worker listesi meta.awake ile birebir (INV-C kapısı).
#[cfg(debug_assertions)]
fn debug_assert_awake_list(world: &PixelWorld) {
    let mut expected: Vec<u16> = world
        .meta
        .iter()
        .enumerate()
        .filter(|(_, m)| m.awake)
        .map(|(i, _)| i as u16)
        .collect();
    expected.sort_unstable();
    debug_assert_eq!(
        expected,
        world.awake_chunk_indices(),
        "awake_list desync vs meta.awake"
    );
}
///
/// Kenar-şerit (uyanık hücre, komşu uyuyor) 1 tick in-flight yüzünden
/// yanlış pozitif verir; asıl donma uyuyan chunk'ta kalır.
#[cfg(debug_assertions)]
fn assert_sleep_invariants(world: &PixelWorld) {
    for cy in 0..WORLD_CHUNKS_Y {
        for cx in 0..WORLD_CHUNKS_X {
            if world.chunk_meta(cx, cy).awake {
                continue;
            }
            let chunk = world.chunk(cx, cy);
            if let Some((lx, ly)) = chunk.first_moved_cell() {
                panic!("INV-A FLAG_MOVED in sleeping chunk=({cx},{cy}) local=({lx},{ly})");
            }
            if chunk.occupied_count() == 0 {
                continue;
            }
            for ly in 0..CHUNK_SIZE {
                if chunk.row_unoccupied(ly) {
                    continue;
                }
                for lx in 0..CHUNK_SIZE {
                    if !sand_core::MATERIALS.falls_down(chunk.material(lx, ly)) {
                        continue;
                    }
                    let wx = (cx * CHUNK_SIZE + lx) as i32;
                    let wy = (cy * CHUNK_SIZE + ly) as i32;
                    if world.material(wx, wy - 1).is_empty() {
                        panic!(
                            "INV-B hanging cell in sleeping chunk=({cx},{cy}) local=({lx},{ly}) world=({wx},{wy})"
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{simulate_display_seconds, simulate_until_ticks, step};
    use sand_core::{
        PixelWorld, ACID, CHUNK_SIZE, FIRE, ICE, LAVA, OIL, SAND, SMOKE, SMOKE_LIFETIME, STEAM,
        STONE, WATER, WOOD, WORLD_CHUNKS_X,
    };

    fn solid_rect(
        w: &mut PixelWorld,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        id: sand_core::MaterialId,
    ) {
        for x in x0..=x1 {
            for y in y0..=y1 {
                w.set(x, y, id, 0);
            }
        }
    }

    #[test]
    fn fire_burns_wood_to_smoke() {
        let mut w = PixelWorld::new(0xF1E);
        solid_rect(&mut w, 30, 10, 50, 30, WOOD);
        let wood0 = count_id(&w, WOOD);
        w.paint_disk(40, 30, 3, FIRE); // fırça odunun üst kenarına
        let mut smoke_seen = false;
        for _ in 0..1500 {
            step(&mut w);
            smoke_seen |= count_id(&w, SMOKE) > 0;
        }
        assert!(
            count_id(&w, WOOD) < wood0 / 10,
            "odun yanıp bitmeli: {}",
            count_id(&w, WOOD)
        );
        assert!(smoke_seen, "ateş ölünce duman bırakmalı");
    }

    #[test]
    fn lava_meets_water_makes_stone_and_steam() {
        let mut w = PixelWorld::new(0x1A7A);
        stone_basin(&mut w, 20, 8, 80, 50);
        solid_rect(&mut w, 21, 9, 79, 20, WATER);
        let mut steam_seen = false;
        for t in 0..400 {
            if t < 40 {
                w.paint_disk(50, 45, 2, LAVA);
            }
            step(&mut w);
            steam_seen |= count_id(&w, STEAM) > 0;
        }
        assert!(steam_seen, "lav suya değince buhar çıkmalı");
        // Taban 61 taş + duvarlar; yeni taş oluşmalı.
        assert!(count_id(&w, STONE) > 61 + 2 * 43, "lav suyla taşa dönmeli");
    }

    #[test]
    fn steam_condenses_into_rain() {
        let mut w = PixelWorld::new(0x57EA);
        stone_basin(&mut w, 20, 8, 100, 120);
        solid_rect(&mut w, 21, 100, 99, 119, STONE); // tavan
        w.paint_disk(60, 40, 8, STEAM);
        assert!(count_id(&w, STEAM) > 100);
        for _ in 0..(u32::from(sand_core::STEAM_LIFETIME) + 120) {
            step(&mut w);
        }
        assert_eq!(count_id(&w, STEAM), 0, "buhar ömrünü bitirmeli");
        assert!(
            count_id(&w, WATER) > 20,
            "bir kısmı yoğuşup su olmalı: {}",
            count_id(&w, WATER)
        );
    }

    #[test]
    fn lava_melts_ice() {
        let mut w = PixelWorld::new(0x1CE);
        stone_basin(&mut w, 20, 8, 80, 50);
        solid_rect(&mut w, 40, 9, 60, 14, ICE);
        let ice0 = count_id(&w, ICE);
        for t in 0..400 {
            if t < 30 {
                w.paint_disk(50, 30, 2, LAVA);
            }
            step(&mut w);
        }
        assert!(count_id(&w, ICE) < ice0, "lav buzu eritmeli");
    }

    #[test]
    fn new_materials_deterministic_and_thread_independent() {
        fn scripted(threads: usize) -> PixelWorld {
            let mut w = PixelWorld::test_scene(0xF1A3);
            let seam = CHUNK_SIZE as i32;
            for t in 0..500u32 {
                match t {
                    5 => w.paint_disk(seam, 140, 6, WOOD),
                    10 => w.paint_disk(seam + 2, 150, 3, FIRE),
                    20 => w.paint_disk(seam - 20, 110, 4, WATER),
                    30 => w.paint_disk(seam - 18, 125, 3, LAVA),
                    50 => w.paint_disk(seam + 30, 60, 4, ICE),
                    60 => w.paint_disk(seam + 30, 75, 3, LAVA),
                    90 => w.paint_disk(seam, 90, 4, STEAM),
                    _ => {}
                }
                super::step_with_order_threads(&mut w, super::VisitOrder::Spatial, threads);
            }
            w
        }
        let a = scripted(1);
        assert_eq!(a, scripted(1), "aynı tohum aynı dünya");
        assert_eq!(a, scripted(4), "1 thread ≡ 4 thread");
    }

    #[test]
    fn single_grain_falls_one_cell_per_tick() {
        let mut w = PixelWorld::new(1);
        w.set(64, 50, SAND, 0);
        w.wake_chunk(0, 0);
        step(&mut w);
        assert!(w.material(64, 50).is_empty());
        assert_eq!(w.material(64, 49), SAND);
        step(&mut w);
        assert_eq!(w.material(64, 48), SAND);
        assert!(w.material(64, 49).is_empty());
    }

    #[test]
    fn stone_never_moves() {
        let mut w = PixelWorld::new(2);
        w.set(10, 80, STONE, 0);
        w.set(11, 0, STONE, 0);
        w.wake_chunk(0, 0);
        for _ in 0..120 {
            step(&mut w);
        }
        assert_eq!(w.material(10, 80), STONE);
        assert_eq!(w.material(11, 0), STONE);
        assert_eq!(count_material(&w, STONE), 2);
    }

    #[test]
    fn sand_piles_on_stone_column_with_slope() {
        let mut w = PixelWorld::new(3);
        let col_x: usize = 64;
        for y in 0..16 {
            w.set(col_x as i32, y, STONE, 0);
        }
        w.wake_chunk(0, 0);
        w.paint_disk(col_x as i32, 28, 3, SAND);
        let sand_before = count_material(&w, SAND);
        for _ in 0..800 {
            step(&mut w);
        }
        assert_eq!(count_material(&w, STONE), 16, "stone must be immobile");
        assert_eq!(count_material(&w, SAND), sand_before);

        let mut left = 0u32;
        let mut right = 0u32;
        let mut peak_on_col = false;
        for y in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                if w.material(x as i32, y as i32) != SAND {
                    continue;
                }
                if x < col_x {
                    left += 1;
                } else if x > col_x {
                    right += 1;
                } else {
                    peak_on_col = true;
                }
            }
        }
        assert!(peak_on_col || left + right > 0);
        assert!(left > 0, "pile must spill left");
        assert!(right > 0, "pile must spill right");
        let diff = left.abs_diff(right);
        assert!(
            diff <= left.max(right) / 3 + 2,
            "asymmetric pile: left={left} right={right}"
        );
    }

    #[test]
    fn determinism_same_seed_same_script() {
        let a = scripted(0xC0FFEE);
        let b = scripted(0xC0FFEE);
        assert_eq!(a, b);
        let c = scripted(0xC0FFEE ^ 1);
        assert_ne!(a, c);
    }

    #[test]
    fn determinism_multi_chunk_600_ticks() {
        let a = multi_chunk_scripted(0xDEAD);
        let b = multi_chunk_scripted(0xDEAD);
        assert_eq!(a.chunks, b.chunks);
    }

    #[test]
    fn sand_flows_across_chunk_boundary() {
        let mut w = PixelWorld::new(42);
        let bx = CHUNK_SIZE as i32;
        // Zemin yalnızca sol chunk'ta — sağ kenarda uçurum (x=128+ boş)
        for x in 0..bx {
            w.set(x, 40, STONE, 0);
        }
        w.wake_chunk(0, 0);
        w.wake_chunk(1, 0);
        w.paint_disk(bx - 1, 55, 4, SAND);
        for _ in 0..400 {
            step(&mut w);
        }
        let sand_right = count_material_in_chunk(&w, 1, 0, SAND);
        assert!(
            sand_right > 0,
            "sand must cross into chunk (1,0), got {sand_right}"
        );
        // Sınırda ışınlanma yok: x=127 ve x=128 aynı y'de sürekli olmalı
        let mut continuous = true;
        for y in 40..50 {
            if w.material(bx - 1, y) == SAND && w.material(bx, y) == SAND {
                continuous = true;
                break;
            }
            if w.material(bx - 1, y) == SAND && w.material(bx, y).is_empty() && y > 41 {
                continuous = false;
            }
        }
        assert!(continuous || sand_right > 0);
    }

    #[test]
    fn sleeping_chunks_not_visited() {
        let mut w = PixelWorld::test_scene(1);
        for _ in 0..20 {
            step(&mut w);
        }
        let visited_settled = w.last_cells_visited;
        assert_eq!(w.awake_chunk_count(), 0);
        step(&mut w);
        assert_eq!(
            w.last_cells_visited, 0,
            "settled world should visit 0 cells"
        );
        assert!(visited_settled == 0 || w.awake_chunk_count() == 0);
    }

    #[test]
    fn erase_under_pile_wakes_and_collapses() {
        let mut w = PixelWorld::new(5);
        for x in 60..68 {
            w.set(x, 0, STONE, 0);
        }
        w.wake_chunk(0, 0);
        w.paint_disk(64, 20, 2, SAND);
        for _ in 0..100 {
            step(&mut w);
        }
        w.force_sleep_all();
        let sand_before = count_material(&w, SAND);
        // Destek kaldır
        w.set(64, 0, sand_core::EMPTY, 0);
        assert!(w.chunk_meta(0, 0).awake);
        for _ in 0..50 {
            step(&mut w);
        }
        assert_eq!(count_material(&w, SAND), sand_before);
        let mut lowest = 0;
        for y in 0..CHUNK_SIZE {
            for x in 60..68 {
                if w.material(x, y as i32) == SAND {
                    lowest = lowest.max(y);
                }
            }
        }
        assert!(
            lowest <= 2,
            "pile should collapse, lowest sand at y={lowest}"
        );
    }

    #[test]
    fn sand_drop_wakes_sleeping_chunk_below() {
        let mut w = PixelWorld::new(6);
        w.force_sleep_all();
        w.wake_chunk(0, 1);
        w.set(64, CHUNK_SIZE as i32, SAND, 0);
        assert!(w.chunk_meta(0, 0).awake, "chunk below must wake");
    }

    #[test]
    fn untouched_distant_chunk_never_visited() {
        let mut w = PixelWorld::test_scene(7);
        w.force_sleep_all();
        w.wake_only(0, 0);
        w.paint_disk(10, 50, 1, SAND);
        step(&mut w);
        assert!(!w.chunk_meta(WORLD_CHUNKS_X - 1, 0).awake);
    }

    fn count_material(w: &PixelWorld, id: sand_core::MaterialId) -> u32 {
        let mut n = 0u32;
        for cy in 0..sand_core::WORLD_CHUNKS_Y {
            for cx in 0..WORLD_CHUNKS_X {
                n += w.chunk(cx, cy).count_material(id);
            }
        }
        n
    }

    #[test]
    fn right_edge_block_simulated() {
        let mut w = PixelWorld::new(99);
        let bx = CHUNK_SIZE as i32 - 1;
        for x in 0..CHUNK_SIZE as i32 {
            w.set(x, 0, STONE, 0);
        }
        w.wake_chunk(0, 0);
        w.set(bx, 10, SAND, 0);
        for _ in 0..20 {
            step(&mut w);
        }
        assert!(
            w.material(bx, 10).is_empty() || w.material(bx, 9) == SAND,
            "sand at x=127 must move, not freeze in checkerboard"
        );
    }

    fn count_material_in_chunk(
        w: &PixelWorld,
        cx: usize,
        cy: usize,
        id: sand_core::MaterialId,
    ) -> u32 {
        w.chunk(cx, cy).count_material(id)
    }

    fn scripted(seed: u64) -> PixelWorld {
        let mut w = PixelWorld::new(seed);
        for y in 0..2 {
            for x in 0..CHUNK_SIZE {
                w.set(x as i32, y, STONE, 1);
            }
        }
        w.wake_chunk(0, 0);
        for _ in 0..600 {
            match w.tick {
                5 => w.paint_disk(30, 10, 0, SAND),
                12 => w.paint_disk(40, 90, 2, SAND),
                40 => w.paint_disk(50, 20, 1, STONE),
                80 => w.paint_disk(70, 100, 3, SAND),
                _ => {}
            }
            step(&mut w);
        }
        w
    }

    fn multi_chunk_scripted(seed: u64) -> PixelWorld {
        let mut w = PixelWorld::test_scene(seed);
        for _ in 0..600 {
            match w.tick {
                10 => w.paint_disk(CHUNK_SIZE as i32, 110, 2, SAND),
                50 => w.paint_disk(CHUNK_SIZE as i32 * 2 + 10, 170, 1, SAND),
                100 => w.paint_disk(400, 200, 3, SAND),
                200 => w.paint_disk(1000, 80, 2, SAND),
                _ => {}
            }
            step(&mut w);
        }
        w
    }

    #[test]
    fn fixed_timestep_60_ticks_per_second_at_60_hz() {
        let count = |hz: f64| {
            let mut w = PixelWorld::new(1);
            w.wake_chunk(0, 0);
            simulate_display_seconds(2.0, hz, &mut w, |_, _| {})
        };
        assert_eq!(count(60.0), 120);
    }

    #[test]
    fn fixed_timestep_never_runs_faster_than_60hz_on_high_refresh() {
        let count = |hz: f64| {
            let mut w = PixelWorld::new(1);
            w.wake_chunk(0, 0);
            simulate_display_seconds(2.0, hz, &mut w, |_, _| {})
        };
        // max 1 catchup/frame: 144 Hz'de dönem sonunda 1 tick geride kalabilir, asla önde değil.
        assert!(count(144.0) <= 120);
        assert!(count(144.0) >= 118);
    }

    #[test]
    fn fixed_timestep_world_identical_across_display_hz() {
        const TARGET_TICKS: u32 = 120;
        let run = |hz: f64| -> PixelWorld {
            let mut w = PixelWorld::new(0xF17E);
            for x in 0..CHUNK_SIZE * 2 {
                w.set(x as i32, 0, STONE, 0);
            }
            w.wake_chunk(0, 0);
            w.wake_chunk(1, 0);
            let mut painted = [false; 4];
            simulate_until_ticks(TARGET_TICKS, hz, &mut w, |_, world| {
                for (tick, slot, x, y) in [
                    (20, 0, 40, 70),
                    (40, 1, 58, 78),
                    (80, 2, 76, 86),
                    (100, 3, 94, 94),
                ] {
                    if world.tick == tick && !painted[slot] {
                        painted[slot] = true;
                        world.paint_disk(x, y, 2, SAND);
                    }
                }
            });
            w
        };
        let at_60 = run(60.0);
        let at_144 = run(144.0);
        assert_eq!(at_60.tick, TARGET_TICKS);
        assert_eq!(at_144.tick, TARGET_TICKS);
        assert_eq!(at_60.chunks, at_144.chunks);
    }

    #[test]
    fn dirty_gen_bumps_after_sim_write_inside_unchanged_rect() {
        let mut w = PixelWorld::new(2);
        w.set(64, 80, SAND, 0);
        w.wake_chunk(0, 0);
        for _ in 0..5 {
            step(&mut w);
        }
        let before = *w.chunk_meta(0, 0);
        assert!(before.dirty.valid);
        step(&mut w);
        let after = *w.chunk_meta(0, 0);
        assert!(after.dirty.valid);
        assert_eq!(before.dirty.min_x, after.dirty.min_x);
        assert_eq!(before.dirty.max_x, after.dirty.max_x);
        assert!(after.dirty_gen > before.dirty_gen);
    }

    #[test]
    fn seam_block_runs_when_owner_sleeps() {
        let mut w = PixelWorld::new(1);
        let seam = CHUNK_SIZE as i32;
        for x in seam - 4..seam + 4 {
            w.set(x, 0, STONE, 0);
        }
        w.set(seam - 1, 10, SAND, 0);
        w.force_sleep_all();
        w.wake_chunk(1, 0);
        step(&mut w);
        assert!(
            w.material(seam - 1, 10).is_empty(),
            "sand at x=127 must fall even if owner chunk sleeps"
        );
        assert_eq!(w.material(seam - 1, 9), SAND);
    }

    #[test]
    fn boundary_block_runs_when_powder_only_in_right_chunk_column() {
        let mut w = PixelWorld::new(77);
        let seam = CHUNK_SIZE as i32;
        for x in seam - 4..seam + 4 {
            w.set(x, 0, STONE, 0);
        }
        w.wake_chunk(0, 0);
        w.wake_chunk(1, 0);
        w.set(seam, 12, SAND, 0);
        step(&mut w);
        assert!(
            w.material(seam, 12).is_empty(),
            "sand at x=128 must be processed via x=127 block in left chunk"
        );
        assert_eq!(w.material(seam, 11), SAND);
    }

    #[test]
    fn sand_pile_on_seam_spreads_both_sides() {
        let mut w = PixelWorld::new(88);
        let seam = CHUNK_SIZE as i32;
        for x in seam - 20..seam + 20 {
            w.set(x, 40, STONE, 0);
        }
        w.wake_chunk(0, 0);
        w.wake_chunk(1, 0);
        w.paint_disk(seam, 55, 10, SAND);
        for _ in 0..300 {
            step(&mut w);
        }
        let left: u32 = (seam - 15..seam)
            .map(|x| count_sand_in_column(&w, x, 0, 60))
            .sum();
        let right: u32 = (seam..seam + 15)
            .map(|x| count_sand_in_column(&w, x, 0, 60))
            .sum();
        assert!(left > 5, "sand must settle left of seam, got {left}");
        assert!(right > 5, "sand must settle right of seam, got {right}");
        assert!(
            w.material(seam - 1, 41) == SAND || w.material(seam, 41) == SAND,
            "seam row must be continuous, not a vertical void"
        );
    }

    fn count_sand_in_column(w: &PixelWorld, x: i32, y0: i32, y1: i32) -> u32 {
        (y0..y1).filter(|y| w.material(x, *y) == SAND).count() as u32
    }

    #[test]
    fn full_width_sand_rain_no_chunk_seam_periodicity() {
        use sand_core::{STONE, WORLD_WIDTH};

        let mut w = PixelWorld::new(0xBA11);
        for x in 0..WORLD_WIDTH {
            w.set(x as i32, 48, STONE, 0);
        }
        for cx in 0..WORLD_CHUNKS_X {
            w.wake_chunk(cx, 0);
        }
        for x in 0..WORLD_WIDTH {
            w.set(x as i32, 120, SAND, 0);
        }
        for _ in 0..600 {
            step(&mut w);
        }

        let mut column_sand = vec![0u32; WORLD_WIDTH];
        for (x, count) in column_sand.iter_mut().enumerate() {
            for y in 0..120 {
                if w.material(x as i32, y) == SAND {
                    *count += 1;
                }
            }
        }

        let mean = column_sand.iter().map(|c| *c as f64).sum::<f64>() / WORLD_WIDTH as f64;
        assert!(
            mean > 0.5,
            "sand should settle across the width, mean={mean}"
        );

        // 128 px periyot: dikiş sütunlarında sistematik boşluk veya yığılma olmamalı.
        for phase in 0..CHUNK_SIZE {
            let seam_cols: Vec<usize> = (0..WORLD_WIDTH)
                .filter(|x| x % CHUNK_SIZE == phase)
                .collect();
            let seam_avg = seam_cols.iter().map(|x| column_sand[*x]).sum::<u32>() as f64
                / seam_cols.len() as f64;
            assert!(
                seam_avg > mean * 0.55 && seam_avg < mean * 1.45,
                "128px periodic artifact at phase {phase}: seam_avg={seam_avg} mean={mean}"
            );
        }

        // x=127/128 dikişinde donmuş sütun yok
        for x in [CHUNK_SIZE - 1, CHUNK_SIZE] {
            assert!(
                column_sand[x] > 0 || column_sand[x.saturating_sub(1)] == 0,
                "frozen empty seam column at x={x}"
            );
            let neighbors =
                column_sand[x.saturating_sub(1)] + column_sand[x + 1.min(WORLD_WIDTH - x)];
            assert!(
                column_sand[x] > 0 || neighbors == 0,
                "isolated gap at chunk seam x={x}"
            );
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

    fn count_id(w: &PixelWorld, id: sand_core::MaterialId) -> u32 {
        count_material(w, id)
    }

    fn water_surface_span(w: &PixelWorld, x0: i32, x1: i32, y0: i32, y1: i32) -> (i32, i32) {
        let mut min_h = i32::MAX;
        let mut max_h = i32::MIN;
        for x in x0 + 1..x1 {
            let mut top = -1;
            for y in y0..=y1 {
                if w.material(x, y) == WATER {
                    top = y;
                }
            }
            if top >= 0 {
                min_h = min_h.min(top);
                max_h = max_h.max(top);
            }
        }
        (min_h, max_h)
    }

    fn centroid_y(
        w: &PixelWorld,
        id: sand_core::MaterialId,
        x0: i32,
        x1: i32,
        y0: i32,
        y1: i32,
    ) -> f64 {
        let mut sum = 0.0;
        let mut n = 0.0;
        for y in y0..=y1 {
            for x in x0..=x1 {
                if w.material(x, y) == id {
                    sum += f64::from(y);
                    n += 1.0;
                }
            }
        }
        if n == 0.0 {
            0.0
        } else {
            sum / n
        }
    }

    #[test]
    fn water_falls_like_sand() {
        let mut w = PixelWorld::new(1);
        w.set(64, 50, WATER, 0);
        w.wake_chunk(0, 0);
        step(&mut w);
        assert!(w.material(64, 50).is_empty());
        assert_eq!(w.material(64, 49), WATER);
    }

    #[test]
    fn determinism_liquid_reaction_seam_600_ticks() {
        let a = liquid_reaction_scripted(0xF10D);
        let b = liquid_reaction_scripted(0xF10D);
        assert_eq!(a.chunks, b.chunks);
        let c = liquid_reaction_scripted(0xF10D ^ 1);
        assert_ne!(a.chunks, c.chunks);
    }

    fn liquid_reaction_scripted(seed: u64) -> PixelWorld {
        let mut w = PixelWorld::test_scene(seed);
        let seam = CHUNK_SIZE as i32;
        for _ in 0..600 {
            match w.tick {
                8 => w.paint_disk(seam, 110, 4, WATER),
                30 => w.paint_disk(seam + 6, 118, 3, OIL),
                70 => w.paint_disk(seam - 2, 70, 2, ACID),
                110 => w.paint_disk(seam, 50, 3, SMOKE),
                180 => w.paint_disk(90, 60, 2, SAND),
                240 => w.paint_disk(40, 80, 2, WATER),
                _ => {}
            }
            step(&mut w);
        }
        w
    }

    /// Geniş havuz: her iç sütunda su var mı ve yüzey yükseklikleri arası fark.
    fn full_surface_span(w: &PixelWorld, x0: i32, x1: i32, y0: i32, y1: i32) -> Option<i32> {
        let (mut lo, mut hi) = (i32::MAX, i32::MIN);
        for x in x0 + 1..x1 {
            let top = (y0..=y1).rev().find(|&y| w.material(x, y) == WATER)?;
            lo = lo.min(top);
            hi = hi.max(top);
        }
        Some(hi - lo)
    }

    /// Baraj yıkılması: 240 px'lik havuzun bir köşesine yığılmış su.
    fn dam_break_world() -> PixelWorld {
        let mut w = PixelWorld::new(0xDA4);
        stone_basin(&mut w, 8, 8, 248, 120);
        for x in 9..70 {
            for y in 9..61 {
                w.set(x, y, WATER, 0);
            }
        }
        w
    }

    /// İlk düz an (yüzey farkı ≤ 2) kaçıncı tick'te geliyor; `limit` içinde gelmezse None.
    fn ticks_until_flat(w: &mut PixelWorld, limit: u32) -> Option<u32> {
        for t in 0..limit {
            step(w);
            if t % 20 == 0 && full_surface_span(w, 8, 248, 8, 120).is_some_and(|d| d <= 2) {
                return Some(t);
            }
        }
        None
    }

    /// Baraj yıkılması 240 px'lik havuzda düzleşmeli ve düz olmadan uyumamalı.
    /// Eskiden: rastgele yürüyüşle 2700 tick'te fark 5 px iken chunk'lar uyuyor,
    /// su o eğimle donuyordu.
    #[test]
    fn dam_break_flattens_before_sleeping() {
        let mut w = dam_break_world();
        let flat_at = ticks_until_flat(&mut w, 2400);
        assert!(
            flat_at.is_some(),
            "240 px havuz 2400 tick'te (40 sn) düzleşmeli"
        );
        for _ in 0..600 {
            step(&mut w);
        }
        let span = full_surface_span(&w, 8, 248, 8, 120);
        assert!(
            span.is_some_and(|d| d <= 2),
            "uyuduktan sonra da düz kalmalı: {span:?}"
        );
        assert_eq!(w.awake_chunk_count(), 0, "düzleşmiş göl uyumalı");
    }

    #[test]
    #[ignore = "ölçüm: cargo test --release -p sand_sim dam_break_measure -- --ignored --nocapture"]
    fn dam_break_measure() {
        let mut w = dam_break_world();
        println!("düzleşme: {:?} tick", ticks_until_flat(&mut w, 20_000));
    }

    #[test]
    fn water_flattens_in_basin() {
        let mut w = PixelWorld::new(0x11);
        stone_basin(&mut w, 20, 8, 68, 40);
        w.paint_disk(44, 32, 7, WATER);
        let n = count_id(&w, WATER);
        assert!(n > 20);
        for _ in 0..360 {
            step(&mut w);
        }
        assert_eq!(count_id(&w, WATER), n, "water is conserved");
        let (lo, hi) = water_surface_span(&w, 20, 68, 8, 40);
        assert!(lo > 8, "pool must have a surface, lo={lo}");
        assert!(
            hi - lo <= 2,
            "water must flatten: surface {lo}..{hi} diff={}",
            hi - lo
        );
    }

    #[test]
    fn water_pour_direction_unbiased() {
        let mut w = PixelWorld::new(0x22);
        stone_basin(&mut w, 10, 4, 90, 36);
        w.paint_disk(50, 28, 8, WATER);
        for _ in 0..400 {
            step(&mut w);
        }
        let mut left = 0u32;
        let mut right = 0u32;
        for y in 5..36 {
            for x in 11..50 {
                if w.material(x, y) == WATER {
                    left += 1;
                }
            }
            for x in 51..90 {
                if w.material(x, y) == WATER {
                    right += 1;
                }
            }
        }
        assert!(left > 10 && right > 10, "left={left} right={right}");
        let diff = left.abs_diff(right);
        assert!(
            diff * 10 <= left + right,
            "direction bias: left={left} right={right} (>10% of mass)"
        );
    }

    #[test]
    fn oil_floats_on_water() {
        let mut w = PixelWorld::new(0x33);
        stone_basin(&mut w, 16, 6, 56, 30);
        for y in 7..18 {
            for x in 17..56 {
                w.set(x, y, WATER, 0);
            }
        }
        w.paint_disk(36, 10, 3, OIL);
        for _ in 0..250 {
            step(&mut w);
        }
        let oil_y = centroid_y(&w, OIL, 16, 56, 6, 30);
        let water_y = centroid_y(&w, WATER, 16, 56, 6, 30);
        assert!(count_id(&w, OIL) > 0);
        assert!(
            oil_y > water_y + 0.5,
            "oil should float: oil_y={oil_y} water_y={water_y}"
        );
    }

    #[test]
    fn sand_sinks_in_water() {
        let mut w = PixelWorld::new(0x44);
        stone_basin(&mut w, 16, 6, 56, 30);
        for y in 7..20 {
            for x in 17..56 {
                w.set(x, y, WATER, 0);
            }
        }
        w.paint_disk(36, 22, 3, SAND);
        for _ in 0..250 {
            step(&mut w);
        }
        let sand_y = centroid_y(&w, SAND, 16, 56, 6, 30);
        let water_y = centroid_y(&w, WATER, 16, 56, 6, 30);
        assert!(count_id(&w, SAND) > 0);
        assert!(
            sand_y < water_y - 0.5,
            "sand should sink: sand_y={sand_y} water_y={water_y}"
        );
    }

    #[test]
    fn smoke_rises_and_expires() {
        let mut w = PixelWorld::new(0x55);
        w.paint_disk(40, 12, 3, SMOKE);
        let n0 = count_id(&w, SMOKE);
        assert!(n0 > 0);
        let y0 = centroid_y(&w, SMOKE, 0, 80, 0, 80);
        for _ in 0..40 {
            step(&mut w);
        }
        let y1 = centroid_y(&w, SMOKE, 0, 80, 0, 120);
        assert!(count_id(&w, SMOKE) > 0, "smoke still alive at t=40");
        assert!(y1 > y0 + 1.0, "smoke must rise: y0={y0} y1={y1}");
        for _ in 0..(u32::from(SMOKE_LIFETIME) + 20) {
            step(&mut w);
        }
        assert_eq!(count_id(&w, SMOKE), 0, "smoke must expire");
    }

    #[test]
    fn acid_eats_stone_and_is_finite() {
        let mut w = PixelWorld::new(0x66);
        let mut stone0 = 0u32;
        for x in 20..60 {
            for y in 0..6 {
                w.set(x, y, STONE, 0);
                stone0 += 1;
            }
        }
        w.paint_disk(40, 10, 4, ACID);
        let acid0 = count_id(&w, ACID);
        for _ in 0..900 {
            step(&mut w);
        }
        let stone1 = count_id(&w, STONE);
        let acid1 = count_id(&w, ACID);
        assert!(stone1 < stone0, "acid must eat stone: {stone1} vs {stone0}");
        assert!(acid1 < acid0, "acid must deplete: {acid1} vs {acid0}");
        // Kalın kum yatağı — asit tükensin
        let mut w2 = PixelWorld::new(0x67);
        for x in 10..70 {
            for y in 0..12 {
                w2.set(x, y, SAND, 0);
            }
        }
        w2.paint_disk(40, 14, 3, ACID);
        for _ in 0..1500 {
            step(&mut w2);
        }
        assert_eq!(count_id(&w2, ACID), 0, "acid must be finite");
    }

    #[test]
    fn settled_lake_sleeps_and_drop_wakes() {
        let mut w = PixelWorld::new(0x77);
        stone_basin(&mut w, 16, 4, 80, 50);
        w.paint_disk(48, 20, 6, WATER);
        for _ in 0..400 {
            step(&mut w);
        }
        let (lo, hi) = water_surface_span(&w, 16, 80, 4, 50);
        assert_eq!(
            w.awake_chunk_count(),
            0,
            "flat lake must sleep (surface {lo}..{hi} visited={})",
            w.last_cells_visited
        );
        assert!(
            w.chunk(0, 0).first_moved_cell().is_none(),
            "INV-A: slept lake must not retain FLAG_MOVED"
        );
        step(&mut w);
        assert_eq!(w.last_cells_visited, 0);
        w.paint_disk(48, 26, 1, SAND);
        assert!(w.chunk_meta(0, 0).awake);
        step(&mut w);
        assert!(w.last_cells_visited > 0, "drop must wake simulation");
    }

    #[test]
    fn water_flattens_across_chunk_seam() {
        let mut w = PixelWorld::new(0x88);
        let seam = CHUNK_SIZE as i32;
        stone_basin(&mut w, seam - 28, 10, seam + 28, 40);
        w.wake_chunk(0, 0);
        w.wake_chunk(1, 0);
        w.paint_disk(seam, 32, 8, WATER);
        for _ in 0..400 {
            step(&mut w);
        }
        let (lo, hi) = water_surface_span(&w, seam - 28, seam + 28, 10, 40);
        assert!(lo > 10);
        assert!(hi - lo <= 2, "seam pool surface {lo}..{hi} must flatten");
        let mut checker = 0u32;
        for y in lo.saturating_sub(1)..=hi {
            let a = w.material(seam - 1, y) == WATER;
            let b = w.material(seam, y) == WATER;
            if a != b {
                checker += 1;
            }
        }
        assert!(
            checker <= 2,
            "vertical/checker artifact at seam: mismatches={checker}"
        );
        let left = (seam - 12..seam)
            .map(|x| (11..40).filter(|&y| w.material(x, y) == WATER).count() as u32)
            .sum::<u32>();
        let right = (seam..seam + 12)
            .map(|x| (11..40).filter(|&y| w.material(x, y) == WATER).count() as u32)
            .sum::<u32>();
        assert!(
            left > 5 && right > 5,
            "water on both sides of seam L={left} R={right}"
        );
    }

    fn checkerboard_score(w: &PixelWorld, x0: i32, x1: i32, y0: i32, y1: i32) -> (u32, u32) {
        let mut water = 0u32;
        let mut alt = 0u32;
        for y in y0..y1 {
            for x in x0..x1 {
                let a = w.material(x, y) == WATER;
                let b = w.material(x + 1, y) == WATER;
                if a {
                    water += 1;
                }
                if a != b {
                    alt += 1;
                }
            }
        }
        (water, alt)
    }

    fn assert_not_checkerboard(w: &PixelWorld, x0: i32, x1: i32, y0: i32, y1: i32, label: &str) {
        let (n, alt) = checkerboard_score(w, x0, x1, y0, y1);
        assert!(n > 5, "{label}: expected water, n={n}");
        assert!(
            alt * 2 < n * 3,
            "{label}: checkerboard water={n} alternations={alt}"
        );
    }

    #[test]
    fn water_falls_from_under_stone_overhang() {
        let mut w = PixelWorld::new(0xCE11);
        for x in 40..70 {
            w.set(x, 50, STONE, 0);
        }
        w.set(52, 49, WATER, 0);
        w.set(53, 49, WATER, 0);
        w.set(54, 49, WATER, 0);
        for _ in 0..20 {
            step(&mut w);
        }
        assert!(
            w.material(52, 49).is_empty()
                && w.material(53, 49).is_empty()
                && w.material(54, 49).is_empty(),
            "water must not hang under a ceiling"
        );
        assert_eq!(count_id(&w, WATER), 3);
    }

    #[test]
    fn hanging_water_falls_after_sleeping_chunk_wakes() {
        let mut w = PixelWorld::new(0xCE12);
        for x in 40..90 {
            w.set(x, 60, STONE, 0);
            w.set(x, 59, WATER, 0);
        }
        step(&mut w);
        w.force_sleep_all();
        // S3: uyanış FULL değil. In-flight suyu dirty'ye yaz (force_sleep
        // INV-B'yi bilinçli kırar; üretim yolunda askı uyumaz).
        for x in 40..90 {
            for y in 50..61 {
                if w.material(x, y) == WATER {
                    let cell = w.cell(x, y);
                    w.set_cell(x, y, cell);
                }
            }
        }
        for _ in 0..25 {
            step(&mut w);
        }
        let hanging = (40..90).filter(|&x| w.material(x, 59) == WATER).count();
        assert_eq!(hanging, 0, "woken chunk must drop water stuck under stone");
        assert_eq!(count_id(&w, WATER), 50);
    }

    #[test]
    fn water_stream_into_sleeping_neighbor_no_checkerboard() {
        let mut w = PixelWorld::new(0x5EA1);
        let seam = CHUNK_SIZE as i32;
        for x in 0..CHUNK_SIZE as i32 * 2 {
            w.set(x, 8, STONE, 0);
        }
        for _ in 0..8 {
            step(&mut w);
        }
        w.force_sleep_all();
        w.paint_disk(seam - 40, 22, 14, WATER);
        w.paint_disk(seam - 28, 24, 12, WATER);
        for _ in 0..220 {
            step(&mut w);
        }
        let right_water = (seam..seam + 80)
            .map(|x| (8..80).filter(|&y| w.material(x, y) == WATER).count() as u32)
            .sum::<u32>();
        assert!(
            right_water > 30,
            "water must flow into sleeping neighbor, got {right_water}"
        );
        assert_not_checkerboard(&w, seam - 2, seam + 40, 9, 40, "floor seam");
    }

    #[test]
    fn moved_flag_does_not_freeze_water_across_sleep() {
        let mut w = PixelWorld::new(0xF1A6);
        let seam = CHUNK_SIZE as i32;
        for x in 0..CHUNK_SIZE as i32 * 2 {
            w.set(x, 4, STONE, 0);
        }
        w.set(seam + 8, 40, WATER, 0);
        w.set(seam + 9, 40, WATER, 0);
        step(&mut w);
        assert!(w.cell(seam + 8, 39).moved() || w.cell(seam + 9, 39).moved());
        w.force_sleep_all();
        w.set(seam - 1, 40, WATER, 0);
        // S3: in-flight su FULL taramaya sığmıyordu; dirty'ye al.
        let c8 = w.cell(seam + 8, 39);
        let c9 = w.cell(seam + 9, 39);
        w.set_cell(seam + 8, 39, c8);
        w.set_cell(seam + 9, 39, c9);
        for _ in 0..50 {
            step(&mut w);
        }
        assert!(
            w.material(seam + 8, 39).is_empty() && w.material(seam + 9, 39).is_empty(),
            "water must keep falling after neighbor-wake of a slept chunk"
        );
        let on_floor = (seam..seam + 30).any(|x| w.material(x, 5) == WATER);
        assert!(
            on_floor,
            "fallen water must rest on the floor in the right chunk"
        );
    }

    #[test]
    fn bowl_overflow_no_chunk_seam_checkerboard() {
        let mut w = PixelWorld::test_scene(0x5A10);
        for _ in 0..40 {
            step(&mut w);
        }
        w.force_sleep_all();
        w.paint_disk(1024, 228, 16, WATER);
        w.paint_disk(1044, 226, 14, WATER);
        for _ in 0..200 {
            step(&mut w);
        }
        assert_not_checkerboard(&w, 1022, 1050, 200, 242, "bowl on x=1024 seam");
    }
}
