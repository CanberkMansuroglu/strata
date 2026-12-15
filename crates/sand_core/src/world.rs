//! Sabit 16×8 chunk ızgarası (2048×1024 px). Dünya-piksel koordinatı tek gerçek adres.

use crate::chunk::{gas_paint_lifetime, Cell, Chunk, CHUNK_SIZE};
use crate::material::{MaterialCategory, MaterialId, MATERIALS, STONE};
use crate::rng::positional_rand;

pub const WORLD_CHUNKS_X: usize = 16;
pub const WORLD_CHUNKS_Y: usize = 8;
pub const WORLD_CHUNK_COUNT: usize = WORLD_CHUNKS_X * WORLD_CHUNKS_Y;
pub const WORLD_WIDTH: usize = WORLD_CHUNKS_X * CHUNK_SIZE;
pub const WORLD_HEIGHT: usize = WORLD_CHUNKS_Y * CHUNK_SIZE;

/// Chunk içi adresleme maskesi — `CHUNK_SIZE` 2^n olmalı.
pub const CHUNK_MASK: usize = CHUNK_SIZE - 1;
pub const CHUNK_SHIFT: u32 = CHUNK_SIZE.trailing_zeros();

/// Ardışık tick yazması olmayan chunk bu kadar tick sonra uyur.
pub const SLEEP_AFTER_TICKS: u8 = 4;

/// Bu tick yatay sıvı akışı (ilerlemesiz yazım) olan chunk'ın uyku eşiği.
///
/// KARAR (göl uykusu v2): eskiden yalnız-yatay akış 4 tick'te uyutuyordu;
/// hafif eğimli göl, taşıma yatayla sürerken donup eğik kalıyordu (baraj
/// yıkılması testi: fark 5 px'te uyku). Akış sürüyorsa uyku için bu kadar
/// ilerlemesiz tick gerekir. Momentumlu sıvı chunk'ı ≤128 tick'te geçer;
/// düz gölde kalan tek tük yüzey hücresi gidip gelse de göl yine uyur.
pub const LIQUID_SETTLE_TICKS: u8 = 160;

/// Sınır şeridine yazımda komşu uyandırma genişliği (px).
pub const BORDER_WAKE_PX: usize = 2;

/// Bu tick yazılan hücrelerin eksen hizalı kutusu.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DirtyRect {
    pub min_x: u8,
    pub min_y: u8,
    pub max_x: u8,
    pub max_y: u8,
    pub valid: bool,
}

impl DirtyRect {
    pub const INVALID: Self = Self {
        min_x: 0,
        min_y: 0,
        max_x: 0,
        max_y: 0,
        valid: false,
    };

    pub const FULL: Self = Self {
        min_x: 0,
        min_y: 0,
        max_x: CHUNK_SIZE as u8 - 1,
        max_y: CHUNK_SIZE as u8 - 1,
        valid: true,
    };

    pub fn include(&mut self, x: u8, y: u8) {
        if !self.valid {
            self.min_x = x;
            self.min_y = y;
            self.max_x = x;
            self.max_y = y;
            self.valid = true;
        } else {
            self.min_x = self.min_x.min(x);
            self.min_y = self.min_y.min(y);
            self.max_x = self.max_x.max(x);
            self.max_y = self.max_y.max(y);
        }
    }

    #[inline]
    pub fn contains(self, x: u8, y: u8) -> bool {
        self.valid && x >= self.min_x && x <= self.max_x && y >= self.min_y && y <= self.max_y
    }

    #[inline]
    pub fn is_full(self) -> bool {
        self.valid
            && self.min_x == 0
            && self.min_y == 0
            && self.max_x == CHUNK_SIZE as u8 - 1
            && self.max_y == CHUNK_SIZE as u8 - 1
    }

    /// Margolus 2×2 blok hizası + komşu okuma payı.
    pub fn block_aligned_expanded(&self) -> Self {
        if !self.valid {
            return Self::INVALID;
        }
        let min_x = self.min_x.saturating_sub(2) & !1;
        let min_y = self.min_y.saturating_sub(2) & !1;
        let max_x = self.max_x.saturating_add(3).min(CHUNK_SIZE as u8 - 1);
        let max_y = self.max_y.saturating_add(3).min(CHUNK_SIZE as u8 - 1);
        Self {
            min_x,
            min_y,
            max_x,
            max_y,
            valid: true,
        }
    }

