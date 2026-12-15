//! Margolus 2×2 fizik + reaksiyon + gaz yaşlanması.

use std::collections::HashSet;

use sand_core::{
    is_reactant, lookup_reaction, positional_rand, reaction_spent, Cell, PixelWorld,
    BORDER_WAKE_PX, CHUNK_SIZE, MATERIALS, WORLD_CHUNKS_X, WORLD_CHUNKS_Y,
};

/// 2×2 çıktısı; yazma dalgası bitmeden canlı ızgaraya girmez.
///
/// KARAR S2-snapshot: compute `&PixelWorld` (halo = faz başı), yazma ayrı.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BlockDelta {
    pub x: i32,
    pub y: i32,
    pub a: Cell,
    pub b: Cell,
    pub c: Cell,
    pub d: Cell,
    pub progress: bool,
}

pub(crate) fn apply_block_delta(world: &mut PixelWorld, delta: BlockDelta) {
    let write = |world: &mut PixelWorld, wx: i32, wy: i32, new: Cell| {
        let old = world.cell(wx, wy);
        if new != old {
            if delta.progress {
                world.set_cell(wx, wy, new);
            } else {
                world.set_cell_no_progress(wx, wy, new);
            }
        }
    };
    write(world, delta.x, delta.y + 1, delta.a);
    write(world, delta.x + 1, delta.y + 1, delta.b);
    write(world, delta.x, delta.y, delta.c);
    write(world, delta.x + 1, delta.y, delta.d);
}

