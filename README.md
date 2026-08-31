# strata

2D pixel-art falling-sand (Noita ailesi). M2 / S3: gerçek dirty rect, bitplane skip.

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

Tek thread, Apple Silicon (S3, bu makine):

| Bench | median | Not |
|---|---|---|
| `tick_half_chunk_falling_sand` | **~39 µs** | S3: bitplane skip + gerçek dirty. S2 ~585 µs; M0 ~66, Dilim 2.1 ~141, Dilim 3 ~290 |
| `tick_settled_world` (16×8, tümü uyuyor) | **~21 µs** | Uyutma kanıtı |
| `tick_one_active_chunk` (1 aktif, 127 uyuyor) | **~39 µs** | |
| `tick_water_basin_settling` | **~60 µs** | Çanağa dökülen su |
| `tick_settled_lake` | **~26 µs** | Düzleşmiş+uyumuş göl ≈ `tick_settled_world` mertebesi |
| `positional_rand` (128×128 hash) | **12.0 µs** | M0 |

60 Hz bütçesi 16.6 ms; yerleşmiş dünya / göl tick'i ihmal edilebilir.

## Dilim 2.1 — stabilizasyon

- Simülasyon `sand_sim::advance_timestep` ile akümülatörlü 60 tick/sn; frame başına max 1 telafi tick.
- Regresyon: chunk dikişi (x=127/128), `dirty_gen` upload önbelleği.
