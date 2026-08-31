//! S1.1: görünürlük döngüsü → CPU texture ≡ PixelWorld.
//!
//! Senaryo (kullanıcı dama-yağ): cam_near yükle → cam_far uzun bekle → cam_near.
//! Politika `ChunkUploadKind` (game ile aynı).

use sand_core::{
    ChunkUploadKind, PixelWorld, CHUNK_CELLS, CHUNK_SIZE, OIL, STONE, WORLD_CHUNKS_X,
    WORLD_CHUNKS_Y, WORLD_HEIGHT, WORLD_WIDTH,
};
use sand_sim::step;

const VIRTUAL_WIDTH: u32 = 640;
const VIRTUAL_HEIGHT: u32 = 360;

struct GpuMirror {
    last_dirty_gen: Vec<u32>,
    was_visible: Vec<bool>,
    textures: Vec<Vec<u8>>,
}

impl GpuMirror {
    fn new() -> Self {
        let n = WORLD_CHUNKS_X * WORLD_CHUNKS_Y;
        Self {
            last_dirty_gen: vec![0; n],
            was_visible: vec![false; n],
            textures: vec![vec![0u8; CHUNK_CELLS * 4]; n],
        }
    }

    fn sync(&mut self, world: &PixelWorld, visible: bool, cx: usize, cy: usize) -> ChunkUploadKind {
        let idx = PixelWorld::chunk_index(cx, cy);
        let entered = visible && !self.was_visible[idx];
        self.was_visible[idx] = visible;
        if !visible {
            return ChunkUploadKind::Skip;
        }
        let meta = world.chunk_meta(cx, cy);
        let kind = ChunkUploadKind::decide(
            entered,
            meta.dirty,
            meta.dirty_gen,
            self.last_dirty_gen[idx],
        );
        if !kind.is_skip() {
            kind.blit(world.chunk(cx, cy), &mut self.textures[idx]);
            self.last_dirty_gen[idx] = meta.dirty_gen;
        }
        kind
    }
}

fn camera_sees_chunk(cam_x: f32, cam_y: f32, cx: usize, cy: usize) -> bool {
    let half_w = VIRTUAL_WIDTH as f32 * 0.5;
    let half_h = VIRTUAL_HEIGHT as f32 * 0.5;
    let min_x = (cam_x.floor() - half_w - CHUNK_SIZE as f32).max(0.0) as usize;
    let max_x = (cam_x.floor() + half_w + CHUNK_SIZE as f32).min(WORLD_WIDTH as f32) as usize;
    let min_y = (cam_y.floor() - half_h - CHUNK_SIZE as f32).max(0.0) as usize;
    let max_y = (cam_y.floor() + half_h + CHUNK_SIZE as f32).min(WORLD_HEIGHT as f32) as usize;
    let cx0 = min_x / CHUNK_SIZE;
    let cx1 = (max_x / CHUNK_SIZE).min(WORLD_CHUNKS_X - 1);
    let cy0 = min_y / CHUNK_SIZE;
    let cy1 = (max_y / CHUNK_SIZE).min(WORLD_CHUNKS_Y - 1);
    cx >= cx0 && cx <= cx1 && cy >= cy0 && cy <= cy1
}

fn hanging_oil(world: &PixelWorld, cx: usize, cy: usize) -> u32 {
    let chunk = world.chunk(cx, cy);
    let mut n = 0;
    for ly in 0..CHUNK_SIZE {
        for lx in 0..CHUNK_SIZE {
            if chunk.material(lx, ly) != OIL {
                continue;
            }
            let wx = (cx * CHUNK_SIZE + lx) as i32;
            let wy = (cy * CHUNK_SIZE + ly) as i32;
            if world.material(wx, wy - 1).is_empty() {
                n += 1;
            }
        }
    }
    n
}

/// Yağ sütunu x=64. Texture satır 0 = sim y=127.
fn dump_column(world: &PixelWorld, tex: &[u8], x: usize, y0: usize, y1: usize) -> String {
    let mut s = String::new();
    s.push_str("y  world  texA\n");
    for y in (y0..=y1).rev() {
        let mat = world.chunk(0, 0).material(x, y);
        let ch = if mat == OIL {
            'O'
        } else if mat == STONE {
            '#'
        } else if mat.is_empty() {
            '.'
        } else {
            '?'
        };
        let tex_y = CHUNK_SIZE - 1 - y;
        let a = tex[(tex_y * CHUNK_SIZE + x) * 4 + 3];
        let tch = if a == 0 { '.' } else { 'X' };
        s.push_str(&format!("{y:3}   {ch}     {tch}\n"));
    }
    s
}

fn oil_column_world() -> PixelWorld {
    let mut world = PixelWorld::new(0x51_11);
    for x in 0..CHUNK_SIZE as i32 {
        world.set(x, 0, STONE, 0);
    }
    for y in 20..90 {
        world.set(64, y, OIL, 0);
    }
    world.wake_chunk(0, 0);
    world
}

