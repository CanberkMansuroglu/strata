# Uyku / uyanma v2 — durum makinesi

S1 tasarımı. Girdi: `docs/notes/sleep-wake-audit.md`. Anayasa: fizik-render
§3 (chunk, dirty, uyku), §4.1 (Margolus, kilitsiz faz-içi paralellik),
§4.5 (determinizm), §5 (CPU sahipliği). S2/S3/S4 bu belgenin üzerine biner;
bu dilim onları yapmaz, kapılarını kapatmaz.

---

## 1. Ne değişti (bir bakışta)

Eski makine üç yama üzerine kuruluydu: yapışkan `FLAG_MOVED` + yalnız-uyanık
temizlik, yazma-tetiklemeli uyandırma, `quiesce_settled_liquids` yüzey taraması.
Audit (a) kanıtlı, (b) yapısal. v2:

| Eski | v2 |
|---|---|
| `FLAG_MOVED` uyurken kalır; temizlik unutulur | aynı latch; temizlik **kapıya bağlı** — `begin_tick` (uyanık), `end_tick` (uyku), `force_sleep_all`, `wake_chunk` (asleep→awake). Üçüncü yol yok |
| Uyandırma 4–5 yol, `promote_awake` yan etkileri dağınık | tek kapı `wake_chunk_idx` |
| Dikiş 2×2 yalnız sahip uyanıksa | örtüşen **herhangi** uyanık chunk işler (kanonik işlemci) |
| Sınır şeridi 4-komşu | Chebyshev: köşe yazımı 8-komşu (köşegen dahil) |
| Quiesce yüzey/kuyu sezgiseli | **yok**. Idle = işlenen bloklar `wrote_this_tick` üretmedi |
| Uyanışta dirty FULL | S3: yazım+şerit rect; uyku eşiğinde askı include |

Kare-paritesi (`moved ≡ flags.bit0 == tick.bit0`) denendi ve **reddedildi**:
istiflenmiş yoğunluk-swap'te her tick çiftin biri "done" görünür, kum suda
asılı kalır (`sand_sinks_in_water`). Argüman: §2.2.

---

## 2. Durumlar ve alanlar

İki durum: **uyanık** / **uyuyan**. Üçüncü durum yok.

### 2.1 `ChunkMeta` (S1)

| Alan | Anlam | Kim yazar |
|---|---|---|
| `awake` | Bu tick **iç** Margolus + reaksiyon + gaz yaşlanması | yalnız `wake_chunk_idx` (true), `end_tick` / `force_sleep_all` (false) |
| `sleep_ticks` | Ardışık yazmasız uyanık tick | `wake_chunk_idx` → 0 (yalnız asleep→awake); `end_tick`: yazdıysa 0, yoksa +1 |
| `wrote_this_tick` | Bu tick **ilerleme** yazması veya `keep_awake_no_dirty` | `begin_tick` → false; `note_write(..., progress=true)` / `keep_awake_no_dirty` → true |
| `dirty` | Tarama kutusu. S1: uyanışta invalid ⇒ **FULL** (S3 borcu) | `wake_chunk_idx`, `note_write` include, `end_tick` uyurken INVALID |
| `dirty_gen` | GPU nesil | `wake_chunk_idx` FULL basınca, her `note_write` |
| `liquid_cells` / `gas_cells` | Sayaç | `PixelWorld::write_cell` |

`wrote_this_tick` **yalnızca ilerleme**. Quiesce onu yalanlamaz.
Başarısız dispersion/RNG `set_cell` çağırmaz → yazma değildir.
Yalnız yatay sıvı: `set_cell_no_progress` (§6) — dirty var, sayaç artmaya devam.

### 2.2 Hücre `flags` bit 0 — yapışkan latch, unutulmaz temizlik

```
moved(cell)          ≡  (cell.flags & FLAG_MOVED) != 0
with_moved()         :  flags |= FLAG_MOVED
clear_moved_flags()  :  flags &= !FLAG_MOVED   // tüm hücreler
```

Anayasa §4.1: 4 Margolus fazı × bit = 1 hücre/tick. Latch bu semantiği taşır.