/// 2×2 (Y-yukarı), dünya koordinatında:
/// ```text
/// A (x, y+1)   B (x+1, y+1)
/// C (x, y)     D (x+1, y)
/// ```
///
/// KARAR S2: yazmaz; halo peek canlı post-write görmez (çağıran tüm
/// compute bitmeden `apply_block_delta` çağırmaz).
pub(crate) fn update_block(
    world: &PixelWorld,
    x: i32,
    y: i32,
    seed: u64,
    tick: u32,
) -> Option<BlockDelta> {
    let a = world.cell(x, y + 1);
    let b = world.cell(x + 1, y + 1);
    let c = world.cell(x, y);
    let d = world.cell(x + 1, y);

    if !MATERIALS.needs_sim(a.material)
        && !MATERIALS.needs_sim(b.material)
        && !MATERIALS.needs_sim(c.material)
        && !MATERIALS.needs_sim(d.material)
    {
        return None;
    }

    let mut out_a = a;
    let mut out_b = b;
    let mut out_c = c;
    let mut out_d = d;

    let mut a_done = a.moved();
    let mut b_done = b.moved();
    let mut c_done = c.moved();
    let mut d_done = d.moved();

    // --- 1. Düşme (toz + sıvı) boşluğa ---
    if !a_done && !c_done && MATERIALS.falls_down(a.material) && c.material.is_empty() {
        out_c = a.with_moved();
        out_a = Cell::EMPTY;
        a_done = true;
        c_done = true;
    }
    if !b_done && !d_done && MATERIALS.falls_down(b.material) && d.material.is_empty() {
        out_d = b.with_moved();
        out_b = Cell::EMPTY;
        b_done = true;
        d_done = true;
    }

    // --- 2. Yoğunluk SWAP (ağır üstte, hafif altta; katı yerinden oynamaz) ---
    // KARAR: sıkı `>` (eşit yoğunluk karışmaz). Olasılık yok — 1 hücre/tick zaten yumuşak.
    try_density_swap(&mut out_a, &mut out_c, &mut a_done, &mut c_done, a, c);
    try_density_swap(&mut out_b, &mut out_d, &mut b_done, &mut d_done, b, d);

    // KARAR S3-early: dört hücre de bu fazda işini bitirdiyse (düşme/swap)
    // çapraz/sıvı/gaz yok. Yarım-chunk kum yağmuru arayüzü.
    if a_done && b_done && c_done && d_done {
        return Some(BlockDelta {
            x,
            y,
            a: out_a,
            b: out_b,
            c: out_c,
            d: out_d,
            progress: true,
        });
    }

    let any_liquid = MATERIALS.is_liquid(out_a.material)
        || MATERIALS.is_liquid(out_b.material)
        || MATERIALS.is_liquid(out_c.material)
        || MATERIALS.is_liquid(out_d.material);
    let any_gas = MATERIALS.is_gas(out_a.material)
        || MATERIALS.is_gas(out_b.material)
        || MATERIALS.is_gas(out_c.material)
        || MATERIALS.is_gas(out_d.material);
    let any_fall = MATERIALS.falls_down(out_a.material)
        || MATERIALS.falls_down(out_b.material)
        || MATERIALS.falls_down(out_c.material)
        || MATERIALS.falls_down(out_d.material);

    // --- 3. Çapraz düşme (kum kuralı; sıvı da kullanır) ---
    // KARAR (kum kuralının blok-CA çevirisi, Dilim 2'den):
    // 1. Düşme her zaman çaprazdan önce; aynı blokta A ve B birlikte düşebilir.
    // 2. Taş (Solid) asla yazılmaz / yer değiştirmez.
    // 3. Çapraz: A→D (sağ-aşağı), B→C (sol-aşağı). Karşı çapraz blok dışında —
    //    simetri için o hücreyi okuruz (yazmayız). İki çapraz da boşsa konumsal
    //    RNG yön seçer.
    // KARAR S2-snapshot: karşı hücre faz başı doluluğu (önceki faz); aynı
    // fazdaki kardeş yazısı görünmez.
    if any_fall {
        if !a_done
            && MATERIALS.falls_down(out_a.material)
            && !c.material.is_empty()
            && d.material.is_empty()
            && out_d.material.is_empty()
            && !d_done
            && should_take_diagonal(world, x, y, true, seed, tick, out_a)
        {
            out_d = flowed(out_a.with_moved(), true);
            out_a = Cell::EMPTY;
            a_done = true;
            d_done = true;
        }
        if !b_done
            && MATERIALS.falls_down(out_b.material)
            && !d.material.is_empty()
            && c.material.is_empty()
            && out_c.material.is_empty()
            && !c_done
            && should_take_diagonal(world, x + 1, y, false, seed, tick, out_b)
        {
            out_c = flowed(out_b.with_moved(), false);
            out_b = Cell::EMPTY;
            b_done = true;
            c_done = true;
        }
    }

    // --- 4. Yatay dispersion (sıvı) ---
    // KARAR (dispersion): Margolus'ta çok-hücreli sıçrama yok. Yatay 1 hücre
    // swap (A↔B / C↔D), fazlar ox=0/1 ile tüm komşu çiftlerini kapsar.
    // Önce düşme+çapraz; yan kayma yalnız destekli ve çapraz hedef doluyken.
    // Water dispersion=255 → geçerli hamle her zaman alınır (kule düzleşir;
    // başarısız RNG uyutmaz çünkü başarısız deneme yok). Oil daha düşük.
    // Aynı materyal↔aynı yatay swap yok (yazma yok → göl uyur).
    // KARAR S1: yalnız yatay sıvı yazımı idle sayacını sıfırlamaz (set_cell_no_progress).
    let before_liquid_h = (out_a, out_b, out_c, out_d);
    if any_liquid {
        try_liquid_horizontal_top(
            world,
            x,
            y,
            seed,
            tick,
            &mut out_a,
            &mut out_b,
            &mut a_done,
            &mut b_done,
            c,
            d,
        );
        try_liquid_horizontal_bottom(
            world,
            x,
            y,
            seed,
            tick,
            &mut out_c,
            &mut out_d,
            &mut c_done,
            &mut d_done,
        );
    }
    let after_liquid_h = (out_a, out_b, out_c, out_d);

    // --- 5. Gaz: ters yerçekimi, çapraz-yukarı, tavanda yanal ---
    if any_gas {
        try_gas_rise(
            &mut out_a,
            &mut out_c,
            &mut a_done,
            &mut c_done,
            a,
            c,
            (seed, x, y, tick),
        );
        try_gas_rise(
            &mut out_b,
            &mut out_d,
            &mut b_done,
            &mut d_done,
            b,
            d,
            (seed, x + 1, y, tick),
        );
        // Çapraz yukarı: C→B, D→A
        if !c_done
            && MATERIALS.is_gas(out_c.material)
            && !a.material.is_empty()
            && b.material.is_empty()
            && out_b.material.is_empty()
            && !b_done
            && should_take_diagonal_up(world, x, y + 1, true, seed, tick)
            && rises(out_c, seed, x, y, tick)
        {
            out_b = out_c.with_moved();
            out_c = Cell::EMPTY;
            c_done = true;
        }
        if !d_done
            && MATERIALS.is_gas(out_d.material)
            && !b.material.is_empty()
            && a.material.is_empty()
            && out_a.material.is_empty()
            && !a_done
            && should_take_diagonal_up(world, x + 1, y + 1, false, seed, tick)
            && rises(out_d, seed, x + 1, y, tick)
        {
            out_a = out_d.with_moved();
            out_d = Cell::EMPTY;
            d_done = true;
        }
        try_gas_ceiling_horizontal(
            world,
            x,
            y,
            seed,
            tick,
            &mut out_c,
            &mut out_d,
            &mut c_done,
            &mut d_done,
            a,
            b,
        );
    }

    let after_gas = (out_a, out_b, out_c, out_d);
    let progressed = before_liquid_h != (a, b, c, d) || after_gas != after_liquid_h;
    if out_a == a && out_b == b && out_c == c && out_d == d {
        return None;
    }
    Some(BlockDelta {
        x,
        y,
        a: out_a,
        b: out_b,
        c: out_c,
        d: out_d,
        progress: progressed,
    })
}