    pub fn pixel_count(&self) -> u32 {
        if !self.valid {
            return 0;
        }
        u32::from(self.max_x - self.min_x + 1) * u32::from(self.max_y - self.min_y + 1)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChunkMeta {
    pub dirty: DirtyRect,
    pub sleep_ticks: u8,
    pub awake: bool,
    /// Tick başında sıfırlanır; `end_tick` idle sayacı. Quiesce yalanlamaz.
    pub wrote_this_tick: bool,
    /// Bu tick ilerlemesiz (yatay sıvı) yazım oldu mu.
    pub sloshed_this_tick: bool,
    /// Son yatay sıvı akışından bu yana geçen tick (doygun). `SLEEP_AFTER_TICKS`'ten
    /// küçükse akış sürüyor sayılır ve uyku eşiği `LIQUID_SETTLE_TICKS` olur.
    pub slosh_quiet: u8,
    /// Her yazımda artar — GPU upload önbelleği için (dirty rect sınırları aynı kalabilir).
    pub dirty_gen: u32,
    /// Bu chunk'taki sıvı hücresi. 0 ise reaksiyon / dikiş genişlemesi atlanır.
    pub liquid_cells: u32,
    /// Bu chunk'taki gaz hücresi. 0 ise yaşlandırma taraması atlanır.
    pub gas_cells: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PixelWorld {
    pub chunks: Vec<Chunk>,
    pub meta: Vec<ChunkMeta>,
    pub seed: u64,
    pub tick: u32,
    /// Son `step` sırasında gezilen hücre (blok) sayısı — diagnostik.
    pub last_cells_visited: u64,
    /// Uyanık chunk indeksleri, `(cy,cx)` = artan `idx` sırası. Faz döngüsü bunu gezer.
    ///
    /// KARAR S3-workers: 128-meta taraması yerine worker listesi (S2 Şüphe 7).
    awake_list: Vec<u16>,
}

impl PixelWorld {
    pub fn new(seed: u64) -> Self {
        Self {
            chunks: (0..WORLD_CHUNK_COUNT).map(|_| Chunk::new()).collect(),
            meta: vec![ChunkMeta::default(); WORLD_CHUNK_COUNT],
            seed,
            tick: 0,
            last_cells_visited: 0,
            awake_list: Vec::new(),
        }
    }

    #[inline]
    pub fn chunk_index(cx: usize, cy: usize) -> usize {
        debug_assert!(cx < WORLD_CHUNKS_X && cy < WORLD_CHUNKS_Y);
        cy * WORLD_CHUNKS_X + cx
    }

    #[inline]
    pub fn in_bounds(wx: i32, wy: i32) -> bool {
        wx >= 0 && wy >= 0 && (wx as usize) < WORLD_WIDTH && (wy as usize) < WORLD_HEIGHT
    }

    #[inline]
    pub fn split(wx: i32, wy: i32) -> (usize, usize, usize, usize) {
        let ux = wx as usize;
        let uy = wy as usize;
        (
            ux >> CHUNK_SHIFT,
            uy >> CHUNK_SHIFT,
            ux & CHUNK_MASK,
            uy & CHUNK_MASK,
        )
    }

    /// Dünya dışı: kalıcı taş (okunur, yazılmaz).
    #[inline]
    pub fn oob_cell() -> Cell {
        Cell {
            material: STONE,
            flags: 0,
            color_var: 0,
        }
    }

    pub fn material(&self, wx: i32, wy: i32) -> MaterialId {
        if !Self::in_bounds(wx, wy) {
            return STONE;
        }
        let (cx, cy, lx, ly) = Self::split(wx, wy);
        self.chunks[Self::chunk_index(cx, cy)].material(lx, ly)
    }

    pub fn cell(&self, wx: i32, wy: i32) -> Cell {
        if !Self::in_bounds(wx, wy) {
            return Self::oob_cell();
        }
        let (cx, cy, lx, ly) = Self::split(wx, wy);
        self.chunks[Self::chunk_index(cx, cy)].cell(lx, ly)
    }

    /// Yazma başarılıysa `true`. Dünya dışına yazılmaz. Idle sayacını sıfırlar.
    pub fn set_cell(&mut self, wx: i32, wy: i32, cell: Cell) -> bool {
        self.write_cell(wx, wy, cell, true)
    }

    /// Yatay sıvı slosh: hücre+dirty güncellenir, idle sayacı artmaya devam eder.
    ///
    /// KARAR S1: düşme/çapraz/yoğunluk durunca yalnız yatay kalan göl 4 tick'te
    /// uyur (quiesce yüzey taraması yok). GPU/uyandırma hâlâ yazmayı görür.
    pub fn set_cell_no_progress(&mut self, wx: i32, wy: i32, cell: Cell) -> bool {
        self.write_cell(wx, wy, cell, false)
    }

    fn write_cell(&mut self, wx: i32, wy: i32, cell: Cell, progress: bool) -> bool {
        if !Self::in_bounds(wx, wy) {
            return false;
        }
        let (cx, cy, lx, ly) = Self::split(wx, wy);
        let idx = Self::chunk_index(cx, cy);
        let old = self.chunks[idx].material(lx, ly);
        let was_liquid = MATERIALS.is_liquid(old);
        let now_liquid = MATERIALS.is_liquid(cell.material);
        let was_gas = MATERIALS.is_gas(old);
        let now_gas = MATERIALS.is_gas(cell.material);
        self.chunks[idx].set_cell(lx, ly, cell);
        if was_liquid != now_liquid {
            let n = &mut self.meta[idx].liquid_cells;
            if now_liquid {
                *n = n.saturating_add(1);
            } else {
                *n = n.saturating_sub(1);
            }
        }
        if was_gas != now_gas {
            let n = &mut self.meta[idx].gas_cells;
            if now_gas {
                *n = n.saturating_add(1);
            } else {
                *n = n.saturating_sub(1);
            }
        }
        self.note_write(cx, cy, lx, ly, progress);
        true
    }

    /// Tek uyandırma kapısı (asleep→awake).
    ///
    /// KARAR S1: her uyandırma buradan geçer. Asleep→awake `FLAG_MOVED` temizler.
    /// KARAR S3-wake: invalid dirty ⇒ FULL **yok**. Rect yazımdan / şerit halosundan
    /// gelir. Zaten uyanıksa no-op (`sleep_ticks` yazmadan `end_tick`'e bırakılır).
    fn wake_chunk_idx(&mut self, idx: usize) {
        if self.meta[idx].awake {
            return;
        }
        self.chunks[idx].clear_moved_flags();
        {
            let m = &mut self.meta[idx];
            m.awake = true;
            m.sleep_ticks = 0;
            m.slosh_quiet = u8::MAX;
        }
        self.register_awake(idx);
    }

    fn register_awake(&mut self, idx: usize) {
        let key = idx as u16;
        match self.awake_list.binary_search(&key) {
            Ok(_) => {}
            Err(pos) => self.awake_list.insert(pos, key),
        }
    }

    /// Faz döngüsü için uyanık chunk indeksleri (sıralı, deterministik).
    pub fn awake_chunk_indices(&self) -> &[u16] {
        &self.awake_list
    }

    pub fn set(&mut self, wx: i32, wy: i32, material: MaterialId, color_var: u8) -> bool {
        self.set_cell(
            wx,
            wy,
            Cell {
                material,
                flags: 0,
                color_var,
            },
        )
    }

    fn note_write(&mut self, cx: usize, cy: usize, lx: usize, ly: usize, progress: bool) {
        let idx = Self::chunk_index(cx, cy);
        self.wake_chunk_idx(idx);
        {
            let m = &mut self.meta[idx];
            if progress {
                m.wrote_this_tick = true;
            } else {
                m.sloshed_this_tick = true;
            }
            m.dirty_gen = m.dirty_gen.wrapping_add(1);
            m.dirty.include(lx as u8, ly as u8);
        }

        let near_left = lx < BORDER_WAKE_PX;
        let near_right = lx + BORDER_WAKE_PX >= CHUNK_SIZE;
        let near_bottom = ly < BORDER_WAKE_PX;
        let near_top = ly + BORDER_WAKE_PX >= CHUNK_SIZE;

        if near_left && cx > 0 {
            self.wake_neighbor_strip(
                cx - 1,
                cy,
                CHUNK_SIZE - BORDER_WAKE_PX,
                CHUNK_SIZE,
                ly,
                progress,
            );
        }
        if near_right && cx + 1 < WORLD_CHUNKS_X {
            self.wake_neighbor_strip(cx + 1, cy, 0, BORDER_WAKE_PX, ly, progress);
        }
        if near_bottom && cy > 0 {
            self.wake_neighbor_strip_y(
                cy - 1,
                cx,
                CHUNK_SIZE - BORDER_WAKE_PX,
                CHUNK_SIZE,
                lx,
                progress,
            );
        }
        if near_top && cy + 1 < WORLD_CHUNKS_Y {
            self.wake_neighbor_strip_y(cy + 1, cx, 0, BORDER_WAKE_PX, lx, progress);
        }
        // KARAR S1: köşe yazımı köşegen chunk'ı da uyandırır (Chebyshev).
        if near_left && near_bottom && cx > 0 && cy > 0 {
            self.wake_neighbor_rect(
                cx - 1,
                cy - 1,
                (CHUNK_SIZE - BORDER_WAKE_PX, CHUNK_SIZE),
                (CHUNK_SIZE - BORDER_WAKE_PX, CHUNK_SIZE),
                progress,
            );
        }
        if near_right && near_bottom && cx + 1 < WORLD_CHUNKS_X && cy > 0 {
            self.wake_neighbor_rect(
                cx + 1,
                cy - 1,
                (0, BORDER_WAKE_PX),
                (CHUNK_SIZE - BORDER_WAKE_PX, CHUNK_SIZE),
                progress,
            );
        }
        if near_left && near_top && cx > 0 && cy + 1 < WORLD_CHUNKS_Y {
            self.wake_neighbor_rect(
                cx - 1,
                cy + 1,
                (CHUNK_SIZE - BORDER_WAKE_PX, CHUNK_SIZE),
                (0, BORDER_WAKE_PX),
                progress,
            );
        }
        if near_right && near_top && cx + 1 < WORLD_CHUNKS_X && cy + 1 < WORLD_CHUNKS_Y {
            self.wake_neighbor_rect(
                cx + 1,
                cy + 1,
                (0, BORDER_WAKE_PX),
                (0, BORDER_WAKE_PX),
                progress,
            );
        }
    }

    fn wake_neighbor_strip(
        &mut self,
        cx: usize,
        cy: usize,
        x0: usize,
        x1: usize,
        ly: usize,
        progress: bool,
    ) {
        let y0 = ly.saturating_sub(BORDER_WAKE_PX - 1);
        let y1 = (ly + BORDER_WAKE_PX).min(CHUNK_SIZE);
        self.wake_neighbor_rect(cx, cy, (x0, x1.min(CHUNK_SIZE)), (y0, y1), progress);
    }

    fn wake_neighbor_strip_y(
        &mut self,
        cy: usize,
        cx: usize,
        y0: usize,
        y1: usize,
        lx: usize,
        progress: bool,
    ) {
        let x0 = lx.saturating_sub(BORDER_WAKE_PX - 1);
        let x1 = (lx + BORDER_WAKE_PX).min(CHUNK_SIZE);
        self.wake_neighbor_rect(cx, cy, (x0, x1), (y0, y1.min(CHUNK_SIZE)), progress);
    }

    fn wake_neighbor_rect(
        &mut self,
        cx: usize,
        cy: usize,
        (x0, x1): (usize, usize),
        (y0, y1): (usize, usize),
        progress: bool,
    ) {
        let idx = Self::chunk_index(cx, cy);
        self.wake_chunk_idx(idx);
        let m = &mut self.meta[idx];
        if progress {
            m.wrote_this_tick = true;
        }
        m.dirty_gen = m.dirty_gen.wrapping_add(1);
        if x0 < x1 && y0 < y1 {
            m.dirty.include(x0 as u8, y0 as u8);
            m.dirty.include((x1 - 1) as u8, (y1 - 1) as u8);
        }
    }

    /// Hücre yazmadan uyanık tut (bekleyen kimya). `dirty_gen` artmaz (görsel yok).
    ///
    /// KARAR S3-keep-awake: hücre dirty'ye dahil edilir — FULL yokken asit
    /// tarama kutusunun dışında kalamaz (audit 10.4).
    pub fn keep_awake_no_dirty(&mut self, wx: i32, wy: i32) {
        if !Self::in_bounds(wx, wy) {
            return;
        }
        let (cx, cy, lx, ly) = Self::split(wx, wy);
        let idx = Self::chunk_index(cx, cy);
        self.wake_chunk_idx(idx);
        let m = &mut self.meta[idx];
        m.wrote_this_tick = true;
        m.dirty.include(lx as u8, ly as u8);
    }

    /// Test/bench: uyanık tut ve idle sayacını sıfırla.
    pub fn wake_chunk(&mut self, cx: usize, cy: usize) {
        let idx = Self::chunk_index(cx, cy);
        self.wake_chunk_idx(idx);
        self.meta[idx].sleep_ticks = 0;
    }

    pub fn chunk_meta(&self, cx: usize, cy: usize) -> &ChunkMeta {
        &self.meta[Self::chunk_index(cx, cy)]
    }

    pub fn chunk_mut(&mut self, cx: usize, cy: usize) -> &mut Chunk {
        &mut self.chunks[Self::chunk_index(cx, cy)]
    }

    pub fn chunk(&self, cx: usize, cy: usize) -> &Chunk {
        &self.chunks[Self::chunk_index(cx, cy)]
    }

    pub fn awake_chunk_count(&self) -> usize {
        self.meta.iter().filter(|m| m.awake).count()
    }

    pub fn begin_tick(&mut self) {
        self.last_cells_visited = 0;
        for &idx in &self.awake_list {
            let idx = idx as usize;
            self.meta[idx].wrote_this_tick = false;
            self.meta[idx].sloshed_this_tick = false;
            if self.meta[idx].dirty.valid {
                let d = self.meta[idx].dirty;
                self.chunks[idx].clear_moved_flags_rect(
                    d.min_x as usize,
                    d.min_y as usize,
                    d.max_x as usize,
                    d.max_y as usize,
                );
            } else {
                self.chunks[idx].clear_moved_flags();
            }
        }
    }

    pub fn end_tick(&mut self) {
        // KARAR S1: idle = bu tick `wrote_this_tick` yok. Quiesce yok.
        // Uyurken FLAG_MOVED bu kapıda silinir (INV-A).
        // KARAR S3-sleep-hang: rect kaçırdığı askıyı uyku eşiğinde dirty'ye al
        // (INV-B). FULL yok; tarama bir sonraki tick'te o hücreye iner.
        let mut n = 0usize;
        for i in 0..self.awake_list.len() {
            let idx = self.awake_list[i] as usize;
            self.meta[idx].slosh_quiet = if self.meta[idx].sloshed_this_tick {
                0
            } else {
                self.meta[idx].slosh_quiet.saturating_add(1)
            };
            if self.meta[idx].wrote_this_tick {
                self.meta[idx].sleep_ticks = 0;
                self.awake_list[n] = self.awake_list[i];
                n += 1;
            } else if self.meta[idx].awake {
                self.meta[idx].sleep_ticks = self.meta[idx].sleep_ticks.saturating_add(1);
                let threshold = if self.meta[idx].slosh_quiet < SLEEP_AFTER_TICKS {
                    LIQUID_SETTLE_TICKS
                } else {
                    SLEEP_AFTER_TICKS
                };
                if self.meta[idx].sleep_ticks >= threshold {
                    if let Some((lx, ly)) = self.first_hanging_in_chunk(idx) {
                        self.meta[idx].sleep_ticks = 0;
                        self.meta[idx].dirty.include(lx, ly);
                        self.awake_list[n] = self.awake_list[i];
                        n += 1;
                    } else {
                        self.meta[idx].awake = false;
                        self.meta[idx].dirty = DirtyRect::INVALID;
                        self.chunks[idx].clear_moved_flags();
                    }
                } else {
                    self.awake_list[n] = self.awake_list[i];
                    n += 1;
                }
            }
        }
        self.awake_list.truncate(n);
    }

    /// INV-B adayı: `falls_down` ve altı boş. Bitplane ile boş satır atlanır.
    fn first_hanging_in_chunk(&self, idx: usize) -> Option<(u8, u8)> {
        let cx = idx % WORLD_CHUNKS_X;
        let cy = idx / WORLD_CHUNKS_X;
        let chunk = &self.chunks[idx];
        let base_x = cx * CHUNK_SIZE;
        let base_y = cy * CHUNK_SIZE;
        for ly in 0..CHUNK_SIZE {
            if !chunk.row_has_mobile(ly) {
                continue;
            }
            for lx in 0..CHUNK_SIZE {
                if !chunk.bit_mobile(lx, ly) {
                    continue;
                }
                if !MATERIALS.falls_down(chunk.material(lx, ly)) {
                    continue;
                }
                let wx = (base_x + lx) as i32;
                let wy = (base_y + ly) as i32;
                if self.material(wx, wy - 1).is_empty() {
                    return Some((lx as u8, ly as u8));
                }
            }
        }
        None
    }

    pub fn paint_disk(&mut self, cx: i32, cy: i32, radius: i32, material: MaterialId) {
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
                    gas_paint_lifetime(material, self.seed, x, y, self.tick)
                } else {
                    positional_rand(self.seed, x, y, self.tick) as u8
                };
                self.set(x, y, material, color_var);
            }
        }
    }

