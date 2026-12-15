//! Tek 128×128 chunk: SoA hücre dizileri + `occupied` bitplane.

use crate::material::{MaterialCategory, MaterialId, EMPTY, MATERIALS};
use crate::rng::positional_rand;

pub const CHUNK_SIZE: usize = 128;
pub const CHUNK_CELLS: usize = CHUNK_SIZE * CHUNK_SIZE;
pub const WORDS_PER_ROW: usize = CHUNK_SIZE / 64;

/// `flags` bit 0: bu tick taşındı (yapışkan latch).
///
/// KARAR S1: kare-paritesi istiflenmiş yoğunluk-swap'te kilitlenir (her tick
/// çiftin biri "done"). Latch kalır; temizlik **yalnız** `begin_tick` (uyanık)
/// ve uyku kapısı (`end_tick` / `force_sleep_all` / `wake_chunk` asleep→awake).
/// Unutulacak üçüncü yol yok. 4 Margolus fazı × bit = 1 hücre/tick.
/// Bit 1 provenance için rezerve (dünya-üretimi §7.3); yazılmaz.
pub const FLAG_MOVED: u8 = 1 << 0;

/// Bit 2: sıvının akış yönü kayıtlı. Bit 3: yön sağ (0 = sol).
///
/// KARAR (sıvı momentumu, anayasa §4.6): yan/çapraz hareket eden sıvı yönünü
/// hücrede taşır; iki yan da açıkken yazı-tura yerine bu yöne devam eder,
/// duvara çarpınca ters yöne döner. Rastgele yürüyüş (difüzyon, süre ~ L²)
/// yerine balistik taşıma (süre ~ L). Yalnız hareketle yazılır: yerinde yön
/// değiştirme yazımı yok, göl uykusu bozulmaz. Latch değildir, temizlenmez.
pub const FLAG_DIR_SET: u8 = 1 << 2;
pub const FLAG_DIR_RIGHT: u8 = 1 << 3;

/// Bir hücrenin SoA'dan okunan kopyası.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Cell {
    pub material: MaterialId,
    pub flags: u8,
    pub color_var: u8,
}

impl Cell {
    pub const EMPTY: Self = Self {
        material: EMPTY,
        flags: 0,
        color_var: 0,
    };

    #[inline]
    pub fn moved(self) -> bool {
        self.flags & FLAG_MOVED != 0
    }

    #[inline]
    pub fn with_moved(mut self) -> Self {
        self.flags |= FLAG_MOVED;
        self
    }

    /// Kayıtlı akış yönü: `Some(true)` sağ, `Some(false)` sol, `None` yok.
    #[inline]
    pub fn flow_dir(self) -> Option<bool> {
        (self.flags & FLAG_DIR_SET != 0).then_some(self.flags & FLAG_DIR_RIGHT != 0)
    }

    #[inline]
    pub fn with_flow_dir(mut self, right: bool) -> Self {
        self.flags = (self.flags & !FLAG_DIR_RIGHT) | FLAG_DIR_SET;
        if right {
            self.flags |= FLAG_DIR_RIGHT;
        }
        self
    }
}

/// Piksel başına ~3B SoA + satır-u64 bitplane'ler (hücre başına ~4B hedefi).
///
/// KARAR S3-bitplane: `occupied` + kategori düzlemleri. Durağan dolu şerit
/// (`occupied==MAX` ve sıvı/gaz yok) tek u64 karşılaştırmasıyla atlanır
/// (anayasa §3). `mobile` = toz|sıvı|gaz (`needs_sim`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Chunk {
    materials: Vec<MaterialId>,
    flags: Vec<u8>,
    color_var: Vec<u8>,
    /// Satır-major: `plane[y * WORDS_PER_ROW + word]`, word içi bit = x % 64.
    occupied: Vec<u64>,
    mobile: Vec<u64>,
    liquid: Vec<u64>,
    gas: Vec<u64>,
}

impl Default for Chunk {
    fn default() -> Self {
        Self::new()
    }
}

impl Chunk {
    pub fn new() -> Self {
        Self {
            materials: vec![EMPTY; CHUNK_CELLS],
            flags: vec![0; CHUNK_CELLS],
            color_var: vec![0; CHUNK_CELLS],
            occupied: vec![0; CHUNK_SIZE * WORDS_PER_ROW],
            mobile: vec![0; CHUNK_SIZE * WORDS_PER_ROW],
            liquid: vec![0; CHUNK_SIZE * WORDS_PER_ROW],
            gas: vec![0; CHUNK_SIZE * WORDS_PER_ROW],
        }
    }

