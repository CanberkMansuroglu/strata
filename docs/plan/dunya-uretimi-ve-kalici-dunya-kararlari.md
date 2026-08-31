# Mimari Kararlar: Dünya Üretimi ve Kalıcı Dünya

> Falling-sand oyunu — karar dokümanı #2 (dünya üretimi, erozyon, 7/24 kalıcı sunucu)
> Yol arkadaşı: `mimari-kararlar-fizik-ve-render.md` (stack, çekirdek CA, render kararları orada)
> Vizyon güncellemesi: Oyun 7/24 çalışan bir sunucuda, link ile herkese açık, **kalıcı (persistent) bir dünya** olarak yaşayacak. Dünya zamanla değişir; bir ay sonra dönen oyuncu farkı görür.

---

## 0. Referans Çerçevesi

Hedef birleşim: **Terraria'nın içerik zenginliği + Minecraft'ın sonsuz-chunk mimarisi + Noita'nın prefab dokusu**, üstüne hiçbirinde olmayan **canlı jeoloji** (runtime erozyon).

| Oyun | Alınan ders | Alınmayan |
|---|---|---|
| Minecraft | Chunk-lokal üretim, hiyerarşik determinizm, 1.18 yoğunluk alanı + spline'lar, multi-noise biome | 3D tepeden-üretim mantığı; statik dünya |
| Terraria | Yandan görünüş katman jeolojisi, yeraltı biome'ları, içerik yoğunluğu | Sonlu dünya + tek seferde global üretim (sonsuz X ile uyumsuz) |
| Noita | Prefab/parça enjeksiyonu (Wang-tile bağlantı kuralları), "uyuyan doğum" | — |
| Dwarf Fortress | Ruhen: dünyanın tarihi/telafi hesabı fikri | Tam tarih simülasyonu (kapsam dışı) |

---

## 1. Dünya Boyutları

- **Dikey: SONLU — 32.768 px (2¹⁵).** ~91 ekran boyu (640×360 referansıyla). Gerekirse boyut seçenekleri: 16k / 32k / 64k (boru hattı için tek parametre).
  - 2¹⁵ gerekçesi: Y 15 bite sığar, chunk hesapları bit maskesi, temiz sütun adresleme.
- **Yatay: SONSUZ.** Chunk stream + `f(seed, chunk)` saf üretim.
- Bellek endişesi yok: RAM'de sadece simülasyon balonu; tam sütunlar diskte RLE sıkıştırmalı.

### Dikey katman haritası (bantlar — sınırlar X boyunca düşük frekanslı gürültüyle dalgalanır, cetvel çizgisi yok)

```
Y=32k  ── Uzay/atmosfer sınırı
       ── Gökyüzü adaları bandı (ters yoğunluk önyargısı)
Y≈26k  ── YÜZEY BANDI (± birkaç bin px — erozyonun sahnesi)
       ── Toprak/tortu katmanı (erozyonun biriktirdiği malzeme)
       ── Üst taş (seyrek mağara, yüzeysel cevher)
       ── Derin taş (spagetti+peynir mağara, yeraltı biome'ları)
       ── Dip katman (sert kayaç, büyük boşluklar, tuhaf biome'lar)
Y≈2k   ── Cehennem/dip dünya (lav denizleri, kendi biome seti)
Y=0    ── Kırılamaz taban
```

- Sonlu Y'nin bedava getirdikleri: derinlik-bazlı zorluk eğrisi, ısı alanının taban değeri derinlikle artar (lav bölgeleri kendiliğinden anlamlanır), "dibe ulaşma" hedefi.

---

## 2. Hiyerarşik Determinizm (üretimin iskeleti)

Sonsuz dünyada chunk-aşan yapılar (dağ, nehir, kale) için katmanlı saf fonksiyonlar:

- **Katman 0 — Seed.**
- **MAKRO katman:** çok düşük frekanslı iklim gürültüleri + **yağış/ıslak koridorları** (hangi bölgeler nehir taşır — kıtalar arası tutarlılık).
- **Katman 1 — Bölge planı** (region, ör. 64×64 chunk): `f(seed, region)` → iklim eğrileri, ham yüzey profili, EROZYON GEÇİŞLERİ (Bölüm 4), nehir/göl/şelale planı + debiler, büyük yapı & prefab yerleşimleri. Ucuz, cache'lenir, deterministik.
- **Katman 2 — Chunk üretimi:** `f(seed, chunk, bölge_planı)` → piksel doldurma.
- **Katman 3 — Dekorasyon/feature:** Chunk-aşan özellik kuralı: özelliğin yerleşimi konumsal RNG'den (`hash(seed, x, y)`), **değen her chunk kendi payını bağımsız ve aynı şekilde çizer** (Minecraft feature sistemi deseni).