/// Sıvı akış alt-adımı: yalnız yatay sıvı kayması, ana 4 fazdan sonra.
///
/// KARAR (sıvı alt-adımları, anayasa §4.6): Margolus'ta sıvı tick başına
/// 1 px yana kayıyordu; taşıma yalnız yüzey filminden aktığı için baraj
/// yıkılması gibi akışlar çok yavaştı (240 px havuz ~50 sn). Çok hücreli
/// sıçrama yerine, aynı faz düzeniyle (donmuş dünya → delta → (y,x) sıralı
/// yazım) yalnız-sıvı ek turlar: sıvı tick başına `1 + LIQUID_FLOW_PASSES` px
/// yayılır (Noita dispersion'ının blok-CA karşılığı). `FLAG_MOVED` latch'i bu
/// turlarda yok sayılır (yalnız sıvı↔boş kayması; toz/gaz/katıya dokunulmaz).
/// Yazımlar ilerlemesiz: düz göl yine uyur. 1≡N korunur (aynı birleştirme).
pub(crate) fn update_block_liquid_flow(
    world: &PixelWorld,
    x: i32,
    y: i32,
    seed: u64,
    tick: u32,
    pass: u32,
) -> Option<BlockDelta> {
    let a = world.cell(x, y + 1);
    let b = world.cell(x + 1, y + 1);
    let c = world.cell(x, y);
    let d = world.cell(x + 1, y);
    if !(MATERIALS.is_liquid(a.material)
        || MATERIALS.is_liquid(b.material)
        || MATERIALS.is_liquid(c.material)
        || MATERIALS.is_liquid(d.material))
    {
        return None;
    }
    // Her tur kendi zarını atar (aynı tick içinde aynı kararın tekrarı olmasın).
    let salt = tick.wrapping_add(0x9E37_79B9u32.wrapping_mul(pass + 1));
    let (mut out_a, mut out_b, mut out_c, mut out_d) = (a, b, c, d);
    let (mut a_done, mut b_done, mut c_done, mut d_done) = (false, false, false, false);
    try_liquid_horizontal_top(
        world,
        x,
        y,
        seed,
        salt,
        &mut out_a,
        &mut out_b,
        &mut a_done,
        &mut b_done,
        c,
        d,
    );
    try_liquid_horizontal_bottom(
        world,
        x,
        y,
        seed,
        salt,
        &mut out_c,
        &mut out_d,
        &mut c_done,
        &mut d_done,
    );
    if out_a == a && out_b == b && out_c == c && out_d == d {
        return None;
    }
    Some(BlockDelta {
        x,
        y,
        a: out_a,
        b: out_b,
        c: out_c,
        d: out_d,
        progress: false,
    })
}

