//! Uyku / uyanma / dikiş değişmezleri — S1 bekçi.
//!
//! Rastgelelik yalnızca `positional_rand`; global RNG yok.
//! Varsayılan: 512 adım + yağ gölü probe. Uzun (2048): `--ignored`.

use sand_core::{
    positional_rand, MaterialId, PixelWorld, ACID, CHUNK_SIZE, EMPTY, FLAG_MOVED, MATERIALS, OIL,
    SAND, SMOKE, STONE, WATER, WORLD_CHUNKS_X, WORLD_CHUNKS_Y, WORLD_HEIGHT, WORLD_WIDTH,
};
use sand_sim::step;

const FUZZ_SEED: u64 = 0xA11D_5EED_5A11;
/// Debug'da 2000 tick + FULL-dirty uyanma ~60s; 512 tick cargo test bütçesine sığar.
/// (a) minimal repro 4 tick'lik yağ gölü probe'unda.
const FUZZ_TICKS: u32 = 512;
/// Aynı jeneratörle ikinci seed — (c) bit-bit aynı; farklı seed farklı dünya.
const FUZZ_SEED_B: u64 = FUZZ_SEED ^ 1;

#[derive(Clone, Copy, Debug)]
enum FuzzOp {
    Idle,
    Paint {
        x: i32,
        y: i32,
        radius: i32,
        material: MaterialId,
    },
}

#[derive(Clone, Copy, Debug)]
struct Repro {
    seed: u64,
    step: u32,
    world_tick: u32,
}

#[derive(Clone, Debug)]
struct Violation {
    repro: Repro,
    kind: &'static str,
    detail: String,
    op: FuzzOp,
}

#[derive(Clone, Copy, Default)]
struct MaterialCounts {
    sand: u32,
    stone: u32,
    water: u32,
    oil: u32,
    acid: u32,
    smoke: u32,
}

impl MaterialCounts {
    fn occupied(self) -> u32 {
        self.sand + self.stone + self.water + self.oil + self.acid + self.smoke
    }
}

fn mat_by_slot(slot: u64) -> MaterialId {
    // Duman her tick yazar (yaşlanma) → uyutmayı zehirler; asit reaksiyonu da.
    // Silgi/kum/su ağır, asit/duman seyrek — uyuyan bölgeler oluşsun.
    match slot % 16 {
        0..=3 => EMPTY,
        4..=7 => SAND,
        8..=10 => WATER,
        11 => STONE,
        12..=13 => OIL,
        14 => ACID,
        _ => SMOKE,
    }
}

fn mat_name(id: MaterialId) -> &'static str {
    if id == EMPTY {
        "Empty"
    } else if id == SAND {
        "Sand"
    } else if id == STONE {
        "Stone"
    } else if id == WATER {
        "Water"
    } else if id == OIL {
        "Oil"
    } else if id == ACID {
        "Acid"
    } else if id == SMOKE {
        "Smoke"
    } else {
        "?"
    }
}

/// Konumsal RNG ile adım `i` işlemi. Dikiş şeritleri ve uyuyan bölgelere ağırlık.
fn op_at(seed: u64, i: u32) -> FuzzOp {
    // Her 32 adımın son 8'i zorunlu idle — SLEEP_AFTER_TICKS=4 penceresi açılsın.
    if i % 32 >= 24 {
        return FuzzOp::Idle;
    }
    let r = positional_rand(seed, i as i32, 0x0F22, 0);
    if r % 100 < 50 {
        return FuzzOp::Idle;
    }
    let p = positional_rand(seed, i as i32, 0xF055, 1);
    let mode = p % 6;
    let seam = CHUNK_SIZE as i32;
    let (x, y) = match mode {
        0 => {
            // Dikey dikiş x=127/128
            let x = seam - 2 + (p % 5) as i32;
            let y = 2 + ((p >> 8) % (CHUNK_SIZE as u64 - 4)) as i32;
            (x, y)
        }
        1 => {
            // Yatay dikiş y=127/128
            let x = 2 + ((p >> 8) % (CHUNK_SIZE as u64 * 2 - 4)) as i32;
            let y = seam - 2 + ((p >> 16) % 5) as i32;
            (x, y)
        }
        2 => {
            // Dört chunk köşesi
            let x = seam - 2 + ((p >> 4) % 5) as i32;
            let y = seam - 2 + ((p >> 12) % 5) as i32;
            (x, y)
        }
        3 => {
            // Sol-alt chunk içi (sık uyur)
            let x = 8 + ((p >> 8) % 96) as i32;
            let y = 8 + ((p >> 16) % 96) as i32;
            (x, y)
        }
        4 => {
            // Sağ chunk içi — dikişin "ters" yönü (cx=1 önce simüle edilmez)
            let x = seam + 8 + ((p >> 8) % 96) as i32;
            let y = 8 + ((p >> 16) % 96) as i32;
            (x, y)
        }
        _ => {
            // Üst chunk (cy=1) — aşağı düşüş uyandırması gecikmeli
            let x = 8 + ((p >> 8) % (CHUNK_SIZE as u64 * 2 - 16)) as i32;
            let y = seam + 8 + ((p >> 16) % 96) as i32;
            (x, y)
        }
    };
    let radius = ((p >> 24) % 3) as i32;
    let material = mat_by_slot(p >> 32);
    FuzzOp::Paint {
        x: x.clamp(0, WORLD_WIDTH as i32 - 1),
        y: y.clamp(0, WORLD_HEIGHT as i32 - 1),
        radius,
        material,
    }
}

