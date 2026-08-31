# Uyku / uyanma / dikiş — durum makinesi denetimi

M1’in bugünkü hali. Düzeltme yok; M2 yeniden tasarımının girdisi.
Kaynak: `crates/sand_core/src/world.rs`, `crates/sand_core/src/chunk.rs`,
`crates/sand_sim/src/lib.rs`, `crates/sand_sim/src/rules.rs`.
Tuzak testi: `crates/sand_sim/tests/sleep_wake_invariants.rs`.

---

## 1. Ne makinesi bu?

Chunk, `awake` bitine göre ya tam Margolus + reaksiyon + gaz yaşlanması +
quiesce tarar, ya da **hiç** taranmaz. Uyku bir performans kapağı; dikiş
(2×2 bloğun komşu chunk’a taşması) ile aynı tick’te konuşur. Konuşma
üç kanal üzerinden:

1. **Hücre yazımı** (`set_cell` → `note_write`) — kendi chunk’ı uyandırır,
   sınır şeridinde komşuyu da.
2. **Dikiş bloğu sahipliği** — dünya `x=127` / `y=127` 2×2’si *sol / alt*
   chunk’a ait. Sahip uyuyorsa blok çalışmaz.
3. **`FLAG_MOVED`** — hücre bu tick taşındı; dört fazda ikinci hareketi
   keser. Uyku bu biti silmez.

Makine bugün birkaç *KARAR* yorumuyla yamalı: slosh göllerinin uyuyabilmesi
için `note_write` uyanık chunk’ta `sleep_ticks` dokunmaz; asleep→awake
`promote_awake` sıfırlar ve `FLAG_MOVED` temizler. Yamalar birbirini
dengeler gibi durur; invariant’lar yazılı değil.

---

## 2. Alanlar

Sabitler (`world.rs`): `SLEEP_AFTER_TICKS = 4`, `BORDER_WAKE_PX = 2`,
chunk 128×128, dünya 16×8 chunk.

### 2.1 `ChunkMeta`

| Alan | Tip | Anlam | Kim yazar | Kim okur |
|---|---|---|---|---|
| `awake` | `bool` | Bu tick simülasyona girer mi | `promote_awake`, `note_write`, `wake_neighbor_*`, `keep_awake_no_dirty`, `end_tick`, `force_sleep_all`, `test_scene` (tümünü true) | `step` (skip), `clear_moved_flags`, `apply_reactions`, `age_gases`, `quiesce_settled_liquids`, HUD |
| `sleep_ticks` | `u8` | Ardışık yazmasız uyanık tick sayısı | `promote_awake` → 0; `end_tick` yazdıysa 0, yoksa +1; `wake_chunk` → 0; `force_sleep_all` → 4 | yalnızca `end_tick` (`>= 4` ⇒ uyu) |
| `wrote_this_tick` | `bool` | Bu tick hücre yazıldı **veya** komşu şeritten “sanal yazı” | `begin_tick` → false; `note_write` / `wake_neighbor_*` / `keep_awake_no_dirty` → true; `clear_wrote_this_tick` (quiesce) → false | `end_tick`, `quiesce_settled_liquids` (aday filtresi) |
| `dirty` | `DirtyRect` | Tarama kutusu; `valid=false` = boş | `promote_awake`: invalid ise **FULL**; `note_write` / şerit: `include`; `end_tick` uyurken **INVALID** | `step` (`!valid` ⇒ skip), reaksiyon/gaz, GPU upload, `block_aligned_expanded` + `expand_dirty_for_seams` |
| `dirty_gen` | `u32` | GPU önbellek nesli; rect sınırları aynı kalsa da artar | `promote_awake` (FULL basınca), her `note_write` / şerit uyandırma, `wrapping_add` | `game` upload (`last_dirty_gen`); simülasyon skip etmez |
| `liquid_cells` | `u32` | Sıvı sayacı | yalnızca `set_cell` (kategori değişince ±1) | `quiesce` (0 ise atla), `apply_reactions` (0 ise atla), `expand_dirty_for_seams` (`neighbor_mobile`) |
| `gas_cells` | `u32` | Gaz sayacı | `set_cell` | `age_gases`, `expand_dirty_for_seams` |