fn try_density_swap(
    out_top: &mut Cell,
    out_bot: &mut Cell,
    top_done: &mut bool,
    bot_done: &mut bool,
    top: Cell,
    bot: Cell,
) {
    if *top_done || *bot_done {
        return;
    }
    if !MATERIALS.is_displaceable(top.material) || !MATERIALS.is_displaceable(bot.material) {
        return;
    }
    if MATERIALS.density(top.material) <= MATERIALS.density(bot.material) {
        return;
    }
    *out_bot = top.with_moved();
    *out_top = bot.with_moved();
    *top_done = true;
    *bot_done = true;
}

/// Gaz bu tick yükselmeye istekli mi. 255 = her tick (zar yok; duman/buhar
/// eskisiyle bit-bit aynı). Ateş düşük: yanan şeyin üstünde oyalanır.
fn rises(cell: Cell, seed: u64, x: i32, y: i32, tick: u32) -> bool {
    let rise = MATERIALS.rise(cell.material);
    rise == 255 || ((positional_rand(seed, x, y, tick.wrapping_add(0x0F1E)) >> 8) as u8) < rise
}

#[allow(clippy::too_many_arguments)]
fn try_gas_rise(
    out_top: &mut Cell,
    out_bot: &mut Cell,
    top_done: &mut bool,
    bot_done: &mut bool,
    top: Cell,
    bot: Cell,
    (seed, x, y, tick): (u64, i32, i32, u32),
) {
    if *top_done || *bot_done {
        return;
    }
    if !MATERIALS.is_gas(bot.material) || !top.material.is_empty() {
        return;
    }
    if !rises(bot, seed, x, y, tick) {
        return;
    }
    *out_top = bot.with_moved();
    *out_bot = Cell::EMPTY;
    *top_done = true;
    *bot_done = true;
}

#[allow(clippy::too_many_arguments)]
fn try_liquid_horizontal_top(
    world: &PixelWorld,
    x: i32,
    y: i32,
    seed: u64,
    tick: u32,
    out_a: &mut Cell,
    out_b: &mut Cell,
    a_done: &mut bool,
    b_done: &mut bool,
    c: Cell,
    d: Cell,
) {
    let supported_a = !c.material.is_empty();
    let supported_b = !d.material.is_empty();
    let diag_blocked_a = !d.material.is_empty();
    let diag_blocked_b = !c.material.is_empty();

    if !*a_done
        && !*b_done
        && MATERIALS.is_liquid(out_a.material)
        && out_b.material.is_empty()
        && supported_a
        && diag_blocked_a
        && dispersion_hits(seed, x, y + 1, tick, MATERIALS.dispersion(out_a.material))
        && should_take_horizontal(world, x, y + 1, true, seed, tick, *out_a)
    {
        *out_b = flowed_h(out_a.with_moved(), true, seed, x + 1, y + 1, tick);
        *out_a = Cell::EMPTY;
        *a_done = true;
        *b_done = true;
        return;
    }
    if !*b_done
        && !*a_done
        && MATERIALS.is_liquid(out_b.material)
        && out_a.material.is_empty()
        && supported_b
        && diag_blocked_b
        && dispersion_hits(
            seed,
            x + 1,
            y + 1,
            tick,
            MATERIALS.dispersion(out_b.material),
        )
        && should_take_horizontal(world, x + 1, y + 1, false, seed, tick, *out_b)
    {
        *out_a = flowed_h(out_b.with_moved(), false, seed, x, y + 1, tick);
        *out_b = Cell::EMPTY;
        *a_done = true;
        *b_done = true;
    }
}

