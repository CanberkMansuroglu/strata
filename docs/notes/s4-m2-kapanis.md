# S4 + M2 kapanış

M2 son dilim. Anayasa §4.1 (faz-içi kilitsiz paralellik), §4.5 (determinizm).
Dayanak: `docs/notes/phase-independence-s2.md` §9 (S4 eki). S3: `docs/notes/s3-dirty-rect-perf.md`.

## Yapılanlar

- Faz-içi compute: coord listesi üzerinde `par_iter` (`threads > 1`). Granül = Margolus 2×2 (tek-chunk yağmuru chunk-granülde 1 iş olurdu).
- Yazma: `sort_by_key(|d| (d.y, d.x))` — üretim sırası thread-zamanlamasına bağlı, uygulanma değil.
- `threads <= 1` → `iter`, rayon yok. `STRATA_THREADS` / `available_parallelism`.
- Üretim `step`: `coords.len() < 256` ise seri (S4-throttle). Test/bench `step_with_order_threads` eşiği yok.
- Boş coord (uyuyan dünya) iş atmaz.
- `last_cells_visited = coords.len()` (kısmi sayaç toplamı değil).

## Deterministik birleştirme (özet)

Tam metin: `phase-independence-s2.md` §9. Compute donmuş `&PixelWorld` (S2). `par_iter` delta sırasını karıştırır; `sort_by_key((y,x))` aynı kümeyi aynı sıraya koyar. Örtüşmeyen yazma + sabit sıra ⇒ N'den bağımsız `PixelWorld` (dirty_gen, awake_list binary-insert, Chebyshev kümesi). Sayaç coord uzunluğu.

## Reaksiyon geçişi

**KARAR S4-react:** seri, Margolus bariyerinden sonra. Worker listesi `(cy,cx)` + asit tarama sırası. Thread sayısı bu geçişe girmez → 1≡N bozulmaz. Faz disiplinine alınmadı (davranış sırası aynı kalır; paralel reaksiyon sonraki dilim).

Gaz yaşlanması aynı argüman (seri bitplane).

## // KARAR:

- **S4-granule:** 2×2 coord, chunk değil.
- **S4-merge:** uygulanma `(y,x)` sıralı.
- **S4-threads:** `STRATA_THREADS` veya `available_parallelism`; 1 = rayon yok.
- **S4-react:** reaksiyon/gaz seri, sıra sabit; 1≡N kanıtı “N bu geçişe girmez”.
- **S4-throttle:** üretim küçük fazı seri tutar; 1≡N eşiği kapatır.

## ŞÜPHELER

1. **Küçük işte N>1 yavaşlatır.** Hipotez doğrulandı: half_chunk 1→8 thread 43→165 µs. S3 skip işi ~yüz blok; havuz > kazanç. Throttle üretimde bunu keser. Kalan: eşik 256 el ile; büyük patlama (M2-sonrası particle) ölçülünce düşürülebilir.
2. **Throttle 1≡N'i zayıflatır.** Hipotez: üretim seri, test paralel, divergans. Kapatıldı: fizik aynı (S2 + sort); throttle yalnız `step`/`step_with_order`. 1≡N `step_with_order_threads(..., 4)` gerçek `par_iter`.
3. **`sort_by_key` unique değil.** Hipotez: iki delta aynı `(y,x)`. Kapatıldı: Margolus örtüşmez; debug_assert coord tekil. Unstable sort aynı anahtarda üretim sırasını bırakırdı — anahtar benzersiz.
4. **HashSet reaksiyonda süreç-RNG.** Hipotez: `HashSet` iter sırası 1≡N'i bozar. Kapatıldı: HashSet yalnız `insert` dedup; asitler `Vec` sırasında işlenir.
5. **awake_list binary insert vs yazma sırası.** Hipotez: sort sonrası uyandırma sırası değişir, list farklı. Kapatıldı: insert sıralı, küme aynı; 1≡4 `PixelWorld` (liste dahil) eşit.
6. **Global rayon havuzu test bulaşması.** Hipotez: `par_iter` global 8 çekirdek, 1≡N 4'lük install'ı kaçırır. Kapatıldı: 1≡N `with_thread_count` + `install`. Kalan: diğer testler `step_with_order` throttle'lı üretim yolu; VisitOrder dört thread testi açık install.
7. **PixelWorld Sync değil.** Hipotez: SoA `par_iter`'i derlemez. Kapatıldı: derlendi, 1≡4 yeşil.
8. **Settled dünya havuza girer.** Hipotez: 128 meta / boş par_iter. Kapatıldı: `coords.is_empty()` erken dönüş; `settled_world_visits_nothing_with_four_threads`; bench ~22 µs (S3 ile aynı mertebe).

## 1≡N kanıtı

`cargo test -p sand_sim --test parallel_determinism`:

- `one_thread_equals_four_threads_600_ticks` — seed `0xF10D_51DE`, test_scene + dikiş su/yağ/asit/duman/kum, 600 tick, `PixelWorld` (sayaç, meta, chunks, awake_list) eşit.
- `visit_order_independent_under_four_threads` — Spatial/Reverse/Permute, 4 thread.
- `settled_world_visits_nothing_with_four_threads` — 0 visit.

Varsayılan `cargo test` içinde. VisitOrder 9 test üretim `step_with_order` ile de yeşil.

## Ölçekleme tablosu + yorum

S3 sonrası dirty+skip işi küçük. Açık `par_iter` (eşik yok):

| N | half_chunk | water_basin |
|---|---|---|
| 1 | 43 µs | 56 µs |
| 2 | 61 µs | 74 µs |
| 4 | 89 µs | 85 µs |
| 8 | 165 µs | 170 µs |

Yorum: doyma değil, **anti-ölçek** — beklenen. Kazanç, S3'ün kestiği “tam chunk 8k blok” yükünde görünür (ileride patlama/particle). Üretim throttle bu regresyonu oyundan uzak tutar. `tick_settled_world` ~22 µs, rayon'suz S3 ile aynı lig.

## Kullanıcı duman-testi

1. `cargo run -p game` — kum yağmuru, taş çanak, su düzleşmesi; FPS başlıkta.
2. `STRATA_THREADS=1 cargo run -p game` — görsel bit-bit aynı his (determinizm); karşılaştırma için fırça senaryosu tekrarla.
3. Dikiş: x=128’de su dök, checkerboard yok.
4. Asit+taş: yer, bekleyen temas uyumayı kilitlemesin, taş yesin.
5. Duman: yükselsin, ölsün; uzak boya aynı chunk’ta dumanı ölümsüz bırakmasın.
6. Kamerayı uzaklaştır/geri gel — S1.1 tam blit, dama yok (INV-R debug).

## M2 kapanış — bench tarihçesi

| Dönem | `tick_half_chunk_falling_sand` |
|---|---|
| M0 | ~66 µs |
| Dilim 2.1 | ~141 µs |
| Dilim 3 | ~290 µs |
| S1 | ~582 µs |
| S2 | ~585 µs |
| **S3** | **~39 µs** |
| **S4 (1 thread)** | **~41 µs** |

M2 kapsamı (anayasa M2 satırının bu oturum parçası): uyku makinesi (S1), upload (S1.1), faz bağımsızlığı (S2), dirty+perf (S3), rayon 1≡N (S4). Yapılmadı (bilinçli, kickoff ayrı): particle, temporal LOD, frame bütçesi.

## Sonraki dilim

Particle sistemi + grid↔particle + patlamalar (görünür özellik). Rayon eşiği o yükte yeniden ölçülür. Temporal LOD / frame bütçesi rayon’dan sonra ayrı.