`ChunkMeta::default()`: `awake=false`, `dirty` invalid, sayaçlar 0.
Yeni dünya tamamen uyur.

### 2.2 Hücre / chunk

| Alan | Kim yazar | Kim okur | Uyku ilişkisi |
|---|---|---|---|
| `flags` bit0 `FLAG_MOVED` | `Cell::with_moved` (düşme/swap/dispersion/gaz); `set_cell` olduğu gibi kopyalar; boya `flags=0` | `update_block` (`a_done` vb.); `age_gases` gazda bit’i düşürür | **Uyurken silinmez.** `clear_moved_flags` yalnız `awake` chunk. Asleep→awake: `promote_awake` → `Chunk::clear_moved_flags` |
| `occupied` bitplane | `Chunk::set_cell` | `row_unoccupied` / `occupied_word` satır atlama | Uyuyan chunk taranmaz; bitplane doğru kalsa da dikiş bloğu çalışmaz |
| `color_var` (gazda ömür) | boya jitter, `age_gases` −1 | yaşlanma, render | Gaz her tick `set_cell` → `wrote_this_tick` → gazlı chunk uyumaz (ömür bitene kadar) |

### 2.3 Dünya

| Alan | Not |
|---|---|
| `seed`, `tick` | Konumsal RNG: `positional_rand(seed, x, y, tick)`. `step` sonunda `tick++` |
| `last_cells_visited` | `begin_tick` 0; her `update_block` +1 (`needs_sim` olmasa da) |

### 2.4 Fiilî dirty = boolean

`promote_awake` uyuyan chunk’ta `dirty` invalid ise **hemen FULL** basar.
`end_tick` uyurken INVALID. Uyanıkken `include` yalnız büyür, küçülmez.

Sonuç: legal `set_cell` yolundan geçen her uyanık chunk’ın dirty’si
pratikte FULL veya (uyku) INVALID. `block_aligned_expanded` /
`expand_dirty_for_seams` bugün neredeyse no-op. GPU `dirty_gen` hâlâ
her yazımda artar — rect değil, nesil önbelleği.

---

## 3. Bir tick’in sırası

`sand_sim::step` (`lib.rs`):

```
begin_tick            // wrote_this_tick=false her chunk; last_cells_visited=0
clear_moved_flags     // YALNIZ meta.awake chunk’larda FLAG_MOVED &= 0
for cy, cx:           // sabit sıra: alt satır (cy=0) önce, soldan sağa
  if !awake || !dirty.valid: skip
  rect = expand_dirty_for_seams(block_aligned_expanded(dirty))
  4 Margolus fazı → update_block → set_cell
apply_reactions       // awake && dirty.valid && liquid_cells>0; keep_awake_no_dirty
age_gases             // awake && dirty.valid && gas_cells>0; her gaz set_cell
quiesce_settled_liquids
end_tick              // sleep_ticks / uyu
tick += 1
```

Oyun (`game`): `tick_sim` sonra `paint_input`. Boya tick **arasında**;
fuzz de `op → step → invariant` (aynı sözleşme).

`update_block` hareket ederse `set_cell(..., with_moved())`. Yazım
`promote_awake` **önce** (eski FLAG_MOVED silinsin), sonra yeni bit
yazılır.

---

## 4. Durum geçişleri

İki durum: **uyanık** / **uyuyan**. `sleep_ticks` uyanıkken sayaç.

```
          set_cell / şerit / keep_awake / wake_chunk
     ┌──────────────────────────────────────────────┐
     │                                              │
     ▼     wrote_this_tick                          │
  UYUYAN ──────────────────► UYANIK                 │
     ▲     promote_awake:                           │
     │       sleep_ticks=0                          │
     │       FLAG_MOVED temizle                     │
     │       dirty invalid ⇒ FULL                   │
     │                                              │
     │   end_tick: !wrote && sleep_ticks+1 >= 4     │
     └────────────── UYANIK ────────────────────────┘
                     wrote ⇒ sleep_ticks=0
                     quiesce wrote'u yalanlayabilir
```

### 4.1 Uyuyan → uyanık (tüm tetikleyiciler)

Hepsi `promote_awake`’e gider (zaten uyanıksa no-op).

