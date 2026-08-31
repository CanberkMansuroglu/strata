# Faz bağımsızlığı — S2 (KARAR 6)

S2 tasarımı. Girdi: `docs/notes/sleep-wake-audit.md` §6 (çapraz peek),
`docs/notes/sleep-wake-design-v2.md` §8 (kapı). Anayasa: fizik-render
§4.1 (blok-CA, faz-içi kilitsiz paralellik), §4.5 (determinizm).
S3 (dirty rect / perf) ve S4 (rayon) bu belgenin üzerine biner; bu dilim
onları yapmaz, S4'ün dayanağını kurar.

---

## 1. Ne kapanıyor

Margolus vaadi: bir fazın 2×2 blokları **hücre paylaşmaz**, dolayısıyla
**tamamen bağımsızdır** — kilitsiz paralel, sıra-bağımsız, bit-bit
deterministik. Kum/sıvı/gaz kuralları bu vaadi deliyordu: düz düşme
olmadığında çapraz (ve birkaç akraba kural) **komşu bloğun hücresini
okuyor**. Tek thread + sabit gezim bu yarışı maskeliyordu (sonuç
deterministik ama **sıraya bağlı**). S4'te rayon aynı yarışı hem veri
yarışına hem determinizm katiline çevirir.

S2: bir faz içinde hiçbir blok, aynı fazda başka bir blok tarafından
**yazılacak** bir hücrenin **canlı post-write** değerini okumaz. Farklı
fazın bıraktığı veri (faz başı snapshot) serbesttir.

---

## 2. Envanter — blok dışını kim okuyor

2×2 blok köşesi `(x,y)` (Y yukarı):

```
A (x, y+1)   B (x+1, y+1)
C (x, y)     D (x+1, y)
```

Aynı fazın komşu blokları hücre paylaşmaz; sol blok `(x-2,y)`, sağ
`(x+2,y)`, alt `(x,y-2)`, üst `(x,y+2)`. Halo hücreleri tam olarak bu
komşuların hücreleridir ve **aynı fazda yazılabilir**.

| # | Yer | Okunan hücre | Aynı fazda yazılabilir mi? | S2 sonrası |
|---|---|---|---|---|
| 1 | `should_take_diagonal` A→D | `(x-1,y)` = sol bloğun D'si | **Evet** | Faz başı snapshot |
| 2 | `should_take_diagonal` B→C | `(x+2,y)` = sağ bloğun C'si | **Evet** | snapshot |
| 3 | `should_take_diagonal_up` C→B | `(x-1,y+1)` = sol bloğun B'si | **Evet** | snapshot |
| 4 | `should_take_diagonal_up` D→A | `(x+2,y+1)` = sağ bloğun A'sı | **Evet** | snapshot |
| 5 | `should_take_horizontal` (A/B/C/D) | `(cell_x±1, cell_y)` aynı satır komşu blok | **Evet** | snapshot |
| 6 | `occupied_below` (yatay sıvı alt satır) | `(x,y-1)`, `(x+1,y-1)` = alt bloğun A/B | **Evet** | snapshot |
| 7 | `update_block` A,B,C,D | kendi 2×2 | Hayır — bu bloğa özel | canlı = snapshot (compute dalgası) |
| 8 | düşme, `try_density_swap`, `try_gas_rise` | kendi sütun | Hayır | — |
| 9 | `try_liquid_horizontal_top` destek/çapraz-engel | kendi C,D (parametre) | Hayır | — |
| 10 | `try_gas_ceiling_horizontal` tavan | kendi A,B | Hayır | — |
| 11 | `row_has_actor_in_span` / `occupied_word` | satır + dikiş sütunu (komşu blok hücreleri) | Evet, ama **yalnız skip** | compute dalgasında, yazmadan önce → snapshot |
| 12 | `apply_borrowed_seams` | `update_block` ile aynı | (1)–(6) | aynı deferred yol |
| 13 | `apply_reactions` N,E,S,W | rastgele komşu | Faz **dışı** (4 Margolus bitince) | S2 kapsamı değil; tek geçiş, sıra sabit |
| 14 | `age_gases` | kendi hücre | Faz dışı | — |
| 15 | OOB `cell`/`material` | sentetik STONE | Yazılmaz | güvenli |

(1)–(6) asıl borç. (11) kural kararı değil, tarama atlama; yine de sıra
bağımlı skip S4'te kaçırılan yazı üretebilir — compute dalgasına
alınarak kapanır. (13)–(14) anayasa §4.2 reaksiyon tablosu ve gaz ömrü;
Margolus fazının parçası değiller.

S1 dikiş/köşe: kanonik işlemci bir 2×2'yi tick'te bir kez koşturur.
Peek kümesi değişmez; S2 o bloğu da aynı compute/yaz dalgasına koyar.

