//! Hazır deney sahneleri: oyun, tarayıcı sandbox'ı ve kayıt örneği aynı sahneleri kullanır.
//!
//! Sahne yalnız dünyayı kurar (taş, odun, su …); deterministiktir, aynı tohum
//! aynı sahneyi verir. Koordinatlar dünya pikseli, y yukarı; hepsi
//! `VIEW_W × VIEW_H`'lik sol-alt görünüm içinde kalır.

use sand_core::{
    positional_rand, MaterialId, PixelWorld, ICE, LAVA, OIL, SAND, STONE, WATER, WOOD,
};

/// Sahnelerin tasarlandığı görünüm (oyunun 640×360 iç çözünürlüğü).
pub const VIEW_W: i32 = 640;
pub const VIEW_H: i32 = 360;

/// Sahne listesi: (ad, kısa açıklama).
pub const SCENES: [(&str, &str); 4] = [
    ("Boş kutu", "Taş zemin ve duvarlar; her şeyi kendin dök."),
    (
        "Göl",
        "Çanaktaki su, kum tepesi ve yağ; suyun düzleşmesini izle.",
    ),
    (
        "Orman yangını",
        "Sık ağaçlar, odun zemin ve yağ birikintisi; ateşi soldan ver.",
    ),
    (
        "Volkan",
        "Lav dağın yamaçlarından göle akar: taş kabuk ve buhar.",
    ),
];

fn fill(w: &mut PixelWorld, x0: i32, y0: i32, x1: i32, y1: i32, id: MaterialId) {
    for x in x0.max(0)..=x1 {
        for y in y0.max(0)..=y1 {
            let var = positional_rand(w.seed, x, y, 0) as u8;
            w.set(x, y, id, var);
        }
    }
}

fn frame(w: &mut PixelWorld) {
    fill(w, 0, 0, VIEW_W - 1, 11, STONE);
    fill(w, 0, 0, 5, VIEW_H - 1, STONE);
    fill(w, VIEW_W - 6, 0, VIEW_W - 1, VIEW_H - 1, STONE);
}

fn tree(w: &mut PixelWorld, x: i32, ground: i32, height: i32) {
    fill(w, x - 2, ground, x + 2, ground + height, WOOD);
    let top = ground + height;
    for (dy, half) in [(0, 18), (6, 14), (12, 10), (18, 6)] {
        fill(w, x - half, top + dy, x + half, top + dy + 3, WOOD);
    }
}

/// Sahneyi `seed` ile kurar. Bilinmeyen indeks boş kutu verir.
pub fn build(index: usize, seed: u64) -> PixelWorld {
    let mut w = PixelWorld::new(seed);
    frame(&mut w);
    match index {
        1 => {
            // Çanak: taş, içinde su; yanında kum tepesi, üstte yağ.
            fill(&mut w, 60, 12, 380, 20, STONE);
            fill(&mut w, 60, 12, 68, 150, STONE);
            fill(&mut w, 372, 12, 380, 120, STONE);
            fill(&mut w, 69, 21, 200, 90, WATER);
            for i in 0..60i32 {
                fill(
                    &mut w,
                    230 + i,
                    21,
                    230 + i,
                    21 + (60 - (i - 30).abs()),
                    SAND,
                );
            }
            fill(&mut w, 69, 91, 150, 96, OIL);
            // Eğik rampa ve üstünde kum.
            for i in 0..140 {
                fill(
                    &mut w,
                    430 + i,
                    250 - i * 6 / 10,
                    430 + i,
                    254 - i * 6 / 10,
                    STONE,
                );
            }
            fill(&mut w, 440, 256, 470, 290, SAND);
        }
        2 => {
            // Kuru odun zemin: ateş ağaçtan ağaca bununla da yürür.
            fill(&mut w, 30, 12, 450, 15, WOOD);
            for (x, h) in [
                (55, 70),
                (100, 95),
                (145, 60),
                (190, 85),
                (235, 75),
                (280, 100),
                (325, 65),
                (370, 90),
                (415, 70),
            ] {
                tree(&mut w, x, 16, h);
            }
            // Yağ birikintisi ve odun köprü.
            fill(&mut w, 470, 12, 476, 60, STONE);
            fill(&mut w, 600, 12, 606, 60, STONE);
            fill(&mut w, 477, 12, 599, 40, OIL);
            fill(&mut w, 450, 100, 606, 105, WOOD);
        }
        3 => {
            // Dağ: taş üçgen, içi lavla dolu; lav yamaçlardan taşar.
            for i in 0..200i32 {
                let h = 230 - (i - 100).abs() * 2;
                fill(&mut w, 120 + i, 12, 120 + i, 12 + h.max(0), STONE);
            }
            // İçi tepeye kadar lav: tepeden taşıp iki yamaçtan iner.
            fill(&mut w, 190, 60, 250, 248, LAVA);
            // Göl ve buz kütlesi.
            fill(&mut w, 330, 12, 620, 22, STONE);
            fill(&mut w, 360, 23, 600, 70, WATER);
            fill(&mut w, 470, 71, 520, 120, ICE);
        }
        _ => {}
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenes_are_deterministic_and_fit_view() {
        for i in 0..SCENES.len() {
            let a = build(i, 7);
            assert_eq!(a, build(i, 7), "sahne {i} deterministik");
            for x in VIEW_W..VIEW_W + 4 {
                for y in 0..VIEW_H {
                    assert!(
                        a.material(x, y).is_empty(),
                        "sahne {i} görünüm dışına taşmasın"
                    );
                }
            }
        }
    }

    #[test]
    fn scenes_run_without_panic() {
        for i in 0..SCENES.len() {
            let mut w = build(i, 3);
            for _ in 0..120 {
                crate::step(&mut w);
            }
        }
    }
}