Determinizm testi genişler: "aynı seed → bit-bit aynı chunk, üretim sırasından bağımsız."

---

## 3. Yüzey ve Biome'lar

### 3.1 Yoğunluk alanı (heightmap YASAK)
- Saf 1D heightmap overhang/mağara ağzı/gökyüzü adası üretemez → **2D yoğunluk alanı:** `yoğunluk(x,y) = gürültü(x,y) + yükseklik_önyargısı(y)`; pozitif=katı.
- Gökyüzü adaları: yüksek irtifada önyargıyı yerel ters çeviren ikinci gürültü katmanı.
- **Spline'lar (Minecraft 1.18 dersi):** ham gürültü → tasarımcı-kontrollü eğriler → falez/plato/ova karakterleri. Spline'lar VERİ dosyasında (oyun tasarımı netleşince kod değil veri değişir).
- Domain warping: araziyi organik kıvrımlarla bükmek için kullanılabilir (2D olduğumuz için gürültü bütçesi bol).
- Overhang gürültüsünün genliği **malzeme sertliğiyle modüle edilir**: yumuşak tortul çılgın çıkıntı yapamaz, sert kaya yapar (görsel mantık = fizik mantığı).

### 3.2 Biome sistemi: iklim modeli, İKİ eksen
- Voronoi-yama YOK → **multi-noise iklim:** sıcaklık / nem / "tuhaflık" düşük frekanslı gürültüler; biome = tablo aralığı eşleşmesi. Çöl tundraya yapışamaz; biome eklemek = tablo satırı.
- **X ekseni:** yüzey biome'ları (iklimden). **Y ekseni:** derinlik katmanları. Kesişim: **yeraltı biome'ları** — `(iklim(x), derinlik(y))` çiftinden okunur (buz mağaraları soğuk bölge altında, mantar mağaraları nemli altında).
- **Geçişler, iki ayrı çözüm:**
  1. *Şekil:* nokta arazi parametreleri = çevre biome'ların mesafe-ağırlıklı ortalaması (önce karıştır, sonra araziye çevir → sınır uçurumu yok).
  2. *Malzeme:* keskin çizgi değil, konumsal RNG'li **dithering şeridi** (kazılınca doğal karışık moloz — bonus).

---

## 4. Üretim-Zamanı Erozyon (bölge planında, KABA profilde)