---

## 3. Seçilen çözüm ve alternatifler

### 3.1 Seçim — iki dalga, sıfır-kopya snapshot (KARAR S2-snapshot)

Her Margolus fazı:

1. **Compute dalgası.** Uyanık chunk kümesi donmuş (henüz yazı yok).
   Her ziyaret edilen bloğun `update_block`'u `&PixelWorld` alır
   (derleme zamanı yazma yasağı), 2×2 + halo **canlı ızgaradan** okur,
   çıktıyı `BlockDelta` olarak biriktirir. Halo okuması faz başındaki
   dünyadır = önceki fazın post-state'i.
2. **Yazma dalgası.** Biriken deltalar `set_cell` /
   `set_cell_no_progress` ile uygulanır. Margolus örtüşmezliği: iki
   delta aynı hücreye yazamaz. Yazma sırası sonucu değiştirmez.

Ek bellek: değişen blok sayısı kadar `BlockDelta` (bir chunk'ta
en fazla ~4K). Tam ızgara kopyası yok (2048×1024 × ~3B × 4 faz/tick
S3'ü öldürürdü).

### 3.2 Döngü çevirme (KARAR S2-loop)

Eski: her chunk kendi içinde 4 fazı bitirir, sonra sonraki chunk.
Sol chunk'ın faz 0–3'ü sağın faz 0'ından önce tamamlardı — dikişte
anayasa §4.1 ihlali, S4'ün "faz içinde chunk-paralel" modeliyle
uyumsuz.

Yeni: **faz dış, chunk iç.** Tüm uyanık chunk'lar faz 0'ı paylaşır,
sonra hep birlikte faz 1. S1 kanonik işlemci ve `max_block_x/y`
sahipliği aynı: ox=1 dikiş 2×2'si sol/alt uyanıksa onda, değilse
borrowed yolda bir kez.

### 3.3 Uyanma faz sınırı (KARAR S2-wake)

Yazma dalgası komşuyu uyandırabilir. O chunk **bu fazın** compute
kümesine girmez (küme yazmadan önce donmuş). Bir sonraki fazın
compute'una katılır; faz 3'te uyandıysa bu tick'in Margolus'u biter,
ertesi tick `begin_tick`. Eski rasterde "henüz gezilmedi → aynı tick
4 faz" / "geçildi → +1 tick" asimetresi kalkar; gecikme faz cinsinden
tanımlı ve sıra-bağımsız. INV-B: sahip uyuyan dikiş hâlâ borrowed
yolda işlenir (S1).

### 3.4 Elde edilenler

- Saf blok-içi kural (peek yok, yalnız RNG): ucuz, duvar dibinde
  tek açık çapraz %50 reddedilir; şev/yön testleri riskli. Simetri
  *niyeti* (karşı taraf doluysa bu çapraz zorunlu) kaybolur.
- Tam ızgara kopyası / kalıcı halo buffer: argüman aynı, S3 bütçesi
  ölür.
- Blok-damalı alt faz (çift sütun sonra tek): halo tam komşu
  bloğa ait; alt faz yine o hücreyi ya post-write okur ya snapshot
  ister — snapshot'a indirgenir, kazanç yok.
- Simetrik kural (her iki çapraz da blok-içi): A→D bu bloğun içi,
  A→sol-aşağı değil. Peek'in sorduğu soru blok-dışı; kuralı
  "yalnız D'ye bak" yapmak yön yanlılığına döner (M0'da elenen).

İki dalga hem kuralı (karşı çapraz dolu → al) korur hem vaadi kurar.

---

## 4. ARGÜMAN — bir fazda hiçbir blok aynı fazda yazılacak hücreyi canlı okumaz

İddia S4'te "1 thread ≡ N thread bit-bit"in dayanağıdır.

### 4.1 Bölme

Faz `(ox,oy)` ızgarayı örtüşmeyen 2×2'lere böler. Blok `(x,y)` yalnız
`{A,B,C,D}` yazar. Komşu bloğun hücresi bu bloğun yazma kümesinde
değildir.

### 4.2 Okuma kümeleri

Compute sırasında blok iki küme okur:

- **İç:** `{A,B,C,D}` — yalnız kendisi yazar. Canlı okuma = snapshot
  (henüz yazma dalgası yok; başka blok bu hücrelere yazamaz).
- **Halo:** (1)–(6)'daki en fazla 6 hücre. Bunlar komşu blokların
  yazma kümesinde. Okuma **yalnız compute dalgasında**, canlı ızgara
  henüz bu fazın hiçbir yazısını taşımıyor. Değer = önceki fazın
  çıktısı (veya `begin_tick` latch temizliği). Anayasa: farklı fazın
  verisi serbest.

Yazma dalgası başladığında compute bitmiştir; halo bir daha okunmaz.

### 4.3 Skip (11)

`occupied_word` / `row_has_actor_in_span` kural değil, "bu satırda
aktör var mı". Compute dalgasında, yazmadan önce çalışır → faz başı
görüntü. Kardeş blok yazısı skip'i değiştiremez. Aktörü olmayan blok
kardeş yazısıyla aktör kazanamaz (örtüşme yok); atlama kaçırılan yazı
üretmez.

### 4.4 Kenar durumları

**Dünya kenarı.** `in_bounds` dışı sentetik STONE, yazılmaz. Halo OOB
ise "komşu blok yazacak" öncülü yok; okuma güvenli.

**Chunk dikişi.** ox=1, `x=127` bloğu hücre `127` ve `128`'i (iki
chunk) yazar. Bu 2×2 hâlâ tek Margolus bloğu; halo `126` ve `129`
komşu *bloklara* ait, komşu *chunk'a* ait olmak ayrı. Compute tüm
uyanık chunk'larda yazmadan önce biter; solun halo-sağ okuması sağ
chunk'ın henüz uygulanmamış deltasını görmez.

**Kanonik borrowed.** Sahip uyuyor, örtüşen uyanık chunk işlemci.
Aynı `(wx,wy)` 2×2 tick'te bir kez compute'a girer (S1). Halo kuralı
aynı: uyuyan komşunun hücresi bu fazda yazılmıyorsa (o 2×2 koşmuyorsa)
okunan önceki fazdır; yazılıyorsa (başka uyanık örtüşen / başka
borrowed) o yazı da aynı fazın delta listesindedir, canlı ızgaraya
compute bitmeden girmez.

**Köşe 2×2.** Dört chunk, bir kanonik. Halo üç yönde diğer faz-içi
bloklara taşar; 4.4 dikiş ile aynı.

**Uyuyan komşu (borrowed değil).** İç 2×2 uyanık chunk'ta; halo uyuyan
chunk'ta. Uyuyan chunk bu fazda owned çalıştırmaz. Halo hücresi
ancak başka bir borrowed/kanonik 2×2'nin içiyse yazılır — yine delta
listesi, canlı okunmaz. Aksi halde hücre bu fazda yazılmaz; okumak
serbest.

**Yeni uyanan.** Yazma dalgası `note_write` → `wake_chunk_idx`. Compute
kümesi önceden donmuş; yeni chunk bu fazda blok gezmez. Halo'su başka
bir uyanık bloğun içi/halosu olarak okunmuş olabilir — o okuma faz
başı değeridir, uyanmanın kendisi yazmadan sonra.

**Reaksiyon / gaz.** Dört fazın yazma dalgaları bitmeden başlamaz.
Faz-içi iddia dışındalar. S4 onları ayrı sırada (bugünkü gibi seri
veya kendi bağımsız geçişleri) tutar.

### 4.5 Sıra

Compute sırası (chunk raster, blok raster, ters, permütasyon) iç ve
halo okumalarını değiştirmez: hepsi aynı donmuş ızgara. Yazma sırası
örtüşmeyen yazılarda komütatif. Dolayısıyla faz çıktısı gezim
sırasından bağımsızdır.

Ampirik kanıt: `VisitOrder::{Spatial, Reverse, Permute(s)}` aynı seed
+ aynı input → bit-bit aynı `PixelWorld` (test). Per-tick hücre
R/W bekçisi yok (KARAR S2-guard): her halo okumasını yazma kümesiyle
kesiştirmek hot path'i şişirir; shuffle + S4 1≡N yeter.

### 4.6 Tür düzeyinde

`update_block(world: &PixelWorld, ...) -> Option<BlockDelta>` compute
sırasında dünyayı mutasyona kapar. Sayaç `last_cells_visited` çağıran
tarafta artar.

---

## 5. INV-A / INV-B neden duruyor

S1 kapıları değişmedi: `wake_chunk_idx`, `begin_tick` / `end_tick`
latch temizliği, Chebyshev şerit, kanonik dikiş, `set_cell` vs
`set_cell_no_progress`.

**INV-A.** `FLAG_MOVED` yalnız CA yazımında (`with_moved` → delta →
`set_cell`). Uyku hâlâ yalnız `end_tick` / `force_sleep_all`; ikisi
de latch siler. Deferred yazı uyanık chunk'a (veya yazının uyandırdığı
chunk'a) gider; uyuyan chunk'a yazı önce `wake_chunk_idx` (latch sil)
sonra hücre. Compute dalgası latch yazmaz.

**INV-B.** (i) Örtüşen uyanık varsa dikiş 2×2 kanonikte, şimdi tüm
chunk'larla aynı faz dalgasında. (ii) Chebyshev aynı. (iii) Idle =
ilerleme yazısı yok; düşme `progress=true` `set_cell`. Uyanma bir
faz gecikebilir — askı, uyanık komşu borrowed ile aynı fazda çözülür;
komşu yoksa hücre zaten uyanık chunk içindedir ve o chunk worker'dır.
`force_sleep_all` hâlâ bilinçli (iii) ihlali; sonraki `step` debug'da
patlar.

**INV-R (S1.1).** Render/upload; simülasyon yazım semantiği aynı
(`dirty_gen` yazma dalgasında artar). Dokunulmadı.

---

## 6. Davranış

Kural tablosu aynı: düşme > yoğunluk > çapraz (karşı boşsa RNG, doluysa
al) > yatay dispersion > gaz. Değişen: karşı hücrenin **faz başı**
doluluğu (eskiden soldan/alttan gelen aynı-faz yazısı görülebiliyordu)
ve fazların chunk'lar arasında paylaşılması.

Beklenen: şev, `hi-lo ≤ 2`, yoğunluk swap, dikiş sürekliliği aynı
karakter. Eşik gevşetmek S2'de yok; test kırmızıysa çözüm, test değil.

Yön yansızlığı: RNG hâlâ konumsal; peek simetrik (sol ve sağ aynı
snapshot). Raster sol-önce avantajı kalktı.

---

## 7. Perf (S3'e not)

Hedef bu dilimde yok. Maliyet: delta `Vec` + ikinci yazma geçişi.
Tam kopya yok. `tick_half_chunk_falling_sand` ~290 µs; >%25 regresyon
olursa gerekçe raporda, geri alım S3 (arena scratch, değişmeyen bloğu
hiç push etmeme — zaten `Option`). Skip bitplane'i S3'te asıl kazanç;
S2 onu bozmaz, faz başı görüntüye bağlar.

---

## 8. Kapsam dışı

Dirty rect FULL (S3'te kapandı), rayon (S4 — aşağıda ek). S4 önkoşulu:
bu argüman + shuffle testi yeşil; sonra 1 thread ≡ N thread.

---

## 9. S4 eki — yazma sırası thread sayısından bağımsız

S2 §4: compute donmuş ızgarada; yazmalar örtüşmez, sıra komütatif. S4 bu
komütatifliği **sabit bir uygulanma sırasına** bağlar ki sayaçlar ve
yan etki sırası (dirty_gen, `awake_list` insert, Chebyshev) de 1≡N olsun.

### 9.1 Compute

Granül: fazın coord listesindeki tek 2×2 (`par_iter` üzerinde). Chunk-granül
tek-chunk yağmurunu 1 işe indirir; 2×2 listesi `tick_half_chunk`'ı böler.

`threads <= 1` → `iter` (rayon yok). `threads > 1` → `par_iter`. Boş liste
(uyuyan dünya) hiçbir iş atmaz. Üretim `step` ek olarak `coords.len() < 256`
ise seri kalır (KARAR S4-throttle); 1≡N testleri eşiği kapatır.

`last_cells_visited += coords.len()` — kısmi sayaç toplamı değil, listenin
kendisi; 1≡N.

### 9.2 Birleştirme

`BlockDelta` üretim sırası thread zamanlamasına göre değişir. Uygulanmadan
önce `sort_by_key(|d| (d.y, d.x))`. Anahtar faz-içi blok köşesi; Margolus
örtüşmezliği yüzünden benzersiz. Aynı anahtar kümesi + aynı sıralama ⇒
uygulama sırası N'den bağımsız.

S2 zaten yazma komütatifliğini kanıtladı; sabit sıra ek olarak `dirty_gen`
ve uyandırma insert sırasını da kilitler (`awake_list` binary insert,
küme aynı).

### 9.3 Reaksiyon (Şüphe 4)

Reaksiyon **faz disiplinine alınmadı**; Margolus bariyerinden sonra **seri**
kalır: sıralı `awake_list` + asit tarama sırası (chunk içi y,x). HashSet
yalnız dedup, iterasyon asit `Vec` üzerinde.

Neden 1≡N bozulmaz: thread sayısı bu geçişe girmez. Aynı post-Margolus
dünya + aynı asit sırası ⇒ aynı `react_acid_cell` (konumsal RNG). Gaz
yaşlanması aynı argüman (bitplane, seri yazma).

### 9.4 S1 kapıları

Compute `&PixelWorld`; `wake_chunk_idx` yalnız yazma dalgasında. Chebyshev
ve borrowed kanonik S2'deki gibi. Parallel yalnız salt-okur ziyaret.

Ampirik: `tests/parallel_determinism.rs` — 1≡4, 600 tick, dikiş+kimya+gaz;
VisitOrder dört thread altında.