#[allow(clippy::too_many_arguments)]
fn try_liquid_horizontal_bottom(
    world: &PixelWorld,
    x: i32,
    y: i32,
    seed: u64,
    tick: u32,
    out_c: &mut Cell,
    out_d: &mut Cell,
    c_done: &mut bool,
    d_done: &mut bool,
) {
    let below_c_full = occupied_below(world, x, y);
    let below_d_full = occupied_below(world, x + 1, y);

    if !*c_done
        && !*d_done
        && MATERIALS.is_liquid(out_c.material)
        && out_d.material.is_empty()
        && below_c_full
        && below_d_full
        && dispersion_hits(seed, x, y, tick, MATERIALS.dispersion(out_c.material))
        && should_take_horizontal(world, x, y, true, seed, tick, *out_c)
    {
        *out_d = flowed_h(out_c.with_moved(), true, seed, x + 1, y, tick);
        *out_c = Cell::EMPTY;
        *c_done = true;
        *d_done = true;
        return;
    }
    if !*d_done
        && !*c_done
        && MATERIALS.is_liquid(out_d.material)
        && out_c.material.is_empty()
        && below_d_full
        && below_c_full
        && dispersion_hits(seed, x + 1, y, tick, MATERIALS.dispersion(out_d.material))
        && should_take_horizontal(world, x + 1, y, false, seed, tick, *out_d)
    {
        *out_c = flowed_h(out_d.with_moved(), false, seed, x, y, tick);
        *out_d = Cell::EMPTY;
        *c_done = true;
        *d_done = true;
    }
}

#[allow(clippy::too_many_arguments)]
fn try_gas_ceiling_horizontal(
    world: &PixelWorld,
    x: i32,
    y: i32,
    seed: u64,
    tick: u32,
    out_c: &mut Cell,
    out_d: &mut Cell,
    c_done: &mut bool,
    d_done: &mut bool,
    a: Cell,
    b: Cell,
) {
    let blocked_up_c = !a.material.is_empty();
    let blocked_up_d = !b.material.is_empty();
    if !*c_done
        && !*d_done
        && MATERIALS.is_gas(out_c.material)
        && out_d.material.is_empty()
        && blocked_up_c
        && blocked_up_d
        && dispersion_hits(seed, x, y, tick, MATERIALS.dispersion(out_c.material))
        && should_take_horizontal(world, x, y, true, seed, tick, *out_c)
    {
        *out_d = out_c.with_moved();
        *out_c = Cell::EMPTY;
        *c_done = true;
        *d_done = true;
        return;
    }
    if !*d_done
        && !*c_done
        && MATERIALS.is_gas(out_d.material)
        && out_c.material.is_empty()
        && blocked_up_d
        && blocked_up_c
        && dispersion_hits(seed, x + 1, y, tick, MATERIALS.dispersion(out_d.material))
        && should_take_horizontal(world, x + 1, y, false, seed, tick, *out_d)
    {
        *out_c = out_d.with_moved();
        *out_d = Cell::EMPTY;
        *c_done = true;
        *d_done = true;
    }
}

fn occupied_below(world: &PixelWorld, wx: i32, wy: i32) -> bool {
    !world.material(wx, wy - 1).is_empty()
}

/// KARAR: dispersion zarı konumsal; 255 her zaman. Başarısız zar yazmaz
/// (settled göl uyur). Water=255 olduğu için kule RNG yüzünden uyumaz.
fn dispersion_hits(seed: u64, x: i32, y: i32, tick: u32, rate: u8) -> bool {
    if rate == 0 {
        return false;
    }
    if rate == 255 {
        return true;
    }
    (positional_rand(seed, x, y, tick) >> 8) as u8 <= rate
}

/// Sıvı hareketinde akış yönünü hücreye yaz (toz/gaz yön taşımaz).
fn flowed(cell: Cell, right: bool) -> Cell {
    if MATERIALS.is_liquid(cell.material) {
        cell.with_flow_dir(right)
    } else {
        cell
    }
}

/// Yatay kaymada sürtünme: 1/`FLOW_FRICTION` olasılıkla akış yönü düşer.
///
/// KARAR (sıvı sürtünmesi): momentumlu yüzey hücresi düz gölde duvardan duvara
/// sonsuza dek gidip geliyordu; komşu chunk'lar dikişten birbirini uyandırıp
/// göl hiç uyumuyordu. Yönsüz ve iki yanı açık tek hücre yerinde durur
/// (`should_take_horizontal`); itilen (bir yanı dolu) hücre hep kayar.
const FLOW_FRICTION: u16 = 48;

fn flowed_h(cell: Cell, right: bool, seed: u64, x: i32, y: i32, tick: u32) -> Cell {
    if !MATERIALS.is_liquid(cell.material) {
        return cell;
    }
    let roll = positional_rand(seed, x, y, tick.wrapping_add(0x00F1_C710)) as u16;
    if roll.is_multiple_of(FLOW_FRICTION) {
        let mut c = cell;
        c.flags &= !(sand_core::FLAG_DIR_SET | sand_core::FLAG_DIR_RIGHT);
        c
    } else {
        cell.with_flow_dir(right)
    }
}