fn apply_op(world: &mut PixelWorld, op: FuzzOp) {
    match op {
        FuzzOp::Idle => {}
        FuzzOp::Paint {
            x,
            y,
            radius,
            material,
        } => world.paint_disk(x, y, radius, material),
    }
}

fn setup_world(seed: u64) -> PixelWorld {
    let mut w = PixelWorld::new(seed);
    // İki chunk genişliğinde taş zemin — göçen madde dikişte biriksin, uyuyabilsin.
    for x in 0..(CHUNK_SIZE * 2) as i32 {
        w.set(x, 0, STONE, 0);
        w.set(x, 1, STONE, 0);
    }
    for y in 0..(CHUNK_SIZE * 2) as i32 {
        w.set(0, y, STONE, 0);
        w.set((CHUNK_SIZE * 2 - 1) as i32, y, STONE, 0);
    }
    // Statik geometri yazımı chunk'ları FULL dirty+uyanık bırakır; boya uyuyan
    // bölgenin üstüne gelsin (görev) ve ilk tick'ler boş Margolus taramasın.
    w.force_sleep_all();
    w
}

fn count_materials(world: &PixelWorld) -> MaterialCounts {
    let mut c = MaterialCounts::default();
    for cy in 0..WORLD_CHUNKS_Y {
        for cx in 0..WORLD_CHUNKS_X {
            let chunk = world.chunk(cx, cy);
            if chunk.occupied_count() == 0 {
                continue;
            }
            for y in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    let id = chunk.material(x, y);
                    if id == SAND {
                        c.sand += 1;
                    } else if id == STONE {
                        c.stone += 1;
                    } else if id == WATER {
                        c.water += 1;
                    } else if id == OIL {
                        c.oil += 1;
                    } else if id == ACID {
                        c.acid += 1;
                    } else if id == SMOKE {
                        c.smoke += 1;
                    }
                }
            }
        }
    }
    c
}

fn chunk_has_hanging(world: &PixelWorld, cx: usize, cy: usize) -> Option<(usize, usize)> {
    let chunk = world.chunk(cx, cy);
    if chunk.occupied_count() == 0 {
        return None;
    }
    for y in 0..CHUNK_SIZE {
        for x in 0..CHUNK_SIZE {
            if !MATERIALS.falls_down(chunk.material(x, y)) {
                continue;
            }
            let wx = (cx * CHUNK_SIZE + x) as i32;
            let wy = (cy * CHUNK_SIZE + y) as i32;
            if is_hanging(world, wx, wy) {
                return Some((x, y));
            }
        }
    }
    None
}

fn is_hanging(world: &PixelWorld, wx: i32, wy: i32) -> bool {
    let mat = world.material(wx, wy);
    if !MATERIALS.falls_down(mat) {
        return false;
    }
    world.material(wx, wy - 1).is_empty()
}