| Tetikleyici | `wrote_this_tick` | `dirty_gen` | Not |
|---|---|---|---|
| `set_cell` / `set` / `paint_disk` | evet (`note_write`) | +1 + şerit | Asıl yol. Oyun fırçası bu. |
| `note_write` sınır (`lx < 2` veya `lx >= 126`, aynı `ly`) | komşuda evet | komşuda +1 | `wake_neighbor_strip` — hücre yazmadan dirty şeridi + uyanma |
| `ly < 2` / `ly >= 126` | `wake_neighbor_strip_y` | aynı | Dikey komşu. **Köşegen chunk uyanmaz.** |
| `keep_awake_no_dirty` | evet | **artmaz** | Bekleyen asit teması (`lookup` Some, zar tutmasa bile) |
| `wake_chunk` | hayır | FULL ise +1 | Test/bench. `wrote` false → `end_tick` sayacı artırır; `sleep_ticks` 0 olduğu için aynı tick yeniden uyumaz |
| `wake_only` | `force_sleep_all` + `wake_chunk` | — | Bench |
| `test_scene` sonu | hayır | — | Bütün `awake=true`; yazılmamışlar `dirty` invalid → `step` skip, 4 tick sonra uyurlar |

Şerit uyandırması **hücre yazmaz**; komşuyu “bu tick yazıldı” sayar.
Aktif dikişin etrafında halo uyanık kalır.

### 4.2 Uyanık → uyuyan (tüm tetikleyiciler)

| Tetikleyici | Koşul | Yan etki |
|---|---|---|
| `end_tick` | `!wrote_this_tick && awake && sleep_ticks+1 >= 4` | `awake=false`, `dirty=INVALID`. **FLAG_MOVED silinmez.** `liquid_cells` / `gas_cells` durur |
| `force_sleep_all` | test/bench | `sleep_ticks=4`, dirty invalid. **FLAG_MOVED silinmez.** |

`end_tick` `wrote_this_tick` true ise yalnız `sleep_ticks=0`.
`note_write` **uyanık** chunk’ta `sleep_ticks`’e dokunmaz (yorum:
slosh gölü 4 tick’te uyusun). Asleep→awake sıfırlamazsa aynı
`end_tick` yeniden uyutur (yorum: donmuş sıvı + FLAG_MOVED dama).

### 4.3 Quiesce — üçüncü durum gibi

`quiesce_settled_liquids`: uyanık, `wrote_this_tick`, `dirty.valid`,
`liquid_cells>0`, `!chunk_still_dynamic` ⇒ `clear_wrote_this_tick`.

`chunk_still_dynamic` **tüm chunk**’ı tarar (dirty değil):

- herhangi gaz → hâlâ dinamik
- `falls_down` ve altı boş **veya** altı daha seyrek displaceable → dinamik
- asit + `lookup` komşu → dinamik
- sıvı yok → dinamik (toz-only quiesce’e girmez; 4 yazmasız tick ile uyur)
- sıvı yüzey `max−min > 1` veya `[first..=last]` sütun boşluğu (kuyu) → dinamik
- aksi halde “düz” → quiesce

Yüzey farkı ≤1 iken su|boş çifti hâlâ yatay slosh yazar (`dispersion`
su=255 her zaman). Quiesce o yazmayı sayaçtan düşer. Dört böyle tick
sonra `end_tick` uyutur **ve bu tick’in FLAG_MOVED’ı kalır.**

Gerçekten hareketsiz göl (yazma yok): üç idle tick `clear_moved_flags`
biti siler, dördüncüde flags=0 uyur. (a) ancak **son tick hâlâ slosh**
iken patlar.

---

## 5. Dikiş etkileşimi

### 5.1 Blok sahipliği

`max_block_x(cx)`: sağ komşu varsa `CHUNK_SIZE-1` (127). Dünya
`(127, y)` 2×2’si **sol** chunk’ın faz döngüsünde. Sağ chunk’ın
`x=0` bloğu dünya `(128, y)` — `(127, y)`’yi kapsamaz.

Aynı şey `y=127` / alt chunk.