**Neden parite değil.** `moved ≡ (flags&1)==(tick&1)` istiflenmiş iki hücrede
(kum üstte su altta) her tick tam birinin paritesi "done" olur; `try_density_swap`
`top_done \|\| bot_done` ile çıkar; swap hiç tamamlanmaz. Latch + tick-başı
temizlik bu kiliti üretmez: her `step` uyanık chunk'ta bitleri sıfırlar, çift
serbestçe yer değiştirir.

**Temizlik dört kapı — başka yol yok:**

| Kapı | Ne zaman | Neden |
|---|---|---|
| `begin_tick` | uyanık chunk | bu tick'in "henüz hareket etmedi" başlangıcı |
| `end_tick` | `awake → false` | INV-A: uyuyan hücrede latch kalamaz |
| `force_sleep_all` | test/bench | aynı invariant; audit §6.8 kapanır |
| `wake_chunk_idx` | asleep→awake | force_sleep artığı / uyanışta sızıntı yok |

Boya / `set` / reaksiyon / gaz yaşlanması `flags=0` basar (CA bitmedi veya
tick dışı). CA hareketi `with_moved()`.

Uyuyan chunk simüle edilmez; bitleri `end_tick` zaten silmiştir. Uyanınca
`wake_chunk_idx` bir kez daha siler, `begin_tick` uyanıkken her tick siler.

---

## 3. Bir tick'in sırası

```
begin_tick                         // wrote=false; uyanık chunk FLAG_MOVED sil
for cy, cx (sabit sıra):
  if !awake: skip                  // uyuyan chunk döngüye girmez
  if dirty.valid:
    rect = expand_dirty_for_seams(block_aligned(dirty))   // S1: pratikte FULL
    for 4 Margolus fazı:
      apply_phase(owned dirty)
      apply_borrowed_seams         // sahip uyuyan, örtüşen 2×2 — aşağıda
  else:
    for 4 faz: apply_borrowed_seams
apply_reactions                    // awake && dirty.valid && liquid>0
                                   // + uyuyan komşu şerit asidi (Chebyshev)
age_gases                          // awake && dirty.valid && gas>0
end_tick                           // idle sayacı / uyku + FLAG_MOVED sil
debug_assert INV-A/B               // yalnız debug_assertions
tick += 1
```

Boya hâlâ tick **arasında** (`advance_timestep` `on_frame`).

---

## 4. Geçiş tetikleyicileri

### 4.1 Uyuyan → uyanık — tek kapı

Her uyandırma `wake_chunk_idx`:

```
if already awake: return          // sleep_ticks'e dokunma
clear_moved_flags()               // INV-A / uyanış sızıntısı
awake = true
sleep_ticks = 0
// S3: FULL yok. Dirty yazım/şerit include ile dolar.
register_awake(idx)               // sıralı worker listesi
```

Kim çağırır (hepsi bu kapıdan):

| Tetikleyici | `wrote_this_tick` | Not |
|---|---|---|
| `set_cell` → `note_write(progress=true)` | evet | Asıl yol. Sınırda komşu şerit |
| `set_cell_no_progress` | hayır | Dirty+uyanış var; idle sayacı durmaz |
| Sınır şeridi (Chebyshev) | komşuda `progress` ile | Köşe: köşegen chunk da |
| `keep_awake_no_dirty` | evet | Bekleyen asit. S3: hücre dirty'ye girer; `dirty_gen` artmaz |
| `wake_chunk` (test/bench) | hayır | ardından `sleep_ticks=0` (zaten uyanıksa da) |
| `wake_only` | — | `force_sleep_all` + `wake_chunk` |

`note_write` uyanık chunk'ta `sleep_ticks` sıfırlamaz — `end_tick` yazdıysa
sıfırlar. `begin_tick` `wrote`'u indirdikten sonra bu tick'in yazması
`end_tick`'te sayacı yönetir.

### 4.2 Köşegen uyandırma

Yazılan hücre `(lx,ly)` için, `BORDER_WAKE_PX` Chebyshev komşuluğundaki
**her** chunk uyanır. Kenar: 1 eksen komşu. Köşe (`lx<2 && ly<2` vb.):
üç komşu — iki eksen + bir köşegen. Böylece dünya `(127,127)` yazımı
`(1,1)` chunk'ını da uyandırır (audit §6.9).

