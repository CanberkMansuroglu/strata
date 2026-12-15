//! Pencere açmadan simülasyon kaydı: README GIF'i bundan üretilir.
//!
//! ```bash
//! cargo run --release -p sand_sim --example kayit -- kayit_kareler [tick_sayısı]
//! ffmpeg -framerate 30 -i kayit_kareler/%04d.ppm -vf "scale=iw*2:-1:flags=neighbor,split[a][b];[a]palettegen=max_colors=96[p];[b][p]paletteuse=dither=none" docs/strata.gif
//! ```
//!
//! Sahne: taş çanağa kum ve su dökülür, yağ suyun üstünde yüzer; eğik rampadan kum kayar; asit taş sütunu eritir ve
//! duman çıkarır. Her kare, `sand_core::color::cell_rgba` ile oyundakiyle aynı renklerle yazılır.
//! Aynı tohum her koşuda aynı kareleri verir.

use sand_core::{cell_rgba, MaterialId, PixelWorld, ACID, OIL, SAND, SMOKE, STONE, WATER};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

const W: i32 = 640;
const H: i32 = 360;
const TICKS: u32 = 900;
const HER_N_TICK: u32 = 3;
const ARKA: [u8; 3] = [18, 20, 26];

/// (başlangıç tick, bitiş tick, x, y, yarıçap, materyal)
const DOKULER: &[(u32, u32, i32, i32, i32, MaterialId)] = &[
    (0, 360, 210, 345, 2, SAND),
    (30, 560, 100, 345, 2, WATER),
    (420, 640, 130, 345, 2, OIL),
    (0, 420, 330, 345, 2, SAND),
    (240, 720, 545, 345, 2, ACID),
    (0, 900, 615, 40, 2, SMOKE),
];

fn tas_dikdortgen(w: &mut PixelWorld, x0: i32, y0: i32, x1: i32, y1: i32) {
    for x in x0..=x1 {
        for y in y0..=y1 {
            w.set(x, y, STONE, ((x * 7 + y * 13) & 31) as u8);
        }
    }
}

fn sahne(seed: u64) -> PixelWorld {
    let mut w = PixelWorld::new(seed);
    tas_dikdortgen(&mut w, 0, 0, W - 1, 20); // zemin
    tas_dikdortgen(&mut w, 50, 21, 260, 28); // çanak tabanı
    tas_dikdortgen(&mut w, 50, 21, 58, 150); // çanak sol duvar
    tas_dikdortgen(&mut w, 252, 21, 260, 130); // çanak sağ duvar
    for i in 0..140 {
        // eğik rampa
        let (x, y) = (300 + i, 260 - i * 6 / 10);
        tas_dikdortgen(&mut w, x, y, x, y + 4);
    }
    tas_dikdortgen(&mut w, 520, 21, 570, 190); // asidin eriteceği sütun
    w
}

fn kare_yaz(w: &PixelWorld, yol: &PathBuf) {
    let mut v = Vec::with_capacity((W * H * 3) as usize + 32);
    write!(v, "P6\n{W} {H}\n255\n").unwrap();
    for sy in 0..H {
        let wy = H - 1 - sy; // dünyada y yukarı
        for x in 0..W {
            let c = w.cell(x, wy);
            let [r, g, b, a] = cell_rgba(c.material, c.color_var);
            if a == 0 {
                v.extend_from_slice(&ARKA);
            } else {
                v.extend_from_slice(&[r, g, b]);
            }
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
    let mut w = sahne(7);
    let ticks: u32 = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(TICKS);
    let mut kare = 0;
    for t in 0..ticks {
        for &(bas, son, x, y, r, m) in DOKULER {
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
    println!("{kare} kare → {}", klasor.display());
}