`expand_dirty_for_seams`: komşuda `liquid_cells|gas_cells>0` veya
dirty sınıra dayanmışsa kenara kadar aç. Yalnız **bu** chunk
simüle ediliyorsa çalışır. Sahip uyuyorsa genişletme yok.

`row_has_actor_in_span` dikişte komşu 2 sütunu peek eder — skip
yanlış olmasın diye. Peek yazmaz, uyandırmaz.

### 5.2 Gezim sırası asimetresi

`cy` dış, `cx` iç: `(0,0)` ilk, `(1,0)` sonra, üst satır en son.

- Sol uyanık, sağ uyuyan: sol dikişe yazar → sağ uyanır → **aynı tick**
  taranır (daha yüksek indeks).
- Sağ uyanık, sol uyuyan: sağ yazar → sol uyanır ama sol **bu tick
  geçilmiş** → simülasyon ertesi tick. `promote_awake` FLAG_MOVED
  siler; bir kare gecikme.
- Üstten alta düşüş: alt chunk önce taranır. Üst yazar, alt uyanır,
  bu tick kaçmış.

Yorumdaki “sonuç sıradan bağımsız olmalı” ile uyanma **sıraya bağlı**.
Determinizm korunur (sıra sabit); dikiş akışı yönlü.

### 5.3 Köşegen

`(0,0)` köşesine yazı `(1,0)` ve `(0,1)` uyandırır, `(1,1)` uyandırmaz.
Dört chunk’lık köşe 2×2’si sol-alt sahipte; o uyuyorsa köşe donar.

---

## 6. Kırılgan yerler (M2’nin asıl listesi)

1. **Uyku FLAG_MOVED silmez.** Temizlik: tick başı (yalnız uyanık) veya
   `promote_awake`. Quiesce+4 slosh tick = uyuyan chunk’ta `flags=1`
   (kanıt: §8). Uyanınca silinir; uyku süresince (a) ihlali. Komşu
   şerit uyanması gecikirse donmuş sıvı dama/asma üretir — mevcut
   yamanın gerekçesi.

2. **Quiesce `wrote_this_tick` yalanı.** Fizik yazdı, sayaç görmedi.
   Uyku ile “bu tick hareket yok” aynı şey değil. Slosh + “düz yüzey”
   aynı anda mümkün (hi−lo ≤ 1).

3. **Dikiş sahibi uyursa blok yok.** Sağ/üst uyanık olsa da `(127,*)`
   / `(*,127)` işlemez. Yatay akış uyuyan **sola** doğru, dikey düşüş
   uyuyan **alta** doğru bu bloğa muhtaç. `BORDER_WAKE_PX` ancak
   *yazım* olursa uyandırır; yazamayan hücre komşuyu uyandırmaz.

4. **FULL dirty her uyanışta.** Tek piksel boya 128×128×4 faz.
   Uyutma kazancı uyanma anında geri verilir. Dirty rect makinesi
   ölü.

5. **`keep_awake_no_dirty` dirty açmaz.** Bugün FULL olduğu için tesadüfen
   doğru. M2 dirty’yi küçültarsa bekleyen asit dirty dışında kalır,
   `apply_reactions` kaçırır, 4 tick sonra uyur, asit donar.

6. **Sayaç senkronu.** `liquid_cells` / `gas_cells` yalnız `PixelWorld::set_cell`.
   `Chunk::set` / `paint_disk` (chunk API) sayacı atlar → quiesce/gaz/dikiş
   genişlemesi yanlış skip. Oyun dünya API’sini kullanıyor; test helper’ları
   dikkat.

7. **Gaz ömrü yazması uyutmaz.** Kasıtlı (yaşlansın). Kirli rect gazı
   kapsamazsa (bugün FULL) ölümsüz gaz + uyuyan chunk.

8. **`force_sleep_all` invariant kırar.** FLAG_MOVED ve askıda madde
   olduğu gibi uyur. Mevcut birim testler (`hanging_water_falls_after_sleeping_chunk_wakes`,
   `moved_flag_does_not_freeze_water_across_sleep`) bu helper ile
   senaryo kurup uyanmanın tamir ettiğini dener — tamir `promote_awake`
   temizliğine bağlı.

9. **Köşegen komşu yok.**

