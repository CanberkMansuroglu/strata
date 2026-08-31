# Mimari Kararlar: Fizik, Simülasyon ve Render

> Falling-sand (piksel fiziği) oyunu — teknik karar dokümanı
> Durum: Dünya üretimi (seed tabanlı prosedürel) henüz tartışılmadı, ayrı dokümana gelecek.
> Hedef: Noita'dan daha performanslı ve daha güzel; uzun vadede 3D voksele taşınabilir zihinsel model.

---

## 0. Proje Vizyonu ve Kısıtlar

- **Tür:** 2D pixel art, her pikselin fiziği olan falling-sand oyunu (Noita/Powder Toy ailesi).
- **Uzun vade:** Aynı mimari desenlerin 3D voksel versiyonuna taşınması (chunk, uyutma, bağlantılılık→rigid body, checkerboard/blok paralellik desenleri bilinçli olarak 3D'ye çevrilebilir seçildi).
- **Geliştirme modeli:** AI destekli kod üretimi → keskin modül sınırları, otomatik test ve benchmark altyapısı birinci sınıf vatandaş.
- **Kıyas çıtası:** Noita (2019, ~427×242 sanal çözünürlük, CPU-only, deterministik değil). Hedef: her eksende ölçülebilir şekilde üstüne çıkmak.

---

## 1. Dil ve Teknoloji Yığını

| Katman | Karar | Gerekçe |
|---|---|---|
| Dil | **Rust** | C++ ile aynı performans ligi; borrow checker AI'ın en sık yaptığı hata sınıflarını (UAF, data race) derlemede yakalar → "derleyici hatası → AI'a geri besle" döngüsü UB-debug döngüsünden kat kat verimli. Ekosistem tam ihtiyaca oturuyor (wgpu, Rapier, rayon, Bevy). Zig/Odin: ekosistem ve AI eğitim verisi zayıf. C++: performans tavanı eşit ama sessiz UB riski AI iş akışında pahalı. |
| Motor | **Bevy** (2D) | ECS + render + asset + input bedava; pre-1.0 API kırılmaları AI'a migration yaptırılarak yönetilebilir. Render kendi soyutlamamızın arkasında → gerekirse wgpu'ya inilebilir. Alternatif (meşru): minimal wgpu+winit. |
| Fizik (rigid body) | **Rapier2D** | Deterministik mod var, Rust-native. Noita'nın Box2D köprüsündeki titreme/tünelleme sorunlarını SDF tabanlı köprüyle aşacağız (Bölüm 5). |
| CA simülasyonu | **Kendi motorumuz** | Projenin kalbi; hazır kütüphanesi yok. |
| Paralellik | **rayon** (+ bevy_tasks) | Blok-CA fazları içinde chunk-paralel. |
| Profiling | **tracy + criterion** | Benchmark'lar 1. günden; her mimari karar ölçülerek verilir. |

### ECS kullanım kuralı
- **Pikseller entity DEĞİLDİR.** Piksel dünyası elle optimize edilmiş özel bir resource (`PixelWorld`).
- Entity olanlar: chunk metadata'sı, rigid body'ler, oyuncu, particle emitter'lar, item'lar (binlerce şey, milyonlarca değil).

---

## 2. Çözünürlük ve Görsel Çerçeve

- **Sanal çözünürlük: 640×360** (Katana Zero referansı).
  - 16:9; 1080p'ye ×3, 1440p'ye ×4, 4K'ya ×6 → her yaygın ekrana **tam sayı ölçek**.
  - 480×270 elendi (1440p'ye 5.33× kesirli ölçek), 320×180 elendi (falling-sand için fazla kaba tane).
  - Noita'nın ~427×242'sinden daha ince tane → görsel üstünlüğün ilk adımı.
- **Simülasyon hücresi = sanat pikseli (1:1).** Kum, tile ve sprite'lar aynı ızgarada yaşar.
- **UI/font native çözünürlükte**, ayrı katman (standart hibrit).
- **Render zinciri:**
  - Dünya 640×360 render target'a çizilir → ekrana nearest/point sampling, tam sayı katsayı, gerekirse letterbox.
  - **Kamera:** dünya çizimi tam sayı piksel; kameranın kesirli kısmı son büyütme aşamasında ofset olarak uygulanır (adımlama da titreme de yok). **M0'da kurulacak** — sonradan eklemek acılı.
  - Işıklandırma ve su-birleştirme efektleri 640×360 target **üzerinde** çalışır (native çözünürlükte yumuşak efekt + blok piksel karışımı "ucuz HD filtre" görünümü verir — yasak).
- Dünya zaten texture'dır: chunk başına GPU texture, sadece dirty rect'ler `write_texture` ile güncellenir. Meshing/LOD derdi yok; bütçe simülasyona akar.

---

## 3. Dünya Temsili (Bellek)

- **Chunk'lı düz grid** (64×64 veya 128×128 chunk). Octree/SVO yok: sürekli mutasyona uğrayan dünyada O(1) yazma + cache locality şart.
- **Piksel başına ~4 bayt, SoA düzeni:**
  - Materyal ID (u8/u16), durum bayrakları (u8, frame-parity "güncellendi" biti dahil), renk varyasyonu (u8 — Noita'nın dokulu görünümünün sırrı).
  - Hız/yaşam gibi alanlar piksele KONMAZ → particle sistemine veya kaba alanlara gider.
- **Bitplane'ler (Noita'yı geçme aracı #1):** kategori başına bit düzlemleri ("boş", "sıvı", "yanıcı", "hareket edebilir"...). 64 hücre = 1 u64.
  - "Bu şeritte hareket edebilecek bir şey var mı?" → `row != 0`, tek karşılaştırmayla 64 hücre atlanır.
  - Kural kararları toplu bit işlemiyle: `can_fall = sand_row & !occupied_below`.
  - Dirty rect *içinde bile* u64-sıçramalı gezinme → durağan-ama-dirty bölgelerde 10-50× kazanç.
- **Chunk başına:** dirty rect (min/max değişen bölge) + uyku sayacı. Komşudan sızıntı → uyandırma (en hata-yatkın yer; testleri erken yaz).
- **İkincil alanlar kaba çözünürlükte:**
  - Isı: 4×4 piksele 1 hücre, difüzyon + materyal tablosundan faz geçişleri (su→buhar, kum→cam).
  - Sıvı momentum/basınç: 8×8 piksele 1 hücre (Bölüm 4).
- Bellek ölçeği: 5×5 ekranlık balon (3200×1800 ≈ 5.76M hücre) × 4B ≈ **23 MB** — önemsiz.
- **Dünya üretimi API sözleşmesi (şimdiden):** `f(seed, chunk_koordinatı) → chunk` **saf fonksiyon**, global duruma bakmaz. Sonsuz dünya bu sayede sonradan acısız gelir.

---

## 4. Simülasyon Mimarisi

### 4.1 Çekirdek: Blok-CA (Margolus komşuluğu) — Noita'yı geçme aracı #2
Klasik in-place taramanın (Noita) yerine 2×2 blok CA; ızgara her fazda 1 piksel kayar.
Tek kararla üç kazanç:
- Bloklar bağımsız → **kilitsiz mükemmel paralellik** (checkerboard'a bile gerek kalmaz).
- Tanımlı güncelleme sırası → **tam determinizm**.
- Bloklar = iş grupları → **GPU'ya birebir taşınabilir** (kapı açık, V1 hedefi değil).
- Yön yanlılığı yapısal olarak yok (Noita'nın tarama-yönü asimetrileri çözülür).
- Bedel: kuralların blok diline çevrilmesi; uzun menzilli yayılım birkaç faza bölünür. **Kabul edildi.**

### 4.2 Materyal sistemi
- Kategoriler: toz / sıvı / gaz / katı / enerji-etkileşim.
- Davranışlar: düşme, çapraz kayma, yanlara yayılma (dispersion rate), yoğunluk sıralı yer değiştirme (yağ suyun üstüne), reaksiyonlar.
- **Reaksiyonlar veri tablosunda, kodda değil** (asit+taş→boşluk; kıvılcım+yağ→alev). Yeni materyal = tablo satırı (Powder Toy dersi).

### 4.3 Grid ↔ Particle geçişi (birinci sınıf mekanizma)
- Yüksek hız kazanan piksel grid'den çıkar → balistik particle (pozisyon+hız) → çarpınca grid'e geri yazılır.
- Patlama enkazının, sıçrayan suyun kaynağı budur; motorun en karakteristik "his" mekanizması.

### 4.4 Zamanlama — Noita'yı geçme aracı #3
- **Temporal LOD:** yakın halka 60 Hz, orta 20 Hz, dış 5 Hz. Uzaktaki lav *akmaya devam eder* (Noita'da donar). Halka sınırındaki chunk'lar bir üst halkanın hızında güncellenir (akış tutarlılığı).
- **Frame bütçeli scheduler:** "8 ms bütçe, öncelikle harca, artanı devret." Büyük patlamada FPS düşmez; uzak simülasyon 1-2 frame gecikir (fark edilmez).
- **Simülasyon balonu:** hedef 5×5+ ekran; dışı dondurulup diske stream edilir.

### 4.5 Determinizm (1. günden)
- Rastgelelik global RNG'den değil → **konumsal RNG:** `hash(seed, x, y, frame)`.
- Blok-CA faz sırası sabit.
- Otomatik test: "aynı seed + aynı input = bit-bit aynı dünya."
- Kazanç: replay, regresyon testi, ileride lockstep multiplayer kapısı.

### 4.6 Sıvılar — Noita'yı görsel olarak geçme aracı
- Taban: CA sıvı kuralları + **sıkışabilirlik hilesi** (hücre >1.0 su tutabilir, fazlalık itilir → seviye eşitleme, fışkırma; neredeyse bedava).
- Üstü: **kaba momentum/basınç alanı** (8×8'e 1 hücre, GPU compute'ta shallow-water benzeri). CA kuralı çapraz seçerken bu alandan yön yanlılığı alır → akıntı, dalga, geri çekilme.
- Render: ekran-alanı su birleştirme (metaball/blur + refraksiyon), 640×360 target üzerinde.
- **FLIP/PBF V1'de YOK** (grid'le melezlemesi zor, ölçeklenmez). Motor oturduktan sonra sınırlı "vitrin suyu" olarak denenebilir.

---

## 5. Rigid Body Katmanı (piksel↔gövde köprüsü)

Noita pipeline'ının iyileştirilmiş hali:
1. Rigid piksel kümesinin dış hattı **marching squares** ile çıkarılır.
2. **Douglas-Peucker** ile basitleştirilir.
3. **Rapier2D**'ye tek gövde olarak verilir (500 piksellik parça = 1 body, 500 değil).
4. Pikseller her frame gövde transform'una göre grid'e boyanır (kimyasal olarak hâlâ piksel: yanar, erir).
5. Piksel kopunca hat yeniden çıkarılır; flood fill ile bölünme → iki body.
6. Yerleşen gövde statik grid'e **geri donar** (grid → body → grid döngüsü kapanır).

**Noita'dan farklar:**
- Gövde başına **SDF** tutulur → çarpışma testleri ve kopma tespiti hızlı+kararlı; titreme/tünelleme yok.
- Yeniden boyama sadece gövde hareket ederken + dirty rect disipliniyle.

---

## 6. CPU / GPU Bölüşümü

**Altın kural:** veri sahipliği tek tarafta; sınır asenkron geçilir. CPU→GPU akışı ucuz; senkron GPU→CPU geri okuma zehir.

| CPU | GPU |
|---|---|
| Çekirdek blok-CA, materyal reaksiyonları | Render, ışıklandırma (2D ray/jump-flood) |
| Rigid body köprüsü, grid↔particle | Isı difüzyonu, gaz/duman adveksiyonu |
| Oyuncu etkileşimi, gameplay okumaları | Sıvı momentum alanı |
| | Dekoratif particle'lar |

- GPU alanlarının sonuçları kaba çözünürlükte, 1-2 frame gecikmeli, asenkron okunur — gameplay için yeterli.
- Blok-CA sayesinde çekirdeğin GPU portu ileride mümkün; mimari buna kapatılmıyor, V1'de yapılmıyor.

---

## 7. Hedef Metrikler (benchmark'larla takip edilecek)

| Metrik | Noita (~2019) | Hedef (modern 8-16 çekirdek) |
|---|---|---|
| Sanal çözünürlük | ~427×242 | **640×360**, tam sayı ölçek |
| Görünür hücre | ~103K | ~230K (daha ince tane) |
| Aktif hücre kapasitesi @60fps | ~yüzbinler | **5-10M+** (görünür ekranın tamamı hareket etse bütçenin %3-5'i) |
| Simülasyon balonu | birkaç ekran | **5×5+ ekran**, temporal LOD'lu |
| Determinizm | yok | tam |
| Sıvı | taneli, momentumsuz | akıntılı, dalgalı, birleşik yüzey |
| Frame kararlılığı | patlamada düşer | bütçeli scheduler ile sabit 60 |

---

## 8. Modül Yapısı (Cargo workspace)

```
game/
├── crates/
│   ├── sand_core/    # Grid, chunk, bitplane'ler, materyal tablosu, dirty rect,
│   │                 # konumsal RNG. Bağımlılığı YOK — en çok test edilen crate.
│   ├── sand_sim/     # Blok-CA kuralları, faz scheduler, temporal LOD,
│   │                 # frame bütçesi, particle sistemi, kaba alanlar (ısı, momentum).
│   ├── sand_body/    # Marching squares, Douglas-Peucker, SDF, Rapier köprüsü,
│   │                 # donma/çözülme.
│   └── game/         # Bevy app: render target zinciri, kamera, input, UI.
├── assets/
└── benches/          # criterion — 1. günden. AI çıktısının otomatik hakemi.
```

(3D'ye geçişte `sand_mesh` ve `sand_gen` eklenir; iskelet korunur.)

---

## 9. Milestone Planı

| M | İçerik | Çıkış kriteri |
|---|---|---|
| **M0** | Blok-CA + bitplane çekirdeği (tek chunk, kum+taş); render target + tam sayı ölçek + kamera kesir-ofseti; determinizm testi | Pencerede akan kum; "aynı seed = aynı dünya" testi yeşil |
| **M1** | Chunk'lı dünya, dirty rect + uyutma, su/yağ/gaz, reaksiyon tablosu | **1M+ hareketli hücre <16ms** |
| **M2** | rayon paralellik, temporal LOD, frame bütçeli scheduler, grid↔particle (patlamalar) | Patlamada FPS sabit |
| **M3** | Rigid body pipeline (marching squares → Rapier → geri donma), SDF köprüsü | Fıçı yuvarlanır, yanar, kopar, donar |
| **M4** | Kaba ısı alanı, yanma/erime/donma zincirleri, sıvı sıkışabilirlik + GPU momentum alanı, su render'ı | Sıvılar görsel olarak Noita'yı geçer |
| **M5** | Simülasyon balonu + disk stream | → **Dünya üretimi tartışmasının kapısı** (seed tabanlı, Minecraft-vari; ayrı doküman) |

---

## 10. Açık Konular / Sonraki Tartışmalar

- [ ] **Dünya üretimi:** seed tabanlı prosedürel üretim (sıradaki konu). Sözleşme hazır: saf `f(seed, chunk)` + konumsal RNG.
- [ ] Blok-CA kural setinin somut tasarımı (kum/su/gazın 2×2 Margolus diline çevirisi, faz şeması).
- [ ] Bitplane bit-düzeni ve u64-sıçramalı güncelleme döngüsü iskeleti.
- [ ] Chunk boyutu seçimi (64 vs 128) — benchmark'la karar.
- [ ] Işıklandırma tekniği seçimi (ray-march vs jump flood) — M4 civarı.
- [ ] Ses/partikül gibi ikincil sistemler — kapsam dışı, sonra.