    /// KARAR: sand_gen yok — deterministik gömülü test sahnesi (M1 kabul testi).
    pub fn test_scene(seed: u64) -> Self {
        let mut world = Self::new(seed);
        for wx in 0..WORLD_WIDTH {
            for wy in 0..32 {
                let var = positional_rand(seed, wx as i32, wy, 0) as u8;
                world.set(wx as i32, wy, STONE, var);
            }
        }
        // Sütunlar
        for &(wx, h) in &[(200, 80), (500, 120), (900, 60), (1400, 100)] {
            for wy in 32..32 + h {
                world.set(wx, wy, STONE, 0);
            }
        }
        // Chunk sınırı x=128 üzerinde platform (akış testi)
        let boundary_x = CHUNK_SIZE as i32;
        for wx in boundary_x - 8..boundary_x + 24 {
            world.set(wx, 96, STONE, 0);
        }
        for wx in boundary_x - 4..boundary_x + 20 {
            world.set(wx, 128, STONE, 0);
        }
        // x=256 sınırında ikinci platform
        let boundary_x2 = CHUNK_SIZE as i32 * 2;
        for wx in boundary_x2 - 6..boundary_x2 + 18 {
            world.set(wx, 160, STONE, 0);
        }
        // Çanak (taş havuz) — varsayılan kamerada su/yağ deneyi. Kuru doğar (uyuma bozulmasın).
        let (bowl_x0, bowl_x1, bowl_y0, bowl_y1) = (990, 1060, 200, 242);
        for wx in bowl_x0..=bowl_x1 {
            world.set(wx, bowl_y0, STONE, 0);
            world.set(wx, bowl_y0 + 1, STONE, 0);
        }
        for wy in bowl_y0..=bowl_y1 {
            world.set(bowl_x0, wy, STONE, 0);
            world.set(bowl_x0 + 1, wy, STONE, 0);
            world.set(bowl_x1, wy, STONE, 0);
            world.set(bowl_x1 - 1, wy, STONE, 0);
        }
        // Başlangıçta yazılan chunk'lar uyanık; dirty rect yazımlardan gelir.
        // KARAR S3-scene: boş chunk'lar kapıdan geçmez (INV-C); hepsini awake=true
        // basmak FULL taraması üretmez artık, ama worker listesini de şişirirdi.
        world
    }