10. **`chunk_still_dynamic` O(chunk) ve dikiş-kör.** Alt hücre
    `world.material` ile okunur (komşu chunk doğru) ama komşunun
    *uyku* durumu yok. Quiesce “ben düzüm” deyip uyutur; komşu hâlâ
    dikişten akmak ister.

11. **Reaksiyon / gaz `step` döngüsünden sonra, aynı `awake` snapshot’ı
    ile değil:** Margolus bir komşuyu uyandırmış olabilir; reaksiyon
    döngüsü `chunk_meta`’yı yeniden okur — yeni uyanan asit aynı tick
    işlenir. Tersi (reaksiyon uyandırdı, Margolus geçti) yok; reaksiyon
    sonra.

---

## 7. M2’ye önerilen invariant’lar (tasarım hedefi)

Bugünkü kod bunları **tutmuyor**; yeniden tasarım bunları başa yazmalı.

- **S1.** `!awake ⇒` hiçbir hücrede `FLAG_MOVED`. (Uyumadan önce sil veya
  uyurken de `clear_moved_flags`.)
- **S2.** `!awake ⇒` `falls_down` + altı boş yok (toz/sıvı askıda değil).
- **S3.** Uyuyan chunk’ın `BORDER_WAKE_PX` şeridine bakan uyanık hücrede
  de S2. Dikiş sahibi uyuyorsa ya sahip uyanmalı ya komşu o bloğu
  sahiplenmeli.
- **S4.** `awake && dirty.valid` değilse tarama yok; uyanınca dirty
  gerçekten değişen bölge (FULL zorunlu değil) ama **dikiş 2×2’si
  kaçmamalı**.
- **S5.** Uyandırma gezim sırasından bağımsız semantik: aynı tick veya
  bilinçli +1 gecikme, ikisi de FLAG_MOVED’suz.
- **S6.** Köşegen komşu, sınır köşesinde uyanır.
- **S7.** `wrote_this_tick` ile fizik yazması aynı anlama gelsin
  (quiesce ya slosh’u dursun ya sayacı düşürmesin).
- **S8.** Madde: su korunur; kum/taş/yağ/asit artmaz; dolu hücre
  reaksiyon+gaz sönümü dışında artmaz. Determinizm: aynı seed+input
  bit-bit.

---

## 8. Tuzak testi — bulgular (düzeltülmedi)

Dosya: `crates/sand_sim/tests/sleep_wake_invariants.rs`.
Rastgelelik yalnız `positional_rand`. Seed `0xA11D_5EED_5A11`.
512 rastgele adım (dikiş şeritleri + idle pencereler) + 4 tick’lik
yönlendirilmiş yağ gölü probe’u.

Debug’da 2000 tick, her uyanışta FULL dirty yüzünden ~60 s;
512 tick ~14 s. Probe (a)’yı 4 tick’te yakalıyor.

| İnvariant | Sonuç | Minimal repro |
|---|---|---|
| **(a)** uyuyan chunk’ta `FLAG_MOVED` yok | **İHLAL** | seed=`0xA11D_5EED_5A11`, **step=3**, `world.tick=4`. Taş çanak `(16,4)–(80,40)`, yağ `y=5..18` dolu, `x=17..47` ayrıca `y=19`. Dört `step` sonra chunk `(0,0)` uyur; `local=(42,19)` Oil `flags=0x01`. Rastgele 512 adım bu pencereyi kaçırdı (sürekli boya slosh’u kesiyor); sessiz göl kaçırmaz. |
| **(b)** uyuyan / uyuyan-komşu şeritte askıda toz-sıvı | fuzz’da yok | Legal `paint→step` şeridi `BORDER_WAKE_PX` ile uyandırıyor. Askı, `force_sleep_all` veya dikiş-sahibi-uyuyor+yazısız hücre ister; rastgele dizide çıkmadı. Teorik risk §6.3. |
| **(c)** aynı seed bit-bit | **tutuyor** | 512 adım iki koşu `PixelWorld` eşit; `seed^1` 40 adımda farklı. |
| **(d)** madde korunumu | **tutuyor** | Su eşit; kum/taş/yağ/asit artmadı; dolu hücre artmadı; duman artışı taş/yağ/asit kaybı tavanının altında. |