/// Çapraz düşmede iki yön de açıkken: kayıtlı yön varsa ona uy, yoksa `None` (zar).
fn momentum_choice(mover: Cell, going_right: bool) -> Option<bool> {
    if !MATERIALS.is_liquid(mover.material) {
        return None;
    }
    mover.flow_dir().map(|right| right == going_right)
}

#[allow(clippy::too_many_arguments)]
fn should_take_diagonal(
    world: &PixelWorld,
    grain_x: i32,
    bottom_y: i32,
    from_a: bool,
    seed: u64,
    tick: u32,
    mover: Cell,
) -> bool {
    let other_x = if from_a { grain_x - 1 } else { grain_x + 1 };
    let other_empty =
        PixelWorld::in_bounds(other_x, bottom_y) && world.material(other_x, bottom_y).is_empty();
    if !other_empty {
        return true;
    }
    if let Some(take) = momentum_choice(mover, from_a) {
        return take;
    }
    let prefer_right = positional_rand(seed, grain_x, bottom_y + 1, tick) & 1 == 0;
    if from_a {
        prefer_right
    } else {
        !prefer_right
    }
}

fn should_take_diagonal_up(
    world: &PixelWorld,
    grain_x: i32,
    top_y: i32,
    from_c: bool,
    seed: u64,
    tick: u32,
) -> bool {
    let other_x = if from_c { grain_x - 1 } else { grain_x + 1 };
    let other_empty =
        PixelWorld::in_bounds(other_x, top_y) && world.material(other_x, top_y).is_empty();
    if !other_empty {
        return true;
    }
    let prefer_right = positional_rand(seed, grain_x, top_y, tick) & 1 == 0;
    if from_c {
        prefer_right
    } else {
        !prefer_right
    }
}

#[allow(clippy::too_many_arguments)]
fn should_take_horizontal(
    world: &PixelWorld,
    cell_x: i32,
    cell_y: i32,
    going_right: bool,
    seed: u64,
    tick: u32,
    mover: Cell,
) -> bool {
    let other_x = if going_right { cell_x - 1 } else { cell_x + 1 };
    let other_empty =
        PixelWorld::in_bounds(other_x, cell_y) && world.material(other_x, cell_y).is_empty();
    if !other_empty {
        return true;
    }
    if MATERIALS.is_liquid(mover.material) {
        // İki yan açık: momentum varsa ona uy, yoksa itilmeyen tek hücre durur.
        return mover.flow_dir() == Some(going_right);
    }
    let prefer_right = positional_rand(seed, cell_x, cell_y, tick.wrapping_add(0x51DE)) & 1 == 0;
    if going_right {
        prefer_right
    } else {
        !prefer_right
    }
}

const REACT_DIRS: [(i32, i32); 4] = [(0, 1), (1, 0), (0, -1), (-1, 0)];

/// KARAR (reaksiyon): faz başına değil, tick başına bir geçiş. Asit hücreden
/// N,E,S,W — ilk isabet. Bekleyen temas (`lookup` Some) yazmasız uyanık tutar:
/// düşük asit-taş zarı 4 tick'te uyumayı engeller; su gölü RNG'si uyutmayı
/// bozmaz (su 255, başarısız yatay deneme zaten yok).
///
/// KARAR S1: uyanık chunk, uyuyan komşunun sınır asidini de tarar (dikiş kimyası
/// sahip uyuyor diye donmasın). Aynı asit iki komşudan görülürse tick'te bir kez.
///
/// KARAR S4-react: bu geçiş **seri** kalır — worker listesi `(cy,cx)` + asit
/// tarama sırası sabit. 1≡N'i bozmaz: thread sayısı yalnız Margolus compute'a
/// girer; reaksiyon faz bariyerinden sonra tek thread'de, sırası N'den bağımsız.
pub(crate) fn apply_reactions(world: &mut PixelWorld) {
    let seed = world.seed;
    let tick = world.tick;
    let mut reacted = HashSet::new();
    let workers: Vec<u16> = world.awake_chunk_indices().to_vec();
    for &idx in &workers {
        let idx = idx as usize;
        let cx = idx % WORLD_CHUNKS_X;
        let cy = idx / WORLD_CHUNKS_X;
        let meta = world.chunk_meta(cx, cy);
        if !meta.awake || !meta.dirty.valid {
            continue;
        }
        let mut reactants = Vec::new();
        // Tepkenler: asit/lav sıvı, ateş gaz — ikisi de yoksa tarama yok.
        if meta.liquid_cells > 0 || meta.gas_cells > 0 {
            let rect = meta.dirty.block_aligned_expanded();
            collect_reactants_world(world, cx, cy, rect, &mut reactants);
        }
        collect_sleeping_neighbor_border_reactants(world, cx, cy, &mut reactants);
        for (wx, wy) in reactants {
            let id = world.material(wx, wy);
            if !is_reactant(id) {
                continue;
            }
            if !reacted.insert((wx, wy)) {
                continue;
            }
            react_cell(world, wx, wy, id, seed, tick);
        }
    }
}

