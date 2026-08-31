# strata

2D pixel-art falling-sand (Noita ailesi). M1 / Dilim 3: sıvı, gaz, kimya.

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

Tek thread, Apple Silicon (Dilim 3):

| Bench | median | Not |
|---|---|---|
| `tick_half_chunk_falling_sand` (M0, tek chunk üst yarı) | **~290 µs** | Bilinen performans borcu — M0 ~66 µs, Dilim 2.1 ~141 µs; gaz için çift-satır skip + çok-materyal CA. M2'de kapanacak |
| `tick_settled_world` (16×8, tümü uyuyor) | **~12.5 µs** | Uyutma kanıtı |
| `tick_one_active_chunk` (1 aktif, 127 uyuyor) | **~114 µs** | Aktif chunk + yeni kural maliyeti |
| `tick_water_basin_settling` | **~67 µs** | Çanağa dökülen su, aktif düzleşme |
| `tick_settled_lake` | **~20 µs** | Düzleşmiş+uyumuş göl ≈ `tick_settled_world` mertebesi |
| `positional_rand` (128×128 hash) | **12.0 µs** | M0 |

60 Hz bütçesi 16.6 ms; yerleşmiş dünya / göl tick'i ihmal edilebilir.

## Dilim 2.1 — stabilizasyon

- Simülasyon `sand_sim::advance_timestep` ile akümülatörlü 60 tick/sn; frame başına max 1 telafi tick.
- Regresyon: chunk dikişi (x=127/128), `dirty_gen` upload önbelleği.