fn check_invariants(
    world: &PixelWorld,
    seed: u64,
    step_i: u32,
    op: FuzzOp,
    before: MaterialCounts,
) -> Vec<Violation> {
    let repro = Repro {
        seed,
        step: step_i,
        world_tick: world.tick,
    };
    let mut out = Vec::new();

    // (a) uyuyan chunk'ta FLAG_MOVED yok (quiesce×end_tick penceresi).
    'moved: for cy in 0..WORLD_CHUNKS_Y {
        for cx in 0..WORLD_CHUNKS_X {
            if world.chunk_meta(cx, cy).awake {
                continue;
            }
            if let Some((lx, ly)) = world.chunk(cx, cy).first_moved_cell() {
                let cell = world.chunk(cx, cy).cell(lx, ly);
                out.push(Violation {
                    repro,
                    kind: "a_moved_flag_in_sleep",
                    detail: format!(
                        "chunk=({cx},{cy}) local=({lx},{ly}) flags=0x{:02x} mat={}",
                        cell.flags & FLAG_MOVED,
                        mat_name(cell.material),
                    ),
                    op,
                });
                break 'moved;
            }
        }
    }

    // (b) uyuyan chunk'ta askıda toz/sıvı yok.
    // KARAR S1: uyanık kenar-şerit 1-tick in-flight yüzünden taranmaz;
    // donma uyuyan tarafta kalır (borrowed 2×2 + Chebyshev uyandırma).
    'hang: for cy in 0..WORLD_CHUNKS_Y {
        for cx in 0..WORLD_CHUNKS_X {
            let chunk = world.chunk(cx, cy);
            if chunk.occupied_count() == 0 {
                continue;
            }
            let asleep = !world.chunk_meta(cx, cy).awake;
            if !asleep {
                continue;
            }
            for ly in 0..CHUNK_SIZE {
                for lx in 0..CHUNK_SIZE {
                    if !MATERIALS.falls_down(chunk.material(lx, ly)) {
                        continue;
                    }
                    let wx = (cx * CHUNK_SIZE + lx) as i32;
                    let wy = (cy * CHUNK_SIZE + ly) as i32;
                    if !is_hanging(world, wx, wy) {
                        continue;
                    }
                    out.push(Violation {
                        repro,
                        kind: "b_hanging_at_sleep_seam",
                        detail: format!(
                            "chunk=({cx},{cy}) local=({lx},{ly}) world=({wx},{wy}) mat={} below={}",
                            mat_name(chunk.material(lx, ly)),
                            mat_name(world.material(wx, wy - 1)),
                        ),
                        op,
                    });
                    break 'hang;
                }
            }
        }
    }

    // (d) madde korunumu — boya hariç; reaksiyon/gaz sönümü bilinen azalmalar
    let after = count_materials(world);
    if after.water != before.water {
        out.push(Violation {
            repro,
            kind: "d_water_not_conserved",
            detail: format!(
                "water {} → {} (su reaksiyona girmez)",
                before.water, after.water
            ),
            op,
        });
    }
    if after.sand > before.sand {
        out.push(Violation {
            repro,
            kind: "d_sand_spawned",
            detail: format!("sand {} → {}", before.sand, after.sand),
            op,
        });
    }
    if after.stone > before.stone {
        out.push(Violation {
            repro,
            kind: "d_stone_spawned",
            detail: format!("stone {} → {}", before.stone, after.stone),
            op,
        });
    }
    if after.oil > before.oil {
        out.push(Violation {
            repro,
            kind: "d_oil_spawned",
            detail: format!("oil {} → {}", before.oil, after.oil),
            op,
        });
    }
    if after.acid > before.acid {
        out.push(Violation {
            repro,
            kind: "d_acid_spawned",
            detail: format!("acid {} → {}", before.acid, after.acid),
            op,
        });
    }
    if after.occupied() > before.occupied() {
        out.push(Violation {
            repro,
            kind: "d_occupied_grew",
            detail: format!(
                "occupied {} → {} (sand {}→{} stone {}→{} water {}→{} oil {}→{} acid {}→{} smoke {}→{})",
                before.occupied(),
                after.occupied(),
                before.sand,
                after.sand,
                before.stone,
                after.stone,
                before.water,
                after.water,
                before.oil,
                after.oil,
                before.acid,
                after.acid,
                before.smoke,
                after.smoke
            ),
            op,
        });
    }
    // Asit+taş → asit+duman: duman artışı taş/yağ kaybını aşamaz (taş→duman 1:1;
    // yağ+asit → 2 duman, asit de duman olur: smoke_delta <= stone_loss + 2*oil_loss + acid_loss? )
    let smoke_gain = after.smoke.saturating_sub(before.smoke);
    let stone_loss = before.stone.saturating_sub(after.stone);
    let oil_loss = before.oil.saturating_sub(after.oil);
    let acid_loss = before.acid.saturating_sub(after.acid);
    // Üst sınır: Acid+Oil → Smoke+Smoke (yağ 1 + asit 1 → duman 2); Acid+Stone → Acid+Smoke (taş 1 → duman 1).
    let smoke_cap = stone_loss + oil_loss.saturating_mul(2).min(oil_loss + acid_loss);
    if smoke_gain > smoke_cap && smoke_gain > 0 {
        out.push(Violation {
            repro,
            kind: "d_smoke_unexplained",
            detail: format!(
                "smoke {} → {} (gain {smoke_gain}) stone_loss={stone_loss} oil_loss={oil_loss} acid_loss={acid_loss} cap={smoke_cap}",
                before.smoke, after.smoke
            ),
            op,
        });
    }

    out
}

