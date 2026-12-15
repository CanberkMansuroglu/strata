# strata

2D pixel-art falling-sand motoru (Noita ailesi), Rust ile. Dünya hücre hücre simüle edilir: kum yığılır, su ve yağ akıp düzleşir, ateş odunu yakar, lav suya değince taşa döner, buhar yükselip yağmur olarak geri yağar. Dünya 128×128'lik chunk'lara bölünür; hareket bitince chunk'lar uyur ve hiç iş yapmaz. Aynı tohum her zaman aynı dünyayı verir, thread sayısı sonucu değiştirmez. Oyun tarafı Bevy ile çizilir; motor ayrıca WebAssembly'ye derlenip tarayıcıda çalışır.

![Üç sahne: bir göle su dökülüp düzleşiyor, orman yangını ağaçtan ağaca yayılıyor, volkandan taşan lav göle inip buhar çıkarıyor](docs/strata.gif)

<sub>Gerçek simülasyon çıktısı: `cargo run --release -p sand_sim --example kayit` ile pencere açmadan kaydedildi; oyundakiyle aynı motor ve renkler. Sahneler `sand_sim::scenes`'tan.</sub>

## Materyaller

| Materyal | Davranış | Tepkime |
|---|---|---|
| Kum | Düşer, 45°'lik yığın yapar; sudan ağırdır, batar | Asitte erir |
| Taş | Sabit | Asit yavaşça eritir (duman çıkar) |
| Su | Akar, momentumla yayılıp düzleşir | Ateşi söndürür (buhar olur); lav onu taşa çevirir |
| Yağ | Sudan hafif, üstünde katman olur | Ateş ve lav tutuşturur; asitle dumana döner |
| Asit | Su gibi akar | Taş, kum, odun, yağ ve buzu eritir; zamanla tükenir |
| Duman | Yükselir, tavanda yayılır, söner | |
| Odun | Sabit | Ateş ve lavla yanar, asitte erir |
| Ateş | Yanan şeyin üstünde titreşerek yükselir, kısa ömürlü; ölünce çoğu dumana döner | Odun ve yağı tutuşturur, buzu eritir |
| Lav | Ağır ve ağır akan sıvı | Suyla taş + buhar; odun ve yağı tutuşturur, buzu eritir; bazen soğuyup taşa döner |
| Buhar | Yükselir; ömrü bitince bir kısmı yoğuşup yağmur olur | |
| Buz | Sabit | Ateşte, lavda ve asitte su olur |

Tepkimeler veri tablosunda durur ([`crates/sand_core/src/reaction.rs`](crates/sand_core/src/reaction.rs)): yeni bir tepkime bir satırdır.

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

**Tarayıcıda:** [canberkmansuroglu.github.io/strata](https://canberkmansuroglu.github.io/strata/). Kurulum gerekmez; motorun kendisi WebAssembly olarak çalışır. Kendin üretmek için:

```bash
rustup target add wasm32-unknown-unknown
tools/web.sh          # → out/web/index.html (wasm içine gömülü tek dosya)
```

**Masaüstünde:**

```bash
cargo run --release -p game
```

| Girdi | İş |
|---|---|
| `1`–`9`, `0`, `-` | Kum, taş, su, yağ, asit, duman, odun, ateş, lav, buhar, buz |
| `E` | Silgi |
| Sol tık | Seçili materyali dök (dolu hücreye yalnız silgi, asit, ateş ve lav yazar) |
| Sağ tık / orta tık, Shift+sol | Taş / silgi |
| Fare tekerleği, `[` `]` | Fırça boyutu (1–16 px) |
| `Boşluk`, `.` | Duraklat, tek adım |
| `F1`–`F4` | Sahneler: boş kutu, göl, orman yangını, volkan |
| `F5`, `R` | Eski geniş test sahnesi, sahneyi yenile |
| WASD / ok tuşları | Kamera (300 px/sn) |

![Masaüstü oyun: solda volkan sahnesi (F4), sağda orman yangını (F3) ateşle tutuşturulmuş](docs/oyun.png)

Pencere başlığında sahne, materyal, fırça, FPS, faz süreleri, uyanık chunk sayısı ve tick başına gezilen blok görünür. Pencereyi boyutlandırınca dünya 640×360 tam sayı ölçek + letterbox ile kalır. `STRATA_THREADS=1` (veya N): simülasyon thread sayısı; varsayılan `available_parallelism`. Küçük faz (<256 blok) üretimde seri kalır.

Pencere açmadan, motoru kayda almak için (yukarıdaki GIF böyle üretildi):

```bash
cargo run --release -p sand_sim --example kayit -- kareler
ffmpeg -framerate 30 -i kareler/%04d.ppm -vf "split[a][b];[a]palettegen=max_colors=96:stats_mode=diff[p];[b][p]paletteuse=dither=none:diff_mode=rectangle" strata.gif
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

- Isı alanı yok: ateş ve lav yalnız dokunduğu hücreyle tepkimeye girer (anayasa M4'teki kaba ısı alanı sonraki iş).
- Akış turları yalnız sıvıya uygulanır; düşen bir su sütunu da destekli sayıldığı için düşerken biraz yana saçılır.
- `sand_body` (piksel ↔ katı cisim köprüsü) henüz iskelet.
- Tarayıcı sürümü tek thread'de çalışır.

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

Sıvı v2 sonrası (aynı bench'ler, x86 bulut makinesi, tek thread; önce → sonra): `tick_half_chunk_falling_sand` ~60 → ~61 µs, `tick_one_active_chunk` ~67 → ~68 µs, `tick_water_basin_settling` ~89 → ~170 µs (sıvı akış turları). `tick_settled_*` ölçümleri criterion'ın her yinelemede dünyayı bellekten silme süresini de içeriyor; uyuyan dünyada `step`'in kendisi ~40 ns.

## Sıvı v2

Eskiden 240 px'lik bir havuzda yığılmış su (baraj yıkılması) ~2700 tick'te bile düzleşmiyor, eğik yüzeyle uyuyup donuyordu. Şimdi 320 tick'te (5,3 sn) düzleşip uyuyor (`dam_break_flattens_before_sleeping`).

- **Momentum:** yan ya da çapraz hareket eden sıvı yönünü hücrenin bayrak bitlerinde taşır (`FLAG_DIR_SET`, `FLAG_DIR_RIGHT`); iki yan açıkken yazı-tura yerine bu yöne devam eder.
- **Akış turları:** ana 4 fazdan sonra yalnız sıvının yana kaydığı 3 ek tur (`LIQUID_FLOW_PASSES`), aynı donmuş dünya + `(y,x)` sıralı yazım düzeniyle; 1≡N korunur.
- **Sürtünme:** her yatay kaymada 1/48 olasılıkla yön düşer; yönsüz ve iki yanı açık tek hücre durur. Düz gölün üstünde gidip gelen fazla hücreler komşu chunk'ları dikişten sonsuza dek uyandırmaz.
- **Göl uykusu:** yatay akış sürerken uyku eşiği 4 değil 160 tick (`LIQUID_SETTLE_TICKS`); taşıma yarıda donmaz.

## Dilim 2.1 — stabilizasyon

- Simülasyon `sand_sim::advance_timestep` ile akümülatörlü 60 tick/sn; frame başına max 1 telafi tick.
- Regresyon: chunk dikişi (x=127/128), `dirty_gen` upload önbelleği.

## Lisans

[MIT](LICENSE-MIT) veya [Apache-2.0](LICENSE-APACHE), hangisini istersen.