/// cam_near → yükle → cam_far → yerleşene kadar bekle → cam_near → texture ≡ dünya.
#[test]
fn visibility_cycle_texture_matches_world() {
    let mut world = oil_column_world();
    let mut gpu = GpuMirror::new();

    let cam_near = (320.0_f32, 180.0_f32);
    let cam_far = (1728.0_f32, 180.0_f32);
    assert!(camera_sees_chunk(cam_near.0, cam_near.1, 0, 0));
    assert!(!camera_sees_chunk(cam_far.0, cam_far.1, 0, 0));

    for _ in 0..8 {
        step(&mut world);
        gpu.sync(
            &world,
            camera_sees_chunk(cam_near.0, cam_near.1, 0, 0),
            0,
            0,
        );
    }
    let gen_at_leave = world.chunk_meta(0, 0).dirty_gen;
    let uploaded_at_leave = gpu.last_dirty_gen[0];
    let mismatches_at_leave = world.chunk(0, 0).rgba_mismatch_count(&gpu.textures[0]);
    assert_eq!(mismatches_at_leave, 0, "visible falling oil must upload");

    let mut steps_hidden = 0u32;
    for _ in 0..500 {
        step(&mut world);
        steps_hidden += 1;
        gpu.sync(&world, camera_sees_chunk(cam_far.0, cam_far.1, 0, 0), 0, 0);
        if !world.chunk_meta(0, 0).awake {
            break;
        }
    }
    let meta = *world.chunk_meta(0, 0);
    let hanging_world = hanging_oil(&world, 0, 0);
    assert_eq!(hanging_world, 0, "SIM: settled oil must not hang");
    assert!(!meta.awake);
    assert!(!meta.dirty.valid);
    assert!(meta.dirty_gen > gen_at_leave);
    assert_eq!(
        gpu.last_dirty_gen[0], uploaded_at_leave,
        "off-screen: last_dirty_gen stays at leave snapshot until re-enter"
    );

    let kind = gpu.sync(
        &world,
        camera_sees_chunk(cam_near.0, cam_near.1, 0, 0),
        0,
        0,
    );
    assert_eq!(kind, ChunkUploadKind::Full, "re-enter must full-blit");
    let mismatches_return = world.chunk(0, 0).rgba_mismatch_count(&gpu.textures[0]);
    eprintln!(
        "visibility_cycle: hidden {steps_hidden} steps gen {gen_at_leave}→{} last {uploaded_at_leave}→{} mismatches={mismatches_return}",
        meta.dirty_gen,
        gpu.last_dirty_gen[0],
    );
    eprintln!(
        "column x=64 y=0..40:\n{}",
        dump_column(&world, &gpu.textures[0], 64, 0, 40)
    );
    assert_eq!(
        gpu.last_dirty_gen[0], meta.dirty_gen,
        "full blit syncs last_dirty_gen"
    );
    assert_eq!(
        mismatches_return, 0,
        "re-enter full blit: texture must match world"
    );
}

/// Hiç yüklenmemiş uyuyan chunk — ilk pan tam blit.
#[test]
fn visibility_first_pan_onto_sleeping_chunk() {
    let mut world = oil_column_world();
    let mut gpu = GpuMirror::new();

    for _ in 0..500 {
        step(&mut world);
        gpu.sync(&world, false, 0, 0);
        if !world.chunk_meta(0, 0).awake {
            break;
        }
    }
    assert!(!world.chunk_meta(0, 0).awake);
    assert!(!world.chunk_meta(0, 0).dirty.valid);
    assert_eq!(gpu.last_dirty_gen[0], 0, "never uploaded");
    let before = world.chunk(0, 0).rgba_mismatch_count(&gpu.textures[0]);
    assert!(before > 0, "blank texture must differ from settled world");

    let kind = gpu.sync(&world, true, 0, 0);
    assert_eq!(kind, ChunkUploadKind::Full);
    let mismatches = world.chunk(0, 0).rgba_mismatch_count(&gpu.textures[0]);
    eprintln!(
        "first_pan: gen={} last={} mismatches {before}→{mismatches}",
        world.chunk_meta(0, 0).dirty_gen,
        gpu.last_dirty_gen[0],
    );
    assert_eq!(mismatches, 0);
    assert_eq!(gpu.last_dirty_gen[0], world.chunk_meta(0, 0).dirty_gen);
}

#[test]
fn diagnosis_return_while_still_awake_uploads() {
    let mut world = PixelWorld::new(0x51_12);
    for x in 0..CHUNK_SIZE as i32 {
        world.set(x, 0, STONE, 0);
    }
    for y in 20..90 {
        world.set(64, y, OIL, 0);
    }
    world.wake_chunk(0, 0);

    let mut gpu = GpuMirror::new();
    for _ in 0..8 {
        step(&mut world);
        gpu.sync(&world, true, 0, 0);
    }
    let gen_leave = world.chunk_meta(0, 0).dirty_gen;

    for _ in 0..20 {
        step(&mut world);
        gpu.sync(&world, false, 0, 0);
    }
    assert!(world.chunk_meta(0, 0).awake, "still falling");
    assert!(world.chunk_meta(0, 0).dirty.valid);
    assert!(world.chunk_meta(0, 0).dirty_gen > gen_leave);

    let kind = gpu.sync(&world, true, 0, 0);
    assert_eq!(kind, ChunkUploadKind::Full);
    let mismatches = world.chunk(0, 0).rgba_mismatch_count(&gpu.textures[0]);
    eprintln!(
        "return-while-awake: dirty.valid={} gen={} last={} mismatches={mismatches} kind={kind:?}",
        world.chunk_meta(0, 0).dirty.valid,
        world.chunk_meta(0, 0).dirty_gen,
        gpu.last_dirty_gen[0],
    );
    assert_eq!(mismatches, 0);
}
