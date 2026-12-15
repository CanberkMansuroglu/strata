//! Pencere açmadan simülasyon kaydı: README GIF'i bundan üretilir.
//!
//! ```bash
//! cargo run --release -p sand_sim --example kayit -- kareler
//! ffmpeg -framerate 30 -i kareler/%04d.ppm -vf "split[a][b];[a]palettegen=max_colors=96:stats_mode=diff[p];[b][p]paletteuse=dither=none:diff_mode=rectangle" docs/strata.gif
//! ```
//!
//! Üç hazır sahne (`sand_sim::scenes`) art arda: gölde akan su, orman yangını,
//! volkan. Her kare, `sand_core::cell_rgba` ile oyundakiyle aynı renklerle yazılır.
//! Aynı tohum her koşuda aynı kareleri verir.

use sand_core::{cell_rgba, MaterialId, PixelWorld, FIRE, WATER};
use sand_sim::scenes::{self, VIEW_H, VIEW_W};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const HER_N_TICK: u32 = 2;
const ARKA: [u8; 3] = [18, 20, 26];

/// Döküm: (başlangıç tick, bitiş tick, x, y, yarıçap, materyal).
type Dokum = (u32, u32, i32, i32, i32, MaterialId);

/// (sahne, tick sayısı, dökümler)
const PLAN: &[(usize, u32, &[Dokum])] = &[
    (1, 260, &[(0, 160, 300, 330, 3, WATER)]),
    (2, 420, &[(0, 12, 40, 18, 5, FIRE)]),
    (3, 360, &[]),
];

fn kare_yaz(w: &PixelWorld, yol: &Path) {
    let mut v = Vec::with_capacity((VIEW_W * VIEW_H * 3) as usize + 32);
    write!(v, "P6\n{VIEW_W} {VIEW_H}\n255\n").unwrap();
    for sy in 0..VIEW_H {
        let wy = VIEW_H - 1 - sy; // dünyada y yukarı
        for x in 0..VIEW_W {
            let c = w.cell(x, wy);
            let [r, g, b, a] = cell_rgba(c.material, c.color_var);
            v.extend_from_slice(&if a == 0 { ARKA } else { [r, g, b] });
        }
    }
    fs::write(yol, v).unwrap();
}

fn main() {
    let klasor = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "kayit_kareler".into()),
    );
    fs::create_dir_all(&klasor).unwrap();
    let mut kare = 0;
    for &(sahne, ticks, dokumler) in PLAN {
        let mut w = scenes::build(sahne, 7);
        for t in 0..ticks {
            for &(bas, son, x, y, r, m) in dokumler {
                if (bas..son).contains(&t) {
                    w.paint_disk(x, y, r, m);
                }
            }
            sand_sim::step(&mut w);
            if t % HER_N_TICK == 0 {
                kare_yaz(&w, &klasor.join(format!("{kare:04}.ppm")));
                kare += 1;
            }
        }
    }
    println!("{kare} kare → {}", klasor.display());
}
