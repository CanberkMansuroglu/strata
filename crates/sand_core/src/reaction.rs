//! Reaksiyon tablosu — şema veri, uygulama `sand_sim`'de.
//!
//! KARAR: satırlar statik; API `lookup(a,b)` simetrik. Oranlar tek yerde
//! oynanabilir sabit (anayasa §4.2: "reaksiyonlar veri tablosunda, kodda değil").
//! Her satırın bir *tepken* tarafı var (asit, ateş, lav): simülasyon yalnız
//! tepken hücreleri tarar ve N,E,S,W komşularına bakar.
//!
//! KARAR (tükenme): tepken tutunca kendisi kalıyorsa ayrı bir zarla `spent`'e
//! döner (asit → boş, lav → taş). Sonsuz asit / sonsuz lav yok.

use crate::material::{
    MaterialId, ACID, EMPTY, FIRE, ICE, LAVA, OIL, SAND, SMOKE, STEAM, STONE, WATER, WOOD,
};

/// Acid + Stone → Acid + Smoke (düşük).
pub const ACID_STONE_P: u8 = 10;
/// Acid + Sand → Acid + Empty (biraz daha yüksek).
pub const ACID_SAND_P: u8 = 24;
/// Acid + Oil → Smoke + Smoke.
pub const ACID_OIL_P: u8 = 48;
/// Reaksiyon tutunca asidin Acid kalması durumunda Extra Empty zarı.
pub const ACID_CONSUME_P: u8 = 20;
/// Lav bir şeyi tutuşturunca soğuyup taşa dönme zarı.
pub const LAVA_COOL_P: u8 = 12;

/// `(tepken_hücre, diğer)` sonuçları — `lookup` tepkeni sola normalize eder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReactionRule {
    pub probability: u8,
    /// Tepkenin yeni hâli.
    pub result_reactant: MaterialId,
    pub result_other: MaterialId,
}

/// Tablo satırı: (tepken, diğer, olasılık/256, tepken sonucu, diğer sonucu).
const RULES: &[(MaterialId, MaterialId, u8, MaterialId, MaterialId)] = &[
    (ACID, STONE, ACID_STONE_P, ACID, SMOKE),
    (ACID, SAND, ACID_SAND_P, ACID, EMPTY),
    (ACID, OIL, ACID_OIL_P, SMOKE, SMOKE),
    (ACID, WOOD, 24, ACID, EMPTY),
    (ACID, ICE, 32, ACID, WATER),
    // Ateş: odun ve yağ tutuşur, su ateşi söndürüp buhara döner, buz erir.
    (FIRE, WOOD, 110, FIRE, FIRE),
    (FIRE, OIL, 96, FIRE, FIRE),
    (FIRE, WATER, 128, EMPTY, STEAM),
    (FIRE, ICE, 96, EMPTY, WATER),
    // Lav: suyla taş+buhar, odun/yağı tutuşturur, buzu eritir.
    (LAVA, WATER, 96, STONE, STEAM),
    (LAVA, WOOD, 48, LAVA, FIRE),
    (LAVA, OIL, 96, LAVA, FIRE),
    (LAVA, ICE, 96, LAVA, WATER),
];

/// Taranacak tepken mi (asit / ateş / lav).
#[inline]
pub fn is_reactant(id: MaterialId) -> bool {
    id == ACID || id == FIRE || id == LAVA
}

/// Tepken kendisi kalınca tükenme: `(olasılık/256, yeni hâl)`.
#[inline]
pub fn spent(reactant: MaterialId) -> Option<(u8, MaterialId)> {
    if reactant == ACID {
        Some((ACID_CONSUME_P, EMPTY))
    } else if reactant == LAVA {
        Some((LAVA_COOL_P, STONE))
    } else {
        None
    }
}

fn find(reactant: MaterialId, other: MaterialId) -> Option<ReactionRule> {
    RULES
        .iter()
        .find(|r| r.0 == reactant && r.1 == other)
        .map(|r| ReactionRule {
            probability: r.2,
            result_reactant: r.3,
            result_other: r.4,
        })
}

/// Komşuluk çifti. Tepken yoksa ya da çift tabloda yoksa `None`.
/// `bool`: tepken `a` mı.
pub fn lookup(a: MaterialId, b: MaterialId) -> Option<(ReactionRule, bool)> {
    if is_reactant(a) {
        if let Some(rule) = find(a, b) {
            return Some((rule, true));
        }
    }
    if is_reactant(b) {
        if let Some(rule) = find(b, a) {
            return Some((rule, false));
        }
    }
    None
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

    #[test]
    fn every_rule_is_symmetric_and_reachable() {
        for r in RULES {
            assert!(is_reactant(r.0));
            let (fwd, first) = lookup(r.0, r.1).unwrap();
            let (rev, rev_first) = lookup(r.1, r.0).unwrap();
            assert_eq!(fwd, rev);
            assert!(first && !rev_first);
            assert!(fwd.probability > 0);
        }
    }

    #[test]
    fn fire_and_lava_chains() {
        assert_eq!(lookup(FIRE, WOOD).unwrap().0.result_other, FIRE);
        assert_eq!(lookup(WATER, LAVA).unwrap().0.result_reactant, STONE);
        assert_eq!(lookup(WATER, LAVA).unwrap().0.result_other, STEAM);
        assert!(lookup(FIRE, STONE).is_none(), "taş yanmaz");
        assert!(lookup(LAVA, STONE).is_none());
    }
}