fn collect_reactants_world(
    world: &PixelWorld,
    cx: usize,
    cy: usize,
    rect: sand_core::DirtyRect,
    acids: &mut Vec<(i32, i32)>,
) {
    let chunk = world.chunk(cx, cy);
    let base_x = cx * CHUNK_SIZE;
    let base_y = cy * CHUNK_SIZE;
    for ly in rect.min_y as usize..=rect.max_y as usize {
        for lx in rect.min_x as usize..=rect.max_x as usize {
            if is_reactant(chunk.material(lx, ly)) {
                acids.push(((base_x + lx) as i32, (base_y + ly) as i32));
            }
        }
    }
}

fn collect_sleeping_neighbor_border_reactants(
    world: &PixelWorld,
    cx: usize,
    cy: usize,
    acids: &mut Vec<(i32, i32)>,
) {
    let last = CHUNK_SIZE - 1;
    let b = BORDER_WAKE_PX;
    let mut consider = |ncx: usize, ncy: usize, x0: usize, x1: usize, y0: usize, y1: usize| {
        if world.chunk_meta(ncx, ncy).awake {
            return;
        }
        let nm = world.chunk_meta(ncx, ncy);
        if nm.liquid_cells == 0 && nm.gas_cells == 0 {
            return;
        }
        let chunk = world.chunk(ncx, ncy);
        let base_x = ncx * CHUNK_SIZE;
        let base_y = ncy * CHUNK_SIZE;
        for ly in y0..=y1.min(last) {
            for lx in x0..=x1.min(last) {
                if is_reactant(chunk.material(lx, ly)) {
                    acids.push(((base_x + lx) as i32, (base_y + ly) as i32));
                }
            }
        }
    };
    if cx > 0 {
        consider(cx - 1, cy, last + 1 - b, last, 0, last);
    }
    if cx + 1 < WORLD_CHUNKS_X {
        consider(cx + 1, cy, 0, b - 1, 0, last);
    }
    if cy > 0 {
        consider(cx, cy - 1, 0, last, last + 1 - b, last);
    }
    if cy + 1 < WORLD_CHUNKS_Y {
        consider(cx, cy + 1, 0, last, 0, b - 1);
    }
    if cx > 0 && cy > 0 {
        consider(cx - 1, cy - 1, last + 1 - b, last, last + 1 - b, last);
    }
    if cx + 1 < WORLD_CHUNKS_X && cy > 0 {
        consider(cx + 1, cy - 1, 0, b - 1, last + 1 - b, last);
    }
    if cx > 0 && cy + 1 < WORLD_CHUNKS_Y {
        consider(cx - 1, cy + 1, last + 1 - b, last, 0, b - 1);
    }
    if cx + 1 < WORLD_CHUNKS_X && cy + 1 < WORLD_CHUNKS_Y {
        consider(cx + 1, cy + 1, 0, b - 1, 0, b - 1);
    }
}

