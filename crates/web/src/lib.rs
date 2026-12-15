//! Tarayıcı sandbox'ı için C ABI: `web/index.html` bu fonksiyonları WebAssembly'den çağırır.
//!
//! wasm-bindgen yok; JS tarafı `WebAssembly.instantiate` ile düz fonksiyonları
//! kullanır, görüntüyü `sb_render`'ın döndürdüğü RGBA arabelleğinden okur.
//! Görünüm, dünyanın sol-alt `VIEW_W × VIEW_H` bölgesidir (y yukarı; ekranda ters çevrilir).

use std::cell::RefCell;

use sand_core::{cell_rgba, MaterialId, PixelWorld, ALL_MATERIALS, EMPTY, MATERIALS};
use sand_sim::scenes::{self, VIEW_H, VIEW_W};

const BG: [u8; 3] = [18, 20, 26];

struct Sandbox {
    world: PixelWorld,
    scene: usize,
    fb: Vec<u8>,
}

thread_local! {
    static SB: RefCell<Option<Sandbox>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Sandbox) -> R) -> Option<R> {
    SB.with(|s| s.borrow_mut().as_mut().map(f))
}

/// Paletteki `i`. materyal (0 = silgi).
fn palette(i: u32) -> MaterialId {
    if i == 0 {
        EMPTY
    } else {
        ALL_MATERIALS.get(i as usize - 1).copied().unwrap_or(EMPTY)
    }
}

/// Sahne `scene` ile dünyayı (yeniden) kurar.
#[no_mangle]
pub extern "C" fn sb_init(scene: u32, seed: u32) {
    let scene = scene as usize % scenes::SCENES.len();
    let sb = Sandbox {
        world: scenes::build(scene, u64::from(seed)),
        scene,
        fb: vec![0; (VIEW_W * VIEW_H * 4) as usize],
    };
    SB.with(|s| *s.borrow_mut() = Some(sb));
}

/// `n` tick ilerletir (1 tick = 1/60 sn).
#[no_mangle]
pub extern "C" fn sb_step(n: u32) {
    with(|sb| {
        for _ in 0..n {
            sand_sim::step(&mut sb.world);
        }
    });
}

/// Ekran koordinatında (sol-üst 0,0) `r` yarıçaplı fırça; `mat` palet indeksi.
/// Silgi (0) çerçeveyi de siler; dolu hücrenin üstüne yalnız silgi ve tepken
/// materyaller yazılır, böylece su dökerken taş duvar silinmez.
#[no_mangle]
pub extern "C" fn sb_paint(sx: i32, sy: i32, r: i32, mat: u32) {
    let id = palette(mat);
    with(|sb| {
        let (cx, cy) = (sx, VIEW_H - 1 - sy);
        let r2 = r * r;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy > r2 {
                    continue;
                }
                let (x, y) = (cx + dx, cy + dy);
                if !(0..VIEW_W).contains(&x) || !(0..VIEW_H).contains(&y) {
                    continue;
                }
                let here = sb.world.material(x, y);
                let overwrite = id.is_empty() || here.is_empty() || sand_core::is_reactant(id);
                if overwrite && here != id {
                    sb.world.paint_disk(x, y, 0, id);
                }
            }
        }
    });
}

/// Görünümü RGBA'ya çizer, arabelleğin adresini döndürür (`VIEW_W*VIEW_H*4` bayt).
#[no_mangle]
pub extern "C" fn sb_render() -> *const u8 {
    with(|sb| {
        for sy in 0..VIEW_H {
            let wy = VIEW_H - 1 - sy;
            for x in 0..VIEW_W {
                let c = sb.world.cell(x, wy);
                let i = ((sy * VIEW_W + x) * 4) as usize;
                let [r, g, b, a] = cell_rgba(c.material, c.color_var);
                let px = if a == 0 {
                    [BG[0], BG[1], BG[2], 255]
                } else {
                    [r, g, b, 255]
                };
                sb.fb[i..i + 4].copy_from_slice(&px);
            }
        }
        sb.fb.as_ptr()
    })
    .unwrap_or(std::ptr::null())
}

#[no_mangle]
pub extern "C" fn sb_view_w() -> u32 {
    VIEW_W as u32
}

#[no_mangle]
pub extern "C" fn sb_view_h() -> u32 {
    VIEW_H as u32
}

#[no_mangle]
pub extern "C" fn sb_tick() -> u32 {
    with(|sb| sb.world.tick).unwrap_or(0)
}

/// Uyanık chunk sayısı (uyku sistemi çalışıyor mu görünsün).
#[no_mangle]
pub extern "C" fn sb_awake() -> u32 {
    with(|sb| sb.world.awake_chunk_count() as u32).unwrap_or(0)
}

/// Son tick'te gezilen Margolus blok sayısı.
#[no_mangle]
pub extern "C" fn sb_visited() -> u32 {
    with(|sb| sb.world.last_cells_visited as u32).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn sb_scene() -> u32 {
    with(|sb| sb.scene as u32).unwrap_or(0)
}

/// Palet boyu (silgi dahil).
#[no_mangle]
pub extern "C" fn sb_palette_len() -> u32 {
    ALL_MATERIALS.len() as u32 + 1
}

/// Palet rengi 0xRRGGBB (silgi için arka plan).
#[no_mangle]
pub extern "C" fn sb_palette_color(i: u32) -> u32 {
    let id = palette(i);
    let [r, g, b] = if id.is_empty() {
        BG
    } else {
        MATERIALS.get(id).base_color
    };
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

/// Palet adı (UTF-8) adresi; uzunluk `sb_palette_name_len`.
#[no_mangle]
pub extern "C" fn sb_palette_name(i: u32) -> *const u8 {
    MATERIALS.name(palette(i)).as_ptr()
}

#[no_mangle]
pub extern "C" fn sb_palette_name_len(i: u32) -> u32 {
    MATERIALS.name(palette(i)).len() as u32
}

#[no_mangle]
pub extern "C" fn sb_scene_count() -> u32 {
    scenes::SCENES.len() as u32
}

#[no_mangle]
pub extern "C" fn sb_scene_name(i: u32) -> *const u8 {
    scenes::SCENES[i as usize % scenes::SCENES.len()].0.as_ptr()
}

#[no_mangle]
pub extern "C" fn sb_scene_name_len(i: u32) -> u32 {
    scenes::SCENES[i as usize % scenes::SCENES.len()].0.len() as u32
}

#[no_mangle]
pub extern "C" fn sb_scene_desc(i: u32) -> *const u8 {
    scenes::SCENES[i as usize % scenes::SCENES.len()].1.as_ptr()
}

#[no_mangle]
pub extern "C" fn sb_scene_desc_len(i: u32) -> u32 {
    scenes::SCENES[i as usize % scenes::SCENES.len()].1.len() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_roundtrip() {
        sb_init(1, 7);
        sb_paint(100, 100, 4, 3);
        sb_step(10);
        assert_eq!(sb_tick(), 10);
        let p = sb_render();
        assert!(!p.is_null());
        assert_eq!(sb_palette_len() as usize, ALL_MATERIALS.len() + 1);
        assert!(sb_palette_name_len(1) > 0);
    }
}