    #[inline]
    pub fn index(x: usize, y: usize) -> usize {
        debug_assert!(x < CHUNK_SIZE && y < CHUNK_SIZE);
        y * CHUNK_SIZE + x
    }

    #[inline]
    pub fn in_bounds(x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < CHUNK_SIZE && (y as usize) < CHUNK_SIZE
    }

    #[inline]
    pub fn material(&self, x: usize, y: usize) -> MaterialId {
        self.materials[Self::index(x, y)]
    }

    #[inline]
    pub fn cell(&self, x: usize, y: usize) -> Cell {
        let i = Self::index(x, y);
        Cell {
            material: self.materials[i],
            flags: self.flags[i],
            color_var: self.color_var[i],
        }
    }

    #[inline]
    pub fn set_cell(&mut self, x: usize, y: usize, mut cell: Cell) {
        // KARAR: gaz color_var=0 "uninitialized" → tam ömür (materyalin kendi ömrü).
        // Yaşlanma 1'e inince ölüm ürünü ya da Empty yazılır.
        if MATERIALS.category(cell.material) == MaterialCategory::Gas && cell.color_var == 0 {
            cell.color_var = MATERIALS.lifetime(cell.material);
        }
        let i = Self::index(x, y);
        self.materials[i] = cell.material;
        self.flags[i] = cell.flags;
        self.color_var[i] = cell.color_var;
        let mat = cell.material;
        Self::write_plane_bit(&mut self.occupied, x, y, !mat.is_empty());
        Self::write_plane_bit(&mut self.mobile, x, y, MATERIALS.needs_sim(mat));
        Self::write_plane_bit(&mut self.liquid, x, y, MATERIALS.is_liquid(mat));
        Self::write_plane_bit(&mut self.gas, x, y, MATERIALS.is_gas(mat));
    }

    pub fn set(&mut self, x: usize, y: usize, material: MaterialId, color_var: u8) {
        self.set_cell(
            x,
            y,
            Cell {
                material,
                flags: 0,
                color_var,
            },
        );
    }

    #[inline]
    pub fn occupied_word(&self, y: usize, word: usize) -> u64 {
        self.occupied[y * WORDS_PER_ROW + word]
    }

    #[inline]
    pub fn mobile_word(&self, y: usize, word: usize) -> u64 {
        self.mobile[y * WORDS_PER_ROW + word]
    }

    #[inline]
    pub fn liquid_word(&self, y: usize, word: usize) -> u64 {
        self.liquid[y * WORDS_PER_ROW + word]
    }

    #[inline]
    pub fn gas_word(&self, y: usize, word: usize) -> u64 {
        self.gas[y * WORDS_PER_ROW + word]
    }

    /// Satırdaki her iki u64 de sıfırsa `true` — döngü tüm satırı atlar.
    #[inline]
    pub fn row_unoccupied(&self, y: usize) -> bool {
        self.occupied_word(y, 0) == 0 && self.occupied_word(y, 1) == 0
    }

    #[inline]
    pub fn row_fully_occupied(&self, y: usize) -> bool {
        self.occupied_word(y, 0) == u64::MAX && self.occupied_word(y, 1) == u64::MAX
    }

    #[inline]
    pub fn row_has_fluid(&self, y: usize) -> bool {
        (self.liquid_word(y, 0)
            | self.liquid_word(y, 1)
            | self.gas_word(y, 0)
            | self.gas_word(y, 1))
            != 0
    }

    #[inline]
    pub fn row_has_mobile(&self, y: usize) -> bool {
        self.mobile_word(y, 0) != 0 || self.mobile_word(y, 1) != 0
    }

    /// `[min_x, max_x]` aralığında `needs_sim` hücresi var mı.
    #[inline]
    pub fn span_needs_sim(&self, y: usize, min_x: usize, max_x: usize) -> bool {
        if min_x > max_x || y >= CHUNK_SIZE {
            return false;
        }
        let max_x = max_x.min(CHUNK_SIZE - 1);
        let w0 = min_x / 64;
        let w1 = max_x / 64;
        for w in w0..=w1 {
            let bits = self.mobile_word(y, w);
            let lo = if w == w0 { min_x % 64 } else { 0 };
            let hi = if w == w1 { max_x % 64 } else { 63 };
            let width = hi - lo + 1;
            let mask = if width == 64 {
                u64::MAX
            } else {
                ((1u64 << width) - 1) << lo
            };
            if bits & mask != 0 {
                return true;
            }
        }
        false
    }