Konum kararı: erozyon piksel dünyasında DEĞİL, bölge planındaki kaba yüzey profilinde (ör. 8 px'e 1 örnek) çalışır — ucuz, lokal-olmayan etkilere izin verir, deterministik.

- **Adım A — Ham profil:** spline'lı gürültüden.
- **Adım B — Termal erozyon:** her malzemenin **şev açısı** (kum ~30-35°, taş dik); açıyı aşan eğim malzemeyi aşağı kaydırır.
  - Çift kazanç: (1) jeolojik doğru görünüm; (2) **CA'nın kum kuralı aynı açıyı dayattığı için doğan arazi fizikle baştan barışık** → "buglı görünmeme" garantisinin asıl kaynağı: *üretici, simülasyonun denge durumlarını üretir.* Settle geçişi sadece sigorta.
- **Adım C — Hidrolik erozyon:** deterministik damlacıklar (`hash(seed, region, i)`); dik eğimde koparır, düz yerde **tortu bırakır**. Tortu haritası → **malzeme atamasına girdi:** vadi tabanları kum/çakıl/toprak (kazması kolay, fizikli), sıyrılmış sırtlar çıplak kaya. Dünya kendi tarihini oynanışa çevirir.
- **Adım D — Nehir/göl/şelale:** damla izleri → flow accumulation → eşik üstü güzergâh = nehir. Yerel çukur = göl (kapalı çanak + pre-settle kuralı hazır). Dikleşen profil = **şelale** (momentum alanıyla beslenen canlı akış). Nehir yatağına tortudan çakıl/kum döşenir → oyuncu kazarsa nehir GERÇEKTEN yatak değiştirebilir (bunu üretici değil simülasyon halleder).
- **Adım E — Geri besleme:** erozyonlu profil → yoğunluk alanının yükseklik önyargısı.

### Bölge sınırı problemi — apron tekniği
Her bölge, erozyon hesabına komşuların **ham (erozyon-öncesi, deterministik) profillerinden** şerit ekler; damla menzili apron genişliğiyle sınırlı → örtüşen şeritte komşu bölgeler **bit-bit aynı** sonucu bağımsız hesaplar. Menzil-üstü mega-nehirler MAKRO katmandaki yağış koridorlarından gelir.

---

## 5. Falling-Sand'e Özgü Doğum Kuralları

- **Uyuyan doğum:** üretilen chunk statik-uyuyan teslim edilir (dirty değil); kum bile ilk etkileşime kadar katı (Noita deseni). Uyutma mimarisi bunu bedavaya verir.
- **Settle sigortası:** chunk-sonu ucuz kararlılık geçişi (desteksiz tozları kaba oturtma). Termal erozyon sayesinde işi azdır.
- **Sıvılar pre-settled:** kapalı çanaklara, yatay yüzeyli, taşmayan hacimle; üretim-zamanı flood-fill "sızdırıyor mu?" testi → sızdıran mühürlenir/boşaltılır.
- **Kurulmuş saat ilkesi:** üretici sadece manzara değil **potansiyel enerji** yerleştirir — kazınca boşalacak asılı göl, kırılgan destekli sarkıt, açılınca akacak lav odası. Statik dünya değil, oyuncunun tetikleyeceği olaylar üretilir. ("Minecraft'tan ileri" iddiasının üretim ayağı.)

---

## 6. Mağaralar, Prefab, Cevher

- **Taban: gürültü mağaraları** (yoğunluk alanından ikinci alan): "spagetti" (ridged noise sıfır bandı) + "peynir" (düşük frekans büyük boşluk); derinlikle karakter değişir. Chunk-lokal, sonsuz-X uyumlu. Carver/solucan tabanda YOK (chunk-lokallikle arası kötü).
- **Üstü: Noita usulü prefab enjeksiyonu.** Elle çizilmiş piksel parçaları (tapınak odası, kırık kule, lav odası); bölge planında deterministik yerleşim; **Wang-tile bağlantı kuralları** (kenar: açık koridor / kapalı duvar) ile birbirine ve doğal mağaralara eklemlenir. "Her yer aynı çorba" hissinin panzehiri.
- **Cevher:** damar yerleşimi bölge planından; damar şekli konumsal RNG'li küçük gürültü lekeleri.

---

## 7. RUNTIME EROZYON — Kalıcı Dünyanın Kalbi

Vizyon: 7/24 sunucuda Niagara benzeri bir şelaleye 1 ay sonra gelen oyuncu **aşınmayı görmeli**. Oyun hızında (gerçek jeolojiden hızlı), ama oyuncuyu cezalandırmadan.

### 7.1 Üç vitesli simülasyon
| Vites | Nerede | Ne yapar |
|---|---|---|
| 1 — Aktif | Oyuncu balonları (60 Hz) | CA + momentum alanı; aşınma gerçek zamanlı işler |
| 2 — Jeoloji tick'i | Yüklü ama uzak chunk'lar (dakikada birkaç kez) | Kalıcı-akış bölgelerinde (plan biliyor) aşınma sayaçları ilerler; temporal LOD scheduler'ına takılır |
| 3 — Catch-up | Diskte uyuyan chunk'lar | Yüklenirken `erode(chunk, Δt, akış_haritası)` **tek seferde, deterministik** (debi × süre × sertlik; `hash(seed,x,y,jeolojik_dönem)` ile yer seçimi). Bir aylık aşınma sıfır CPU-ayı ile |

**Ortak aşınma (wear) modeli şartı:** üç vites aynı modeli farklı hızlarda çevirir — gözle görülen aşınma ile catch-up aşınması aynı karakterde olmalı.

### 7.2 Aşınma modeli
- Materyal tablosuna **sertlik** sütunu: tortu/kum çok yumuşak → taş sert → obsidyen ~ölümsüz.
- Aşınma yalnız **akı (flux) eşiği** aşılınca: momentum alanından okunan akış gücü eşik üstündeyse temas piksellerine olasılıksal (hash-deterministik) aşınma. Durgun göl kıyı yemez; çağlayan yer.
- **Niagara mekaniği bedava:** çarpma noktası en yoğun akı → taban oyulur (undercut) → üst tabaka askıda → **bağlantılılık analizi** kopuşu görür → **rigid body** olarak çöker → şelale geriler. Özel kod değil; mevcut sistemlerin (aşınma + bağlantılılık + body) doğal birleşimi.
- **Korunum:** kopan malzeme yok olmaz → askıda tortu olarak akışa biner → yavaşlayan yerde çökelir (delta/kum adası büyür). Değişim iki yönlü görünür; dünya kendini öğütmez, malzemeyi taşır.
- **Zaman ölçeği tek katsayı**, sunucu konfigünde: ör. "yoğun şelale ayda ~yarım ekran geriler; sıradan nehir ayda birkaç px derinleşir." Canlıda ayarlanabilir; etkinliklerde (yağmur sezonu ×5) oynanabilir.

### 7.3 Oyuncu dengesi ("olmalı ama sinir bozucu olmamalı")
- **Köken (provenance) biti** (piksel bayraklarında): doğal / oyuncu-yerleşimli.
- Kurallar:
  1. **Oyuncu malzemesi aşınmaz** (tuğla, kalas, işlenmiş taş → sertlik sınıfı "aşınmaz"). Köprün bir ay sonra duruyor.
  2. **Doğal zemin aşınır — yapının altındaki dahil.** Kum faleze ev yapanın evi aşınmaz ama falez oyulur → ev rigid body olarak düşer. Adil dram: **okunabilir ve önlenebilir** (taş temele in; kıyıyı işlenmiş taşla kapla — aşınmaz malzeme doğal zemini akıştan fiziksel korur, istinat duvarı gerçekten çalışır).
  3. **Yarıçap koruması YOK, kural koruması VAR.** "Yapı çevresi donsun" çözümleri canlılığı öldürür. Mesaj: "dünyayı durduramazsın ama yönlendirebilirsin" → topluluk set çeker, dünya olayı bedavaya çıkar.
- **Emniyet supabı:** catch-up erozyonu, oyuncu-yerleşimli piksel yoğunluğu yüksek chunk'larda otomatik yavaşlar (ör. ×0.25). Canlı tanıklıkta tam dram; uykuda telafi frenli ("döndüm, her şey ölmüş" hissini engeller).
- Runtime'da V1 kapsamı: hızlı/dramatik aşınmalar (asit, lav) + akı-eşikli su aşınması. Yavaş "her şey ufalanır" jeolojisi bayrak olarak kapalı; oyun tasarımıyla birlikte değerlendirilecek.

---

## 8. Kalıcı Dünyanın Mimari Sonuçları

- **Seed'in rolü:** yalnız doğumu belirler; sonrası kayıtlı durum (dünya dosyası otorite). Determinizm yatırımı yine kritik: catch-up, replay/debug, sunucu-istemci senkronu ona yaslanır.
- **Headless sunucu:** `sand_core/sim/body` render'sız sunucu binary'sinde aynen çalışır (Rust + crate ayrımının meyvesi). İstemci: render+input. Sunucu: otorite.
- **Dünya dosyası = sürekli yazılan veritabanı:** RLE sıkıştırmalı bölgesel dosyalar (Minecraft region ruhu) + chunk'lar + aşınma sayaçları + jeolojik saat damgaları + periyodik flush.
- **Jeolojik saat:** dünyanın gerçek-zamana bağlı takvimi; sunucu dursa bile Δt hesaplanır; catch-up buradan okur.
- **Plan güncellenir:** büyük değişimlerde (şelale yarım ekran geriledi) bölge planındaki akış haritası güncellenir → catch-up ile aktif sim aynı gerçeği görür.

---

## 9. Güncel Üretim Boru Hattı

```
MAKRO: iklim + yağış koridorları (çok düşük frekans)
BÖLGE: ham profil → termal erozyon (şev açıları) → hidrolik erozyon
       (deterministik damlalar, apron'lu) → tortu haritası →
       nehir/göl/şelale planı + debiler → yapı & prefab yerleşimi
CHUNK: yoğunluk alanı (erozyonlu önyargı + sertlik-modüleli overhang)
       → mağara oyma (spagetti+peynir) → malzeme ataması (derinlik ×
       iklim × TORTU + dithering) → cevher → sıvı yerleştirme
       (pre-settled, sızdırmazlık testi) → prefab enjeksiyonu →
       dekorasyon (sınır-aşan feature kuralı) → settle sigortası →
       UYUYAN chunk teslim
RUNTIME: vites 1/2/3 aşınma (ortak wear modeli) → dünya dosyası +
       jeolojik saat → plan güncelleme
```

---

## 10. Açık Konular / Sonraki Tartışmalar

- [ ] **Aşınma modelinin sayısal tasarımı:** sertlik tablosu, akı eşiği, üç vitesin ortak formülü, catch-up matematiği.
- [ ] **Damlacık erozyonu algoritması:** parametreler, apron matematiği, determinizm testi.
- [ ] **Spline tasarımı:** kıtasallık/tepelik/tuhaflık eğrileri; falez-plato-ova karakterleri.
- [ ] **Biome-malzeme paleti şeması:** derinlik × iklim × tortu → malzeme tablosu (veri formatı: RON/TOML).
- [ ] **Ağ senkronu ve sunucu mimarisi:** falling-sand veri senkronu (ne, ne sıklıkta, nasıl sıkıştırılır) — büyük tartışma, dünya üretimi bitince.
- [ ] **Dünya dosyası formatının detayı:** bölge dosyaları, flush stratejisi, sürümleme.
- [ ] Prefab formatı + Wang-tile bağlantı kuralları + editör ihtiyacı.
- [ ] Runtime yavaş-jeoloji bayrağı (oyun tasarımıyla birlikte).
- [ ] Dünya boyutu seçenekleri (16k/32k/64k) sunulacak mı.