Test `#[ignore]` — varsayılan `cargo test` atlar (ana paket yeşil kalsın).
Kırmızı bayrak ignore mesajında duruyor: M2-S1, seed `0xA11D_5EED_5A11`,
step=3. `--ignored` ile hâlâ kırmızı koşar; motoru burada yeşile çekme.

Koşu:

```
cargo test -p sand_sim --test sleep_wake_invariants -- --ignored --nocapture
```

---

## 9. Okuma haritası (hızlı)

| Soru | Yer |
|---|---|
| Uyandırma + şerit | `PixelWorld::set_cell`, `promote_awake`, `note_write`, `wake_neighbor_strip` |
| Uyutma | `end_tick`, `quiesce_settled_liquids`, `chunk_still_dynamic` |
| FLAG_MOVED ömür | `Cell::with_moved`, `clear_moved_flags`, `promote_awake` |
| Dikiş bloğu | `max_block_x/y`, `expand_dirty_for_seams`, `apply_phase` |
| Tick sırası | `sand_sim::step` |
| Bekleyen kimya | `keep_awake_no_dirty`, `apply_reactions` |
| GPU | `dirty_gen` vs `game` `last_dirty_gen` |

---

## 10. ŞÜPHELER

Bu çalışmada kurulup **“muhtemelen bugünkü doğruluk sorunu değil”** diye
kapatılan hipotezler. Fix yok; kayıt. (a) FLAG_MOVED ihlali şüphe değil —
kanıt, §8 / ignore mesajı.

### 10.1 `BORDER_WAKE_PX` (b)’yi kapatıyor

**Hipotez.** Uyuyan komşu şeridinde askıda toz/sıvı (invariant b) legal
`set_cell` / `paint_disk` yolunda oluşamaz: `BORDER_WAKE_PX = 2` şeridine
yazım `wake_neighbor_strip` / `_y` ile komşuyu aynı tick uyandırır.

**Neden kapandı.** `note_write` `lx < 2` veya `lx >= 126` (aynı `ly`; dikey
eşdeğer) komşuya `promote_awake` + `wrote_this_tick = true` basar. Fuzz 512
adımda (b) yok. Askı için ya `force_sleep_all` (hücre olduğu gibi uyur) ya
da dikiş sahibi uyuyor + yazamayan hücre gerekir; rastgele `paint → step`
bu pencereyi açmadı.

**Kalan delik.** Yazım yoksa şerit uyandırmaz. Sahip uyuyan 2×2 çalışmaz;
komşu uyanık hücre o bloğa yazamaz, dolayısıyla sahip uyanmaz (§6.3).
Teorik; tuzak testi yakalamadı.

### 10.2 Köşegen uyandırma

**Hipotez.** `(0,0)` köşesine yazı `(1,1)`’i uyandırmaz → dört chunk’lık
köşe donar.

**Neden kapandı.** Dünya `(127,127)` 2×2’si sol-alt sahipte (`max_block_x/y`).
Köşeye yazı `(0,0)`’ı zaten uyanık tutar; o blok `(0,0)` fazında işlenir.
`(1,0)` ve `(0,1)` eksen şeridinden uyanır. `(1,1)` o 2×2’nin sahibi değil;
ilk bloğu `(128,128)`. Köşegen komşunun uyanmaması köşe bloğunu kaçırmaz.

**Kalan delik.** `(1,1)` içindeki başka hücrelerin köşe 2×2’ye bakması
(S6 tasarım hedefi). Bugün sahiplik + eksen şerit bu senaryoyu kapatıyor
gibi; fuzz’da donmuş köşe yok.

### 10.3 Dirty rect ölü — ama yanlış skip yok

**Hipotez.** `DirtyRect` küçültme / genişletme hatalı tarama kutusu
üretiyor, hücre atlanıyor.

**Neden kapandı.** `promote_awake` dirty invalid ise hemen FULL basar.
Uyanıkken `include` yalnız büyür. `end_tick` uyku → INVALID. Legal
`set_cell` yolundaki her uyanık chunk pratikte FULL. `block_aligned_expanded`
ve `expand_dirty_for_seams` FULL üzerinde neredeyse no-op. GPU `dirty_gen`
kullanır, rect sınırına bakmaz. Atlanan hücre yok; makine performans için
ölü (boolean awake + nesil önbelleği).

