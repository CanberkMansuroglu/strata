# strata

2D pixel-art falling-sand (Noita ailesi). M2: dirty rect, bitplane skip, rayon (1≡N).

## Çalıştırma

```bash
cargo run -p game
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