fn react_cell(
    world: &mut PixelWorld,
    ax: i32,
    ay: i32,
    reactant: sand_core::MaterialId,
    seed: u64,
    tick: u32,
) {
    for (i, &(dx, dy)) in REACT_DIRS.iter().enumerate() {
        let nx = ax + dx;
        let ny = ay + dy;
        let other = world.cell(nx, ny);
        let Some((rule, true)) = lookup_reaction(reactant, other.material) else {
            continue;
        };
        world.keep_awake_no_dirty(ax, ay);
        let pair_salt = tick.wrapping_add(1_000_003u32.wrapping_mul(i as u32 + 1));
        let roll = positional_rand(seed, ax, ny.wrapping_add(nx), pair_salt) as u8;
        if roll >= rule.probability {
            continue;
        }
        let mut result_reactant = rule.result_reactant;
        let result_other = rule.result_other;
        if result_reactant == reactant {
            if let Some((p, into)) = reaction_spent(reactant) {
                let consume = positional_rand(seed, ax, ay, tick.wrapping_add(0x00A0_1DE5)) as u8;
                if consume < p {
                    result_reactant = into;
                }
            }
        }
        world.set_cell(
            ax,
            ay,
            cell_from_reaction(result_reactant, seed, ax, ay, tick),
        );
        world.set_cell(nx, ny, cell_from_reaction(result_other, seed, nx, ny, tick));
        return;
    }
}

fn cell_from_reaction(id: sand_core::MaterialId, seed: u64, x: i32, y: i32, tick: u32) -> Cell {
    if id.is_empty() {
        return Cell::EMPTY;
    }
    let color_var = if MATERIALS.is_gas(id) {
        MATERIALS.lifetime(id)
    } else {
        positional_rand(seed, x, y, tick) as u8
    };
    Cell {
        material: id,
        flags: 0,
        color_var,
    }
}

/// KARAR (gaz lifetime): Margolus dışı tek geçiş / tick. `color_var` azalır;
/// 0 olunca Empty. Yeni bayt yok. Yazma uyanık tutar.
///
/// KARAR S3-gas-age: dirty değil, gaz bitplane'i (uyanık + gas_cells>0).
/// Uyanışta uzak gaz FULL sayesinde tesadüfen yaşlanıyordu (audit 10.6).
pub(crate) fn age_gases(world: &mut PixelWorld) {
    let workers: Vec<u16> = world.awake_chunk_indices().to_vec();
    for &idx in &workers {
        let idx = idx as usize;
        let cx = idx % WORLD_CHUNKS_X;
        let cy = idx / WORLD_CHUNKS_X;
        let meta = world.chunk_meta(cx, cy);
        if !meta.awake || meta.gas_cells == 0 {
            continue;
        }
        let base_x = cx * CHUNK_SIZE;
        let base_y = cy * CHUNK_SIZE;
        let mut updates: Vec<(i32, i32, Cell)> = Vec::new();
        {
            let chunk = world.chunk(cx, cy);
            for ly in 0..CHUNK_SIZE {
                for word in 0..2 {
                    let mut bits = chunk.gas_word(ly, word);
                    while bits != 0 {
                        let b = bits.trailing_zeros() as usize;
                        bits &= bits - 1;
                        let lx = word * 64 + b;
                        let cell = chunk.cell(lx, ly);
                        if !MATERIALS.is_gas(cell.material) {
                            continue;
                        }
                        let wx = (base_x + lx) as i32;
                        let wy = (base_y + ly) as i32;
                        if cell.color_var <= 1 {
                            // KARAR (gaz ölümü): ömür bitince `death_p` zarıyla
                            // ölüm ürünü (ateş → duman, buhar → su/yağmur), yoksa boş.
                            let def = MATERIALS.get(cell.material);
                            let roll =
                                positional_rand(world.seed, wx, wy, world.tick ^ 0xDEAD) as u8;
                            let next = if !def.death.is_empty() && roll < def.death_p {
                                cell_from_reaction(def.death, world.seed, wx, wy, world.tick)
                            } else {
                                Cell::EMPTY
                            };
                            updates.push((wx, wy, next));
                        } else {
                            updates.push((
                                wx,
                                wy,
                                Cell {
                                    material: cell.material,
                                    flags: 0,
                                    color_var: cell.color_var - 1,
                                },
                            ));
                        }
                    }
                }
            }
        }
        for (wx, wy, cell) in updates {
            world.set_cell(wx, wy, cell);
        }
    }
}