**Kalan delik.** M2 rect’i küçültarsa `keep_awake_no_dirty` ve gaz
yaşlanması dirty dışında kalır (§6.5, §6.7). Bugünün FULL’u onları
tesadüfen doğru tutuyor.

### 10.4 `keep_awake_no_dirty` dirty açmaz

**Hipotez.** Bekleyen asit `dirty_gen` artırmadan / rect açmadan uyanık
kalır → `apply_reactions` kaçırır.

**Neden kapandı.** Reaksiyon filtresi `awake && dirty.valid && liquid_cells > 0`.
FULL basıldığı için `dirty.valid` zaten true. Zar tutmasa bile chunk
taranır. Bugün tesadüfen doğru; rect küçülünce gerçek olur.

### 10.5 `liquid_cells` / `gas_cells` senkronu

**Hipotez.** Sayaç drift’i quiesce / gaz / dikiş genişlemesini yanlış
skip ettirir.

**Neden kapandı.** Sayaç yalnız `PixelWorld::set_cell`. Oyun ve fuzz dünya
API’sini kullanır (`set`, `paint_disk` → `set_cell`). `Chunk::set` /
chunk `paint_disk` sayacı atlar ama üretim yolu değil. Drift üretimde
gözlenmedi.

### 10.6 Gaz ömrü yazması uyutmaz

**Hipotez.** Her tick `age_gases` → `set_cell` → `wrote_this_tick` gazlı
chunk’ı sonsuza dek uyanık tutar (sızıntı).

**Neden kapandı.** Kasıt: ömür bitsin. `color_var` 0 olunca hücre EMPTY,
`gas_cells` düşer, yazma durur, 4 tick sonra uyur. Ölümsüz gaz ancak dirty
gazı kapsamazsa (§6.7); bugün FULL.

### 10.7 Gezim sırası +1 gecikme

**Hipotez.** Sağ/üst uyanık, sol/alt uyuyan: uyandırma bu tick kaçmış →
determinizm veya asılı madde.

**Neden kapandı.** Sıra sabit (`cy` dış, `cx` iç); iki koşu bit-bit aynı
(§8 (c)). `promote_awake` FLAG_MOVED siler. Yönlü +1 kare gecikme semantik
ama deterministik. Asılı madde bu yolda fuzz’da çıkmadı — uyanınca düşer.

### 10.8 Dikiş peek’i uyandırmaz

**Hipotez.** `row_has_actor_in_span` komşu 2 sütunu okur ama yazmaz /
uyandırmaz → dikiş hücresi hem skip hem donuk.

**Neden kapandı.** Peek yalnız “bu satırda aktör var, bloğu atlama” için.
Sahip uyanıksa blok zaten `max_block_x/y` ile işlenir. Sahip uyuyorsa
sorun peek değil, §6.3 (sahip uyuyan 2×2 yok). Peek yanlış skip’i önler,
uyandırma kanalı değil.

### 10.9 `wake_chunk` `wrote_this_tick` basmaz

**Hipotez.** Test/bench `wake_chunk` sonrası aynı `end_tick` yeniden uyutur.

**Neden kapandı.** `promote_awake` `sleep_ticks = 0` yapar. `wrote` false
ise `end_tick` sayacı 1’e çeker; `>= 4` değil. Aynı tick yeniden uyku yok.
(`force_sleep_all` ayrı: invariant’ı bilinçli kırar, §6.8.)

### 10.10 Reaksiyon, yeni uyananı aynı tick işler

**Hipotez.** Margolus komşuyu uyandırır, reaksiyon döngüsü eski `awake`
snapshot’ıyla kaçırır (veya tersi: reaksiyon uyandırır, Margolus geçmiştir).

**Neden kapandı.** `apply_reactions` `chunk_meta`’yı yeniden okur; yeni
uyanan asit aynı tick işlenir. Tersi yok: reaksiyon Margolus’tan sonra,
geri sarıp faz çalıştırmaz. Tek yön kabul; kaçırılan kimya gözlenmedi.