    #[inline]
    pub fn bit_mobile(&self, x: usize, y: usize) -> bool {
        self.mobile_word(y, x / 64) & (1u64 << (x % 64)) != 0
    }

    pub fn occupied_count(&self) -> u32 {
        self.occupied.iter().map(|w| w.count_ones()).sum()
    }

    pub fn count_material(&self, id: MaterialId) -> u32 {
        self.materials.iter().filter(|m| **m == id).count() as u32
    }

    pub fn clear_moved_flags(&mut self) {
        for f in &mut self.flags {
            *f &= !FLAG_MOVED;
        }
    }

    /// KARAR S3-latch-rect: uyanık chunk'ta latch yalnız tarama kutusunda.
    pub fn clear_moved_flags_rect(
        &mut self,
        min_x: usize,
        min_y: usize,
        max_x: usize,
        max_y: usize,
    ) {
        let max_x = max_x.min(CHUNK_SIZE - 1);
        let max_y = max_y.min(CHUNK_SIZE - 1);
        for y in min_y..=max_y {
            let start = y * CHUNK_SIZE + min_x.min(CHUNK_SIZE - 1);
            let end = y * CHUNK_SIZE + max_x + 1;
            for f in &mut self.flags[start..end] {
                *f &= !FLAG_MOVED;
            }
        }
    }

    /// INV-A: uyuyan chunk'ta `FLAG_MOVED` taraması.
    pub fn first_moved_cell(&self) -> Option<(usize, usize)> {
        self.flags
            .iter()
            .position(|f| f & FLAG_MOVED != 0)
            .map(|i| (i % CHUNK_SIZE, i / CHUNK_SIZE))
    }

    fn write_plane_bit(plane: &mut [u64], x: usize, y: usize, on: bool) {
        let word = x / 64;
        let bit = 1u64 << (x % 64);
        let slot = &mut plane[y * WORDS_PER_ROW + word];
        if on {
            *slot |= bit;
        } else {
            *slot &= !bit;
        }
    }

    /// Yarıçap `radius` diski. `radius == 0` tek hücre.
    pub fn paint_disk(
        &mut self,
        cx: i32,
        cy: i32,
        radius: i32,
        material: MaterialId,
        seed: u64,
        frame: u32,
    ) {
        let r2 = radius.saturating_mul(radius);
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy > r2 {
                    continue;
                }
                let x = cx + dx;
                let y = cy + dy;
                if !Self::in_bounds(x, y) {
                    continue;
                }
                let color_var = if material.is_empty() {
                    0
                } else if MATERIALS.category(material) == MaterialCategory::Gas {
                    gas_paint_lifetime(material, seed, x, y, frame)
                } else {
                    positional_rand(seed, x, y, frame) as u8
                };
                self.set(x as usize, y as usize, material, color_var);
            }
        }
    }

    /// GPU texture satır 0 = görüntü üstü = sim `y = CHUNK_SIZE-1` (Y-yukarı).
    pub fn write_rgba(&self, out: &mut [u8]) {
        debug_assert_eq!(out.len(), CHUNK_CELLS * 4);
        self.write_rgba_rect(0, 0, CHUNK_SIZE - 1, CHUNK_SIZE - 1, out);
    }

    /// `out` satır-major, genişlik `(max_x - min_x + 1)`.
    pub fn write_rgba_rect(
        &self,
        min_x: usize,
        min_y: usize,
        max_x: usize,
        max_y: usize,
        out: &mut [u8],
    ) {
        let w = max_x - min_x + 1;
        let h = max_y - min_y + 1;
        debug_assert_eq!(out.len(), w * h * 4);
        for row in 0..h {
            let sim_y = min_y + row;
            for dx in 0..w {
                let x = min_x + dx;
                let i = Self::index(x, sim_y);
                let px = crate::color::cell_rgba(self.materials[i], self.color_var[i]);
                let dst = (row * w + dx) * 4;
                out[dst..dst + 4].copy_from_slice(&px);
            }
        }
    }

    /// Tam chunk buffer'ına dirty rect bölgesini yazar (GPU sub-upload için).
    pub fn write_rgba_rect_into_chunk(
        &self,
        min_x: usize,
        min_y: usize,
        max_x: usize,
        max_y: usize,
        chunk_buf: &mut [u8],
    ) {
        debug_assert_eq!(chunk_buf.len(), CHUNK_CELLS * 4);
        for sim_y in min_y..=max_y {
            let tex_y = CHUNK_SIZE - 1 - sim_y;
            for x in min_x..=max_x {
                let i = Self::index(x, sim_y);
                let px = crate::color::cell_rgba(self.materials[i], self.color_var[i]);
                let o = (tex_y * CHUNK_SIZE + x) * 4;
                chunk_buf[o..o + 4].copy_from_slice(&px);
            }
        }
    }

    /// GPU tamponu (Y-flip'li) ile hücre RGBA'sı kaç pikselde ayrılıyor.
    pub fn rgba_mismatch_count(&self, chunk_buf: &[u8]) -> u32 {
        debug_assert_eq!(chunk_buf.len(), CHUNK_CELLS * 4);
        if chunk_buf.len() != CHUNK_CELLS * 4 {
            return u32::MAX;
        }
        let mut n = 0u32;
        for sim_y in 0..CHUNK_SIZE {
            let tex_y = CHUNK_SIZE - 1 - sim_y;
            for x in 0..CHUNK_SIZE {
                let i = Self::index(x, sim_y);
                let want = crate::color::cell_rgba(self.materials[i], self.color_var[i]);
                let o = (tex_y * CHUNK_SIZE + x) * 4;
                if chunk_buf[o..o + 4] != want {
                    n += 1;
                }
            }
        }
        n
    }

    pub fn is_powder(&self, x: usize, y: usize) -> bool {
        MATERIALS.is_powder(self.material(x, y))
    }
}

