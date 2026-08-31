# S3 — Dirty rect dirilişi + tek-thread perf

M2 S3 raporu. Anayasa: fizik-render §3 (bitplane/dirty), §4.1, §4.4, determinizm.
Girdi: audit §10.3/10.4/10.6, S1 v2, S2 faz bağımsızlığı. rayon yok (S4).

## Yapılanlar

- `wake_chunk_idx` FULL basmaz. Dirty yalnız `note_write` / şerit / `keep_awake` `include`.
- Sim `block_aligned_expanded` (+2 px halo) + dikiş yakınında kenar açma. Upload `ChunkUploadKind::DirtyRect`; S1.1 giriş Full blit aynı.
- Kategori bitplane (`mobile` / `liquid` / `gas`) + `occupied==MAX && !fluid` şerit atlama (anayasa §3).
- Uyanık worker listesi (S2 Şüphe 7). `test_scene` boş chunk'ları kapıdan geçirmez.
- `update_block` erken çıkış (dört hücre done → sıvı/gaz yok).
- Uyku eşiğinde INV-B askı taraması: varsa dirty'ye al, uyuma.

## "Tesadüfen doğru" envanteri (audit 10.3 / 10.4 / 10.6)

| # | FULL sayesinde | S3 kanıtı |
|---|---|---|
| 10.3 | Rect küçülünce atlanan hücre yoktu çünkü her uyanış FULL | `single_drop_dirty_is_small_fraction_of_chunk`: rect ≪ chunk; expanded dışı hücre aynı. `settled_lake_drop_does_not_full_scan`. |
| 10.4 | `keep_awake_no_dirty` dirty açmazdı; `dirty.valid` FULL yüzünden true | `keep_awake_no_dirty` hücreyi include eder, `dirty_gen` artmaz. `keep_awake_pending_acid_stays_in_rect`. |
| 10.6 | Gaz dirty dışında kalırsa yaşlanmazdı | `age_gases` uyanık+`gas_cells` bitplane taraması (dirty değil). `distant_wake_still_ages_gas_in_same_chunk`. |
| 10.3 ek | `expand_dirty_for_seams(neighbor_mobile)` FULL'da no-op; küçülünce komşu gölü tam genişlik taratırdı | Yalnız dirty sınıra yakınsa kenar. Dikiş borrowed yolda. |
| INV-B | Uyuyan chunk'ta askı yok; FULL her uyanışı tarardı | `end_tick` uyku eşiğinde hanging include. `water_stream_*` / `hanging_water_*` yeşil. |

`force_sleep_all` hâlâ INV-B'yi bilinçli kırar. Testler in-flight hücreyi dirty'ye yazarak uyanır (FULL yok).

## Bench (release, criterion, Apple Silicon, bu makine)

Önce (S2, ~585 µs taban) / sonra (S3):

| Bench | S2 (önce) | S3 (sonra) |
|---|---|---|
| `tick_half_chunk_falling_sand` | **~585 µs** | **~39 µs** (hedef ≤150; M0 ~66) |
| `tick_settled_world` | ~13 µs | ~21 µs (uyuyan dünya; SoA bitplane şişmesi, hâlâ ihmal) |
| `tick_one_active_chunk` | ~114 µs | ~39 µs |
| `tick_water_basin_settling` | ~138 µs | ~60 µs |
| `tick_settled_lake` | ~15 µs | ~26 µs |

Yarım-chunk kazancı: iç kum `occupied==MAX` şerit atlama — 4 fazda yalnız arayüz 2×2'leri. 150'ye inmek için 300 ara commit'i atlandı (tek adımda 39).

## // KARAR:

- **S3-wake:** asleep→awake FULL yok. Rect yazımdan.
- **S3-keep-awake:** `keep_awake_no_dirty` include; `dirty_gen` yok.
- **S3-gas-age:** gaz ömrü dirty'den bağımsız bitplane taraması (uyanık chunk).
- **S3-seam-expand:** `neighbor_mobile` kaldırıldı.
- **S3-skip-full:** iki satır `u64::MAX` occupied ve sıvı/gaz yok → atla. Tek toz (kum); ikinci toz farklı yoğunlukta skip iptal/bitplane.
- **S3-workers:** sıralı `awake_list`; faz bunu gezer.
- **S3-early:** dört hücre done ise çapraz/sıvı/gaz yok.
- **S3-sleep-hang:** uyku eşiğinde askı → dirty include, uyuma (INV-B).
- **S3-latch-rect:** `begin_tick` latch yalnız dirty kutuda.
- **S3-scene:** `test_scene` yalnız yazılan chunk'ları uyandırır.
- **S3-halo:** `block_aligned_expanded` −2 / +3 (düşme bloğu alt satır).

## ŞÜPHELER

1. **Skip-full ikinci toz.** Hipotez: kum+yeni toz farklı yoğunluk, all-occupied şeritte density-swap kaçırılır. Kapatıldı: V1 tek toz; KARAR'da yazılı. İkinci tozda skip daraltılır.
2. **Sleep-hang sonsuz uyanık.** Hipotez: askı include edilir ama skip yine kaçırır → uyku eşiği döngüsü. Kapatıldı: include dirty'ye alır; skip-full boş-altı satırı MAX saymaz. Fuzz 512 + probe yeşil. Kalan: include tek hücre, halo yetersizse bir tick gecikme — sonraki eşik yine tarar.
3. **Settled +%60.** Hipotez: worker listesi / hang taraması uyuyan dünyayı şişirir. Kısmen: 0 awake iken hang yok, `awake_list` boş. Olası neden 3 ekstra bitplane (chunk ~+3KB) cache. 21 µs hâlâ 60 Hz'in %0.1'i. Ölçüldü, uydurma değil.
4. **force_sleep + uzak uyanış askıyı taramaz.** Hipotez: üretimde de olur. Kapatıldı: üretim INV-B ile uyumaz (askı yazardı). Test helper `force_sleep` bilinçli ihlal; sleep-hang ve test re-touch kapatır. Kalan: force_sleep sonrası yalnız şerit uyanırsa iç askı sleep-hang'e kalır (bilinçli, bir tick).
5. **Quiesce yok + küçük rect → yatay-only göl parçası dirty dışında donar.** Hipotez: gölün bir ucu slosh eder, öbür uç taranmaz, yüzey yırtılır. Fuzz ve `water_flattens_*` yeşil. Halo+include büyümesi 1–2 px/tick. Kalan: çok büyük göl + nokta uyandırma teorik; sleep-hang yalnız düşme askısını görür, yatay yırtığı değil.
6. **last_cells_visited VisitOrder.** Hipotez: skip sıra-bağımsız değil, 1≡N / shuffle bozulur. Kapatıldı: skip occupied/fluid bitlerine bağlı, gezim sırasına değil. 9 VisitOrder testi yeşil.
7. **GPU rect vs sim halo.** Hipotez: upload ham dirty (halo'suz), kenar 1 px stale. S1.1 giriş Full; INV-R round-robin. Stay-visible dirty `include` yazılan hücreleri kapsar. Kalan: halo-only okuma (yazmasız peek) GPU'ya gitmez — doğru (görsel değişmedi).
