# strata

2D pixel-art falling-sand motoru (Noita ailesi), Rust ile. Kum, taş, su, yağ, asit ve duman hücre hücre simüle edilir; asit taşı, kumu ve yağı eritip duman çıkarır. Dünya 128×128'lik chunk'lara bölünür, hareketsiz chunk'lar uyur ve hiç iş yapmaz. Aynı tohum her zaman aynı dünyayı verir. Oyun tarafı Bevy ile çizilir.

![Taş çanağa kum, su ve yağ dökülüyor, eğik rampada kum yığılıyor, asit taş sütunu eritip duman çıkarıyor](docs/strata.gif)

<sub>Gerçek simülasyon çıktısı: `cargo run --release -p sand_sim --example kayit` ile pencere açmadan kaydedildi; oyundakiyle aynı motor ve aynı renkler. 1,5 kat hızlı oynatılıyor.</sub>

Tek thread'de, yarım chunk'ı dolduran düşen kum için bir tick yaklaşık 41 µs sürüyor; 60 Hz'in 16,6 ms'lik bütçesinin çok altında. Ölçümler aşağıda.

## İndir

```bash
git clone https://github.com/CanberkMansuroglu/strata.git
cd strata
```

Hazır derlenmiş sürüm yok; Rust (stable) ile kaynaktan derlenir. Linux'ta Bevy'nin istediği sistem kütüphaneleri gerekir (Ubuntu/Debian):

```bash
sudo apt install pkg-config libwayland-dev libasound2-dev libudev-dev libxkbcommon-dev
```

macOS ve Windows'ta ek bir şey gerekmez.

## Dene

```bash
cargo run --release -p game
```

- **WASD / ok tuşları:** kamera (300 px/sn)
- **1..6:** Sand, Stone, Water, Oil, Acid, Smoke
- Sol tık: seçili materyal
- Sağ tık: taş (kısayol)
- Orta tık veya Shift+sol: silgi
- Pencere başlığı: FPS · seçili materyal · uyanık/toplam chunk · tick başına gezilen hücre
- Varsayılan kamerada taş çanak (su/yağ deneyi)
- Pencereyi boyutlandırınca dünya 640×360 tam sayı ölçek + letterbox ile kalır
- `STRATA_THREADS=1` (veya N): simülasyon thread sayısı; varsayılan `available_parallelism`. Küçük faz (<256 blok) üretimde seri kalır.

Pencere açmadan, motoru kayda almak için (yukarıdaki GIF böyle üretildi):

```bash
cargo run --release -p sand_sim --example kayit -- kareler
ffmpeg -framerate 30 -i kareler/%04d.ppm -vf "split[a][b];[a]palettegen=max_colors=64:stats_mode=diff[p];[b][p]paletteuse=dither=none:diff_mode=rectangle" strata.gif
```

## Kullan

Motor Bevy'ye bağlı değil: `sand_core` (dünya, chunk, materyal) ve `sand_sim` (simülasyon) yalnız `rayon` kullanır. Kendi projende:

```toml
[dependencies]
sand_core = { git = "https://github.com/CanberkMansuroglu/strata" }
sand_sim = { git = "https://github.com/CanberkMansuroglu/strata" }
```

```rust
use sand_core::{cell_rgba, PixelWorld, SAND, STONE};

let mut dunya = PixelWorld::new(7); // aynı tohum → aynı dünya
for x in 0..640 {
    dunya.set(x, 0, STONE, 0); // zemin; y yukarı doğru artar
}
dunya.paint_disk(320, 200, 6, SAND);
for _ in 0..300 {
    sand_sim::step(&mut dunya); // 1 tick = 1/60 sn
}
let c = dunya.cell(320, 1);
let [r, g, b, a] = cell_rgba(c.material, c.color_var); // çizim için renk
```

Tam örnek: [`crates/sand_sim/examples/kayit.rs`](crates/sand_sim/examples/kayit.rs).

## Bilinen sınırlar

- Sıvı her tick en fazla 1 hücre yana kayar (Margolus bloklarında çok hücreli sıçrama yok; bkz. `crates/sand_sim/src/rules.rs`). Küçük havuzlar birkaç saniyede düzleşir, ama geniş bir su kütlesinin düzleşmesi onlarca saniye sürebilir.
- `sand_body` (piksel ↔ katı cisim köprüsü) henüz iskelet.

## Geliştirme

```bash
cargo test
cargo clippy -- -D warnings
cargo bench
```

Uyku/uyanma bekçileri (`sand_sim`):

```bash
# varsayılan: 512 adımlık probe'lu fuzz + INV-A/B
cargo test -p sand_sim --test sleep_wake_invariants

# uzun fuzz (2048 tick)
cargo test -p sand_sim --test sleep_wake_invariants -- --ignored --nocapture
```

`debug_assertions` altında her `step` sonunda INV-A (`FLAG_MOVED` uyuyan chunk'ta yok)
ve INV-B (askıda toz/sıvı) patlar.

## Bench (release, criterion 0.8)

Tek thread, Apple Silicon (S4, bu makine):

| Bench | median | Not |
|---|---|---|
| `tick_half_chunk_falling_sand` | **~41 µs** | S3 skip + S4 coord/sort. S2 ~585 µs; M0 ~66, Dilim 3 ~290 |
| `tick_settled_world` (16×8, tümü uyuyor) | **~22 µs** | Uyuyan dünya rayon'a iş atmaz |
| `tick_one_active_chunk` (1 aktif, 127 uyuyor) | **~43 µs** | |
| `tick_water_basin_settling` | **~53 µs** | Çanağa dökülen su |
| `tick_settled_lake` | **~21 µs** | Düzleşmiş+uyumuş göl |
| `positional_rand` (128×128 hash) | **12.0 µs** | M0 |

Faz-içi rayon (`tick_*_threads`, açık `par_iter`, eşik yok):

| Threads | half_chunk | water_basin | Not |
|---|---|---|---|
| 1 | ~43 µs | ~56 µs | seri |
| 2 | ~61 µs | ~74 µs | S3 sonrası iş küçük; havuz maliyeti > kazanç |
| 4 | ~89 µs | ~85 µs | doyma / anti-ölçek |
| 8 | ~165 µs | ~170 µs | |

60 Hz bütçesi 16.6 ms; yerleşmiş dünya / göl tick'i ihmal edilebilir.

## Dilim 2.1 — stabilizasyon

- Simülasyon `sand_sim::advance_timestep` ile akümülatörlü 60 tick/sn; frame başına max 1 telafi tick.
- Regresyon: chunk dikişi (x=127/128), `dirty_gen` upload önbelleği.

## Lisans

[MIT](LICENSE-MIT) veya [Apache-2.0](LICENSE-APACHE), hangisini istersen.