    /// Uyutma testi: tüm chunk'ları yapay uykuya al.
    pub fn force_sleep_all(&mut self) {
        for (chunk, m) in self.chunks.iter_mut().zip(self.meta.iter_mut()) {
            m.awake = false;
            m.sleep_ticks = SLEEP_AFTER_TICKS;
            m.dirty = DirtyRect::INVALID;
            m.wrote_this_tick = false;
            chunk.clear_moved_flags();
        }
        self.awake_list.clear();
    }

    /// Bench: tek chunk uyanık, geri kalan uyuyor.
    pub fn wake_only(&mut self, cx: usize, cy: usize) {
        self.force_sleep_all();
        self.wake_chunk(cx, cy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::SAND;

    #[test]
    fn split_uses_bit_mask() {
        let (cx, cy, lx, ly) = PixelWorld::split(128, 256);
        assert_eq!((cx, cy, lx, ly), (1, 2, 0, 0));
    }

    #[test]
    fn oob_reads_stone_writes_noop() {
        let mut w = PixelWorld::new(1);
        assert_eq!(w.material(-1, 0), STONE);
        assert!(!w.set(0, -1, SAND, 0));
        assert_eq!(w.cell(WORLD_WIDTH as i32, 0).material, STONE);
    }

    #[test]
    fn border_write_wakes_neighbor() {
        let mut w = PixelWorld::new(1);
        w.force_sleep_all();
        let bx = CHUNK_SIZE as i32 - 1;
        w.set(bx, 50, SAND, 0);
        assert!(w.chunk_meta(0, 0).awake);
        assert!(w.chunk_meta(1, 0).awake);
    }

    #[test]
    fn corner_write_wakes_diagonal_chunk() {
        let mut w = PixelWorld::new(1);
        w.force_sleep_all();
        let s = CHUNK_SIZE as i32;
        w.set(s - 1, s - 1, SAND, 0);
        assert!(w.chunk_meta(0, 0).awake);
        assert!(w.chunk_meta(1, 0).awake);
        assert!(w.chunk_meta(0, 1).awake);
        assert!(w.chunk_meta(1, 1).awake, "diagonal chunk must wake");
    }

    #[test]
    fn test_scene_has_boundary_platform() {
        let w = PixelWorld::test_scene(0);
        assert_eq!(w.material(CHUNK_SIZE as i32, 96), STONE);
        assert_eq!(w.material(CHUNK_SIZE as i32 * 2, 160), STONE);
        assert_eq!(w.material(1020, 200), STONE);
        assert!(w.material(1024, 220).is_empty());
    }

    #[test]
    fn dirty_gen_bumps_when_rect_bounds_unchanged() {
        let mut w = PixelWorld::new(1);
        w.set(10, 10, SAND, 0);
        let before = *w.chunk_meta(0, 0);
        w.set(10, 10, SAND, 1);
        let after = *w.chunk_meta(0, 0);
        assert_eq!(before.dirty, after.dirty);
        assert!(after.dirty_gen > before.dirty_gen);
    }

    #[test]
    fn wake_from_write_is_not_full() {
        let mut w = PixelWorld::new(1);
        w.force_sleep_all();
        w.set(10, 20, SAND, 0);
        let d = w.chunk_meta(0, 0).dirty;
        assert!(d.valid);
        assert!(d.contains(10, 20));
        assert!(!d.is_full(), "wake must not stamp FULL, got {d:?}");
        assert!(d.pixel_count() < 16);
        assert_eq!(w.awake_chunk_indices(), &[0]);
    }

    #[test]
    fn keep_awake_includes_cell_without_bumping_gen() {
        let mut w = PixelWorld::new(1);
        w.set(8, 8, SAND, 0);
        let gen = w.chunk_meta(0, 0).dirty_gen;
        w.keep_awake_no_dirty(40, 50);
        let m = w.chunk_meta(0, 0);
        assert!(m.dirty.contains(40, 50));
        assert_eq!(m.dirty_gen, gen);
        assert!(m.wrote_this_tick);
    }
}
