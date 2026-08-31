//! Reaksiyon tablosu — şema veri, uygulama `sand_sim`'de.
//!
//! KARAR: satırlar statik; API `lookup(a,b)` simetrik. Oranlar tek yerde
//! oynanabilir sabit. Asit tüketimi (Acid→Empty) ayrı zar, sonsuz asit yok.

use crate::material::{MaterialId, ACID, EMPTY, OIL, SAND, SMOKE, STONE};

/// Acid + Stone → Acid + Smoke (düşük).
pub const ACID_STONE_P: u8 = 10;
/// Acid + Sand → Acid + Empty (biraz daha yüksek).
pub const ACID_SAND_P: u8 = 24;
/// Acid + Oil → Smoke + Smoke.
pub const ACID_OIL_P: u8 = 48;
/// Reaksiyon tutunca asidin Acid kalması durumunda Extra Empty zarı.
pub const ACID_CONSUME_P: u8 = 20;

/// `(asid_hücresi, diğer)` sonuçları — `lookup` asidi sola normalize eder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReactionRule {
    pub probability: u8,
    pub result_acid: MaterialId,
    pub result_other: MaterialId,
}

/// Komşuluk çifti. Asit yoksa `None`. Sıra: asit her zaman `result_acid`.
pub fn lookup(a: MaterialId, b: MaterialId) -> Option<(ReactionRule, bool)> {
    let (acid_first, other) = if a == ACID {
        (true, b)
    } else if b == ACID {
        (false, a)
    } else {
        return None;
    };
    let rule = if other == STONE {
        ReactionRule {
            probability: ACID_STONE_P,
            result_acid: ACID,
            result_other: SMOKE,
        }
    } else if other == SAND {
        ReactionRule {
            probability: ACID_SAND_P,
            result_acid: ACID,
            result_other: EMPTY,
        }
    } else if other == OIL {
        ReactionRule {
            probability: ACID_OIL_P,
            result_acid: SMOKE,
            result_other: SMOKE,
        }
    } else {
        return None;
    };
    Some((rule, acid_first))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_is_symmetric() {
        let (ab, ab_first) = lookup(ACID, STONE).unwrap();
        let (ba, ba_first) = lookup(STONE, ACID).unwrap();
        assert_eq!(ab, ba);
        assert!(ab_first);
        assert!(!ba_first);
        assert!(lookup(crate::material::WATER, SAND).is_none());
        assert!(lookup(ACID, ACID).is_none());
        assert!(lookup(ACID, crate::material::WATER).is_none());
    }
}