fn run_fuzz(seed: u64, ticks: u32, check: bool) -> (PixelWorld, Vec<Violation>, Vec<FuzzOp>) {
    let mut world = setup_world(seed);
    let mut violations = Vec::new();
    let mut ops = Vec::with_capacity(ticks as usize);
    let mut seen_kind: Vec<&str> = Vec::new();
    let mut kind_counts: Vec<(&str, u32)> = Vec::new();

    for i in 0..ticks {
        let op = op_at(seed, i);
        apply_op(&mut world, op);
        let before = if check {
            count_materials(&world)
        } else {
            MaterialCounts::default()
        };
        step(&mut world);
        ops.push(op);
        if !check {
            continue;
        }
        let found = check_invariants(&world, seed, i, op, before);
        for v in found {
            let kind = v.kind;
            if let Some((_, n)) = kind_counts.iter_mut().find(|(k, _)| *k == kind) {
                *n += 1;
            } else {
                kind_counts.push((kind, 1));
            }
            if !seen_kind.contains(&kind) {
                seen_kind.push(kind);
                violations.push(v);
            }
        }
    }
    for v in &mut violations {
        if let Some((_, n)) = kind_counts.iter().find(|(k, _)| *k == v.kind) {
            v.detail = format!("{} [kind_hits={n}]", v.detail);
        }
    }
    (world, violations, ops)
}

fn format_op(op: FuzzOp) -> String {
    match op {
        FuzzOp::Idle => "Idle".into(),
        FuzzOp::Paint {
            x,
            y,
            radius,
            material,
        } => format!("Paint x={x} y={y} r={radius} mat={}", mat_name(material)),
    }
}

fn format_report(seed: u64, violations: &[Violation], ops: &[FuzzOp]) -> String {
    let mut s = format!("seed=0x{seed:016X} ticks={}\n", ops.len());
    if violations.is_empty() {
        s.push_str("no invariant violations\n");
        return s;
    }
    for v in violations {
        s.push_str(&format!(
            "VIOLATION {} seed=0x{:016X} step={} world.tick={} op={}\n  {}\n",
            v.kind,
            v.repro.seed,
            v.repro.step,
            v.repro.world_tick,
            format_op(v.op),
            v.detail
        ));
        let start = v.repro.step.saturating_sub(7);
        if v.detail.contains("directed lake") {
            s.push_str("  (directed probe; not a fuzz op index)\n");
        } else if (v.repro.step as usize) < ops.len() {
            s.push_str("  last ops:\n");
            for j in start..=v.repro.step {
                s.push_str(&format!("    [{j}] {}\n", format_op(ops[j as usize])));
            }
        }
    }
    s
}

fn first_world_diff(a: &PixelWorld, b: &PixelWorld) -> String {
    if a.tick != b.tick {
        return format!("tick {} vs {}", a.tick, b.tick);
    }
    if a.seed != b.seed {
        return format!("seed {} vs {}", a.seed, b.seed);
    }
    for cy in 0..WORLD_CHUNKS_Y {
        for cx in 0..WORLD_CHUNKS_X {
            if a.chunk_meta(cx, cy) != b.chunk_meta(cx, cy) {
                return format!(
                    "meta ({cx},{cy}) a={:?} b={:?}",
                    a.chunk_meta(cx, cy),
                    b.chunk_meta(cx, cy)
                );
            }
            if a.chunk(cx, cy) != b.chunk(cx, cy) {
                for y in 0..CHUNK_SIZE {
                    for x in 0..CHUNK_SIZE {
                        let ca = a.chunk(cx, cy).cell(x, y);
                        let cb = b.chunk(cx, cy).cell(x, y);
                        if ca != cb {
                            return format!(
                                "cell chunk=({cx},{cy}) local=({x},{y}) a={ca:?} b={cb:?}"
                            );
                        }
                    }
                }
                return format!("chunk ({cx},{cy}) arrays differ");
            }
        }
    }
    "PixelWorld differs (last_cells_visited?)".into()
}