/// KARAR: gaz ömrüne küçük konumsal jitter — aynı anda sönme yok; 0 yazılmaz (set_cell doldurur).
/// Jitter ömrün 32/200'ü (duman 200 → 0..31, eski davranışla bit-bit aynı).
pub fn gas_paint_lifetime(material: MaterialId, seed: u64, x: i32, y: i32, frame: u32) -> u8 {
    let life = MATERIALS.lifetime(material).max(1);
    let span = (u64::from(life) * 32 / 200).max(1);
    let jitter = (positional_rand(seed, x, y, frame) % span) as u8;
    life.saturating_sub(jitter).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::{SAND, SMOKE, STONE, WATER};

    #[test]
    fn occupied_bit_tracks_set() {
        let mut c = Chunk::new();
        assert!(c.row_unoccupied(10));
        c.set(70, 10, SAND, 1);
        assert!(!c.row_unoccupied(10));
        assert_ne!(c.occupied_word(10, 1), 0);
        assert_eq!(c.occupied_count(), 1);
        c.set(70, 10, EMPTY, 0);
        assert!(c.row_unoccupied(10));
        assert_eq!(c.occupied_count(), 0);
    }

    #[test]
    fn category_bitplanes_track_liquid_and_gas() {
        let mut c = Chunk::new();
        c.set(3, 5, WATER, 0);
        assert!(c.span_needs_sim(5, 0, 10));
        assert!(c.row_has_fluid(5));
        assert!(c.bit_mobile(3, 5));
        c.set(3, 5, SMOKE, 1);
        assert!(c.row_has_fluid(5));
        c.set(3, 5, SAND, 0);
        assert!(c.bit_mobile(3, 5));
        assert!(!c.row_has_fluid(5));
        c.set(3, 5, STONE, 0);
        assert!(!c.bit_mobile(3, 5));
        assert!(!c.span_needs_sim(5, 0, 10));
    }

    #[test]
    fn paint_disk_radius_zero_is_one_cell() {
        let mut c = Chunk::new();
        c.paint_disk(5, 6, 0, STONE, 1, 0);
        assert_eq!(c.material(5, 6), STONE);
        assert_eq!(c.occupied_count(), 1);
    }

    #[test]
    fn paint_clips_bounds() {
        let mut c = Chunk::new();
        c.paint_disk(0, 0, 4, SAND, 1, 0);
        assert!(c.occupied_count() > 0);
        assert!(c.occupied_count() < 9 * 9);
    }

    #[test]
    fn rgba_into_chunk_zero_mismatch() {
        let mut c = Chunk::new();
        c.set(10, 20, SAND, 7);
        let mut buf = vec![0u8; CHUNK_CELLS * 4];
        c.write_rgba_rect_into_chunk(0, 0, CHUNK_SIZE - 1, CHUNK_SIZE - 1, &mut buf);
        assert_eq!(c.rgba_mismatch_count(&buf), 0);
    }
}