Şerit dirty'si hâlâ halo (komşuda 2 px); S3 rect'i küçültünce bu halo
kalır.

### 4.3 Uyanık → uyuyan

Yalnız `end_tick` (ve test `force_sleep_all`):

```
if wrote_this_tick: sleep_ticks = 0
else if awake:
    sleep_ticks += 1
    if sleep_ticks >= SLEEP_AFTER_TICKS:   // 4
        if hanging in chunk:               // S3-sleep-hang (INV-B kapısı)
            dirty.include(hanging); stay awake
        else:
            awake = false
            dirty = INVALID
            clear_moved_flags()            // INV-A
```

`force_sleep_all` askıda maddeyi bilinçli uyutabilir (test kurulum); latch'i
**silerek** INV-A'yı tutar. `step` sonu `debug_assert` INV-B'yi yakalar;
testler uyanış+adım sonrası yeşil kalacak şekilde kuruludur.

### 4.4 Quiesce yok

`quiesce_settled_liquids` / `chunk_still_dynamic` / `clear_wrote_this_tick`
silindi. Yüzey taraması, sütun farkı, kuyu yok.

Idle tanımı: uyanık chunk bu tick `wrote_this_tick` basmadı (ilerleme
`set_cell` veya `keep_awake_no_dirty` yok).

---

## 5. Kanonik dikiş işlemcisi (INV-B-i)

2×2 bloğun dünya köşesi `(wx,wy)`. Örtüşen chunk'lar, dört hücrenin
chunk koordinatlarının kümesi (1–4).

**İşlemci:** örtüşen **uyanık** chunk'lar arasında `(cy, cx)` sırasına
göre ilk (gezim sırasıyla aynı: `cy` dış, `cx` iç). Hiç uyanık örtüşen
yoksa blok bu tick işlenmez.

Sonuçlar:

- Eski sahiplik (sol / alt) **her iki taraf uyanıkken** korunur: sol
  küçük `cx`, alt küçük `cy` → aynı blok aynı tick'te aynı yerde çalışır.
  Köken chunk uyanıksa her zaman kanoniktir (`(cy,cx)` minimum).
- Sahip uyuyor, komşu uyanık: komşu işlemci olur, bloğu **kendi** faz
  döngüsünde çalıştırır (`apply_borrowed_seams`). Atlanan dikiş yok.
- Köşe 2×2: dört chunk'tan herhangi biri uyanıksa kanonik olan işler.

Uyuyan komşu sınır asidi (reaksiyon, Margolus sonrası) aynı örtüşme kuralını
izler: uyanık taraf tarar. Aynı hücre iki komşudan görünürse tick'te **bir**
`react_acid_cell` (`HashSet` ilk görülen `(cy,cx)` sırası).

Uyanık chunk, dirty rect'inden bağımsız olarak, uyuyan komşuya taşıan
örtüşme bloklarını da dener (S1 dirty FULL olduğu için çoğu zaman zaten
içeride; kural S3'te de tutulacak).

---

## 6. Yatay sıvı ve idle (quiesce'in yerini doldurur)

Yatay `Water|Empty` swap görsel düzleşmenin parçasıdır; kural olduğu gibi kalır
(şev/düzleşme testleri). Quiesce yüzey taraması yok.

**KARAR S1-progress:** `update_block` düşme / çapraz / yoğunluk / gaz yazımını
`set_cell` (idle sıfırlar) ile işler. **Yalnız** yatay sıvı değiştiyse
`set_cell_no_progress`: dirty+uyandırma var, `wrote_this_tick` yok.
Böylece hi-lo>1 iken çapraz hâlâ "ilerleme"dir; yüzey filmi slosh'u 4 tick'te
uyutur — geometrik tarama değil, yazım sınıfı.

---

## 7. Invariant argümanları

### INV-A — uyuyan chunk'ta hareket-latch'i olan hücre olamaz

Latch yalnızca CA `with_moved` ile basılır. Uyku **yalnız** `end_tick` veya
`force_sleep_all` ile olur; her iki yol `clear_moved_flags` çağırır.
Uyuyan chunk'a yazı `write_cell` → `wake_chunk_idx` (önce sil, sonra uyan,
sonra yaz) — yazı uyanıkken durur. `begin_tick` uyanık latch'i her tick
sıfırlar; unutulacak "üçüncü temizlik" yoktur çünkü üçüncü yol derlenmez.