#[test]
fn fuzz_sleep_wake_invariants_fixed_seed() {
    let (world_a, mut violations, ops) = run_fuzz(FUZZ_SEED, FUZZ_TICKS, true);
    if let Some(v) = probe_stepped_oil_sleep(FUZZ_SEED) {
        if !violations.iter().any(|x| x.kind == v.kind) {
            violations.push(v);
        }
    }
    let report = format_report(FUZZ_SEED, &violations, &ops);

    let (world_b, _, _) = run_fuzz(FUZZ_SEED, FUZZ_TICKS, false);
    let determinism_ok = world_a == world_b;

    let (world_c, _, _) = run_fuzz(FUZZ_SEED_B, 40, false);
    let (world_a_short, _, _) = run_fuzz(FUZZ_SEED, 40, false);
    let different_seed_differs = world_a_short.chunks != world_c.chunks;

    eprintln!("{report}");
    eprintln!(
        "determinism same-seed: {determinism_ok}; different-seed-differs: {different_seed_differs}"
    );

    assert!(
        determinism_ok,
        "INVARIANT (c) determinism broken for seed=0x{FUZZ_SEED:016X}\n{}",
        first_world_diff(&world_a, &world_b)
    );
    assert!(
        different_seed_differs,
        "INVARIANT (c) different seed produced identical chunks (test too weak)"
    );
    assert!(
        violations.is_empty(),
        "sleep/wake/conservation invariants failed\n{report}"
    );
}

#[test]
#[ignore = "uzun fuzz: cargo test -p sand_sim --test sleep_wake_invariants -- --ignored"]
fn fuzz_sleep_wake_invariants_long() {
    const LONG_TICKS: u32 = 2048;
    let (world_a, mut violations, ops) = run_fuzz(FUZZ_SEED, LONG_TICKS, true);
    if let Some(v) = probe_stepped_oil_sleep(FUZZ_SEED) {
        if !violations.iter().any(|x| x.kind == v.kind) {
            violations.push(v);
        }
    }
    let (world_b, _, _) = run_fuzz(FUZZ_SEED, LONG_TICKS, false);
    assert_eq!(world_a, world_b, "{}", first_world_diff(&world_a, &world_b));
    assert!(
        violations.is_empty(),
        "{}",
        format_report(FUZZ_SEED, &violations, &ops)
    );
}

/// Yönlendirilmiş tuzak: 1 hücre basamaklı yağ gölü uyur mu ve askıda hücre bırakır mı?
/// (Eski (a): quiesce+FLAG_MOVED. v2: kural-içi slosh yok + INV-B.)
fn probe_stepped_oil_sleep(seed: u64) -> Option<Violation> {
    let mut w = PixelWorld::new(seed);
    let (x0, x1, y0, y1) = (16, 80, 4, 40);
    for x in x0..=x1 {
        w.set(x, y0, STONE, 0);
    }
    for y in y0..=y1 {
        w.set(x0, y, STONE, 0);
        w.set(x1, y, STONE, 0);
    }
    for y in (y0 + 1)..=18 {
        for x in (x0 + 1)..x1 {
            w.set(x, y, OIL, 0);
        }
    }
    for x in (x0 + 1)..48 {
        w.set(x, 19, OIL, 0);
    }
    for i in 0..250u32 {
        step(&mut w);
        if w.awake_chunk_count() == 0 {
            if let Some((lx, ly)) = w.chunk(0, 0).first_moved_cell() {
                let cell = w.chunk(0, 0).cell(lx, ly);
                return Some(Violation {
                    repro: Repro {
                        seed,
                        step: i,
                        world_tick: w.tick,
                    },
                    kind: "a_moved_flag_in_sleep",
                    detail: format!(
                        "probe_stepped_oil_sleep chunk=(0,0) local=({lx},{ly}) flags=0x{:02x} mat={} (directed lake)",
                        cell.flags,
                        mat_name(cell.material),
                    ),
                    op: FuzzOp::Idle,
                });
            }
            if let Some((lx, ly)) = chunk_has_hanging(&w, 0, 0) {
                let cell = w.chunk(0, 0).cell(lx, ly);
                return Some(Violation {
                    repro: Repro {
                        seed,
                        step: i,
                        world_tick: w.tick,
                    },
                    kind: "b_hanging_at_sleep_seam",
                    detail: format!(
                        "probe_stepped_oil_sleep chunk=(0,0) local=({lx},{ly}) mat={} (directed lake)",
                        mat_name(cell.material),
                    ),
                    op: FuzzOp::Idle,
                });
            }
            return None;
        }
    }
    Some(Violation {
        repro: Repro {
            seed,
            step: 250,
            world_tick: w.tick,
        },
        kind: "lake_never_slept",
        detail:
            "probe_stepped_oil_sleep: stepped oil lake still awake after 250 ticks (directed lake)"
                .into(),
        op: FuzzOp::Idle,
    })
}
