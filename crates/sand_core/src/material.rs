//! Materyal kimliği ve statik tablo.
//!
//! Tablo ileride veri dosyasından yüklenecek şekilde alanlara sahip; satırlar
//! M1'de kodda sabit. Yeni materyal = yeni satır.

use std::sync::LazyLock;

/// Yeni materyal = tabloda yeni satır; kimlik tek bayt.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
#[repr(transparent)]
pub struct MaterialId(pub u8);

pub const EMPTY: MaterialId = MaterialId(0);
pub const SAND: MaterialId = MaterialId(1);
pub const STONE: MaterialId = MaterialId(2);
pub const WATER: MaterialId = MaterialId(3);
pub const OIL: MaterialId = MaterialId(4);
pub const ACID: MaterialId = MaterialId(5);
pub const SMOKE: MaterialId = MaterialId(6);

/// KARAR (gaz lifetime): hücreye yeni bayt eklemiyoruz. Smoke `color_var`
/// kalan tick sayısıdır (0 yazımı = tam ömür, `Chunk::set_cell` doldurur).
/// Render gazda bu baytı solma olarak okur; doku hash'i değil.
pub const SMOKE_LIFETIME: u8 = 200;

impl MaterialId {
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == EMPTY.0
    }
}

/// Mimari karar §4.2 kategorileri.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MaterialCategory {
    Empty,
    Powder,
    Liquid,
    Gas,
    Solid,
    Energy,
}

/// Tek materyal satırı. Şema veri-dosyası yüklemesine hazır (alanlar sabit).
#[derive(Clone, Copy, Debug)]
pub struct MaterialDef {
    pub id: MaterialId,
    pub category: MaterialCategory,
    pub base_color: [u8; 3],
    /// Parlaklık varyasyonu yarı-genliği (M0: 16 → ±16).
    pub color_amp: u8,
    pub density: u8,
    pub hardness: u8,
    /// Yatay yayılma isteği; 0 = yok, 255 ≈ her fırsatta kay.
    pub dispersion: u8,
}

/// 256 yuvalı tablo — veri dosyası yüklemesi için yer.
#[derive(Clone, Debug)]
pub struct MaterialTable {
    defs: [Option<MaterialDef>; 256],
}

impl MaterialTable {
    pub fn builtin() -> Self {
        let mut defs = [None; 256];
        defs[EMPTY.0 as usize] = Some(MaterialDef {
            id: EMPTY,
            category: MaterialCategory::Empty,
            base_color: [0, 0, 0],
            color_amp: 0,
            density: 0,
            hardness: 0,
            dispersion: 0,
        });
        defs[SAND.0 as usize] = Some(MaterialDef {
            id: SAND,
            category: MaterialCategory::Powder,
            base_color: [210, 170, 80],
            color_amp: 16,
            density: 50,
            hardness: 20,
            dispersion: 0,
        });
        defs[STONE.0 as usize] = Some(MaterialDef {
            id: STONE,
            category: MaterialCategory::Solid,
            base_color: [90, 94, 100],
            color_amp: 16,
            density: 80,
            hardness: 200,
            dispersion: 0,
        });
        defs[WATER.0 as usize] = Some(MaterialDef {
            id: WATER,
            category: MaterialCategory::Liquid,
            base_color: [46, 110, 186],
            color_amp: 12,
            density: 40,
            hardness: 0,
            dispersion: 255,
        });
        defs[OIL.0 as usize] = Some(MaterialDef {
            id: OIL,
            category: MaterialCategory::Liquid,
            base_color: [92, 64, 28],
            color_amp: 10,
            density: 24,
            hardness: 0,
            dispersion: 160,
        });
        defs[ACID.0 as usize] = Some(MaterialDef {
            id: ACID,
            category: MaterialCategory::Liquid,
            base_color: [110, 196, 54],
            color_amp: 14,
            density: 40,
            hardness: 0,
            dispersion: 230,
        });
        defs[SMOKE.0 as usize] = Some(MaterialDef {
            id: SMOKE,
            category: MaterialCategory::Gas,
            base_color: [168, 170, 176],
            color_amp: 8,
            density: 8,
            hardness: 0,
            dispersion: 200,
        });
        Self { defs }
    }

    #[inline]
    pub fn get(&self, id: MaterialId) -> &MaterialDef {
        self.defs[id.0 as usize]
            .as_ref()
            .expect("unknown MaterialId")
    }

    #[inline]
    pub fn category(&self, id: MaterialId) -> MaterialCategory {
        self.get(id).category
    }

    #[inline]
    pub fn density(&self, id: MaterialId) -> u8 {
        self.get(id).density
    }

    #[inline]
    pub fn dispersion(&self, id: MaterialId) -> u8 {
        self.get(id).dispersion
    }

    #[inline]
    pub fn is_powder(&self, id: MaterialId) -> bool {
        self.category(id) == MaterialCategory::Powder
    }

    #[inline]
    pub fn is_liquid(&self, id: MaterialId) -> bool {
        self.category(id) == MaterialCategory::Liquid
    }

    #[inline]
    pub fn is_gas(&self, id: MaterialId) -> bool {
        self.category(id) == MaterialCategory::Gas
    }

    #[inline]
    pub fn is_solid(&self, id: MaterialId) -> bool {
        self.category(id) == MaterialCategory::Solid
    }

    /// Yerçekimi aşağı (toz + sıvı).
    #[inline]
    pub fn falls_down(&self, id: MaterialId) -> bool {
        matches!(
            self.category(id),
            MaterialCategory::Powder | MaterialCategory::Liquid
        )
    }

    /// Yoğunluk yer değiştirmesinde itilebilir (katı ve boş değil).
    #[inline]
    pub fn is_displaceable(&self, id: MaterialId) -> bool {
        !id.is_empty() && !self.is_solid(id)
    }

    /// Blok-CA'nın işlemesi gereken aktör (toz / sıvı / gaz).
    #[inline]
    pub fn needs_sim(&self, id: MaterialId) -> bool {
        matches!(
            self.category(id),
            MaterialCategory::Powder | MaterialCategory::Liquid | MaterialCategory::Gas
        )
    }
}

pub static MATERIALS: LazyLock<MaterialTable> = LazyLock::new(MaterialTable::builtin);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_ids_are_stable() {
        assert_eq!(EMPTY.0, 0);
        assert_eq!(SAND.0, 1);
        assert_eq!(STONE.0, 2);
        assert_eq!(WATER.0, 3);
        assert_eq!(OIL.0, 4);
        assert_eq!(ACID.0, 5);
        assert_eq!(SMOKE.0, 6);
        assert_eq!(MATERIALS.category(SAND), MaterialCategory::Powder);
        assert_eq!(MATERIALS.category(STONE), MaterialCategory::Solid);
        assert_eq!(MATERIALS.category(WATER), MaterialCategory::Liquid);
        assert_eq!(MATERIALS.category(OIL), MaterialCategory::Liquid);
        assert_eq!(MATERIALS.category(ACID), MaterialCategory::Liquid);
        assert_eq!(MATERIALS.category(SMOKE), MaterialCategory::Gas);
        assert!(MATERIALS.density(OIL) < MATERIALS.density(WATER));
        assert!(MATERIALS.density(WATER) < MATERIALS.density(SAND));
        assert!(MATERIALS.dispersion(WATER) > MATERIALS.dispersion(OIL));
        assert!(MATERIALS.needs_sim(WATER));
        assert!(!MATERIALS.needs_sim(STONE));
    }
}