Quiesce yok: `wrote_this_tick` yalanlanıp aynı tick'te uyumak mümkün değil.
Eski (a) penceresi (quiesce × `end_tick`, latch kalır) yapısal kapalı.

`debug_assertions` ve fuzz uyuyan chunk'ta `FLAG_MOVED` tarar.

### INV-B — hareket edebilecek hücre uyku yüzünden süresiz askıda kalamaz

Üç kural birlikte:

**(i) Örtüşme işlemcisi.** Dikiş/köşe 2×2, örtüşen herhangi bir chunk
uyanıksa kanonik işlemcide çalışır. "Sahip uyuyor, blok yok, uyanık
komşunun hücresi bile duruyor" deliği yapısal kapalı. Altı boşalan
dikiş hücresi bu tick (veya gezim sırası yüzünden +1, audit S5) düşer;
`set_cell` sahibi `wake_chunk_idx` ile uyandırır.

**(ii) Chebyshev sınır.** Sınır-şerit yazımı köşegen dahil örtüşen her
chunk'ı uyandırır. Köşe 2×2'nin dördüncü chunk'ı uyanmadan kalmaz.

**(iii) Idle = ilerleme yazmadı.** Chunk ancak uyanıkken N tick
`wrote_this_tick` basmazsa uyur. Askıda `falls_down` (altı boş) olan hücre
`begin_tick` latch'i sildikten sonra düşer ve `set_cell` yazar → sayaç
sıfırlanır, uyuyamaz. İç bölgede "altı boşaldı" ancak aynı chunk yazarsa
olur; yazma zaten uyanık tutar. Yatay-only slosh `wrote` basmaz ama
`falls_down` + alt boş düşmedir (`set_cell`), slosh değil.

`force_sleep_all` (iii)'ü bilinçli ihlal eder; sonraki `step` debug'da
INV-B patlatır. Üretim yolu bu helper'ı çağırmaz.

Kenar-şerit taraması (uyanık hücre, komşu uyuyor) 1-tick in-flight yüzünden
yanlış pozitif verir: hücre bu tick düşecek, `end_tick` henüz işlemedi.
INV-B taraması **yalnız uyuyan chunk** — donma orada kalır.

### INV-C (yan ürün) — tek kapı

Uyandırma durum alanlarını (`awake`, `sleep_ticks`, FLAG_MOVED) yalnız
`wake_chunk_idx` yazar. Dirty S3'te yazım/şerit `include` ile dolar; invalid
iken FULL basılmaz. `note_write` / şerit / `keep_awake` / bench hepsi
uyandırma kapısından geçer. Audit "uyanışta eski durum sızması": latch
uyanışta silinir.

---

## 8. S2 (kapandı)

Aynı-faz çapraz peek: `docs/notes/phase-independence-s2.md`. Faz dış /
chunk iç, iki dalga (compute `&PixelWorld` + deferred yazım). S1
kanonik işlemci ve INV-A/B aynı. S4 rayon bu argümana biner.

---

## 9. Bekçiler

- Varsayılan `cargo test`: kısa fuzz (512 adım + yağ gölü probe) + INV-A/B.
- `#[ignore]` uzun fuzz (2048 tick): `cargo test -- --ignored`.
- `debug_assertions`: her `step` sonunda INV-A (`FLAG_MOVED` uyuyan chunk'ta
  yok) ve INV-B (uyuyan chunk'ta `falls_down` + altı boş yok).

---

## 10. Kapsam dışı (S1)

S1'de: gerçek dirty rect, bitplane skip, rayon. S3 dirty+perf kapandı
(`docs/notes/s3-dirty-rect-perf.md`). S4 rayon. Görsel kum/su karakteri:
şev, düzleşme `hi-lo≤2`, dikiş sürekliliği — mevcut davranış testleri.
