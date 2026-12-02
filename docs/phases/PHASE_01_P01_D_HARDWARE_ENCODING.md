# Phase 01 / P01-D — Sprzętowe kodowanie wideo (PoC) — raport

**Status: WYKONANE (Task 006, część B) i DOMKNIĘTE W OGRANICZONYM ZAKRESIE (Task 007, 2026-12-01, §15).** Historyczne wyniki Task 006 (§1–§14) zachowano bez zmian, łącznie z FAIL D04 i D07–D10. Zatwierdzenie dotyczy wyłącznie zakresu z §15.5; **nie twierdzimy, że wszystkie pierwotne scenariusze przeszły.** Phase 01 nie jest ukończona; P01-B/C/E–F nie rozpoczęte. Wszystkie liczby pochodzą z wykonanych pomiarów (`perf-results/task006/`, katalog ignorowany przez Git; ścieżki w §13). Brak wyników wymyślonych; to, czego nie zmierzono, jest wymienione w §12.

Powiązania: [ADR 0009](../adr/0009-hardware-encoding-path.md) (wybór ścieżki: Media Foundation, asynchroniczne sprzętowe MFT — wybór badawczy, nie ostateczna architektura), [DECISIONS D-034](../DECISIONS.md), [RESEARCH.md](../RESEARCH.md), [UNSAFE_INVENTORY](../UNSAFE_INVENTORY.md), skrypty `scripts/run-p01d.ps1` (kryteria zarejestrowane w nagłówku przed pomiarami), `scripts/run-p01d-supplement.ps1`, `scripts/measure-manifest-ext.ps1`.

## 1. Wynik w skrócie

- **Działa co najmniej jedna sprzętowa ścieżka zintegrowana z workerem capture — dwie:** NVENC (RTX 3060) i AMD VCN (AMD Radeon iGPU), H.264 1920×1080@60: WGC → Frame Scheduler → pula tekstur → konwersja BGRA→NV12 na GPU → sprzętowy MFT → pakiety → ograniczony odbiornik (D04: NVIDIA 3587/3589 klatek zaakceptowanych, AMD 3365/3365; strumienie dekodują się bez komunikatów błędu; PTS ze slotów schedulera).
- **V4 potwierdzone licznikami silników per PID i LUID** dla obu GPU w H.264 (D06): NVIDIA `7|VideoEncode` ≈ 22,0% średnio (baseline bez kodowania 0%), AMD `6|Video Codec 0` ≈ 16,9% (baseline 0%).
- **Test integracyjny 10 minut 1080p60 (D11, NVENC H.264 VBR 20/30 Mb/s): PASS** — CPU worker+supervisor+harness **0,049% mocy maszyny** (próg 10%), 35 935 z 35 966 klatek zaakceptowanych (99,914%), 23 pominięte sloty (0,064%), pamięć prywatna workera +3,1 MiB po rozgrzewce, uchwyty STABLE.
- **FAIL (zachowane):** **D04** (AMD→AMD z kodowaniem: 236 pominiętych slotów na 3601, 6,6% > 0,1%); **D07–D09 i D10** w ujęciu formalnym (usterka mojego skryptu, §11 — dane rozmiarów poprawne, PSNR/SSIM uzupełnione osobnym pomiarem 30-sekundowych próbek: 14/14 PASS).
- **Nie zmierzono / nie zrobiono:** czas GPU konwersji (§12), HEVC przez worker, HEVC V4, AMF HEVC 240 s, VMAF, AV1 (tylko rozpoznanie), B-klatki, dowód zero-copy.
- Budżet części B: ok. **77 min** ścianowo (limit 75 min + 10 min dodatkowej zgody właściciela na uzupełnienie jakości); rozliczenie w §2.

## 2. Zgody, budżet, identyfikowalność

Zgody właściciela (Task 006, [D-033](../DECISIONS.md)): NVENC i AMF, zapis syntetycznych nagrań w `perf-results` (≤ 8 GiB, rezerwa ≥ 25 GiB, nagranie ≤ 20 min), ≤ 75 min pomiarów części B; **dodatkowo +10 min** (zgoda udzielona w trakcie zadania na uzupełnienie PSNR/SSIM). Brak zgody na: push, commit kodu P01-D, instalację SDK, aktualizacje sterowników/systemu, gry, audio. Nie zainstalowano żadnego SDK ani biblioteki; nie zmieniono ustawień Windows ani globalnej preferencji GPU.

Rozliczenie czasu (ścianowo; dziennik `perf-results/task006/budget-ledger.csv` sumuje tory równoległe osobno, więc jego sumy są zawyżone):

| Pozycja | Min |
|---|---|
| przebiegi kontrolne (`-Mini`, bez manifestu — nie wyniki) | 9,7 (dziennik) |
| wstępne uruchomienia diagnostyczne (smoke, rate control, HEVC; poza dziennikiem, szacunek) | ≈ 3 |
| oficjalne D01–D06, D11–D15 (jeden runner) | 25,5 |
| oficjalna macierz D07–D09 (dwa tory równolegle, ścianowo) | 26,6 |
| nieudany przebieg uzupełniający (brak funkcji w skrypcie, §11) | 5,9 |
| uzupełnienie jakości (dwa tory, po dodatkowej zgodzie) | 4,4 |
| ręczna analiza zachowanych plików | ≈ 1,5 |
| **Razem** | **≈ 77** |

Uwaga o dzienniku: wiersze D0789 w `budget-ledger.csv` mają separator tysięcy w liczbie sekund (`1,542.6` i `1,598.8` — usterka formatowania `{0:N1}`, która psuje parsowanie CSV; wartości: 1542,6 s tor NV i 1598,8 s tor AMD, czyli 25,7 i 26,6 min). Pozostałe wiersze są poprawne.

Identyfikowalność ([D-028](../DECISIONS.md)): kolejność fmt → pełna bramka `-Strict` (PASS=16, 169 testów debug i release) → testy negatywne bramek (58 przypadków, 0 niezgodnych) → zamrożenie → build release → manifest podstawowy `manifest-b.json` (57 źródeł, 5 plików konfiguracji, 11 binariów, 8 skryptów) i **manifest rozszerzony** `manifest-b-ext.json` (sterowniki GPU, wersje/hashe `nvEncodeAPI64.dll` i `amfrt64.dll`, 8+9 faktycznie załadowanych modułów enkodera, `ffmpeg`/`ffprobe`, adaptery i LUID-y bieżącego uruchomienia, brak SDK) → pomiary → weryfikacja po pomiarach. Weryfikacja przed i po **każdego normalnie zakończonego** runnera: manifest PASS, manifest rozszerzony PASS (29 faktów identycznych); dwa nieudane runnery uzupełnienia (§11.3) zweryfikowały tylko stan przed przebiegiem. Uzupełnienie użyło manifestów `manifest-b2.json` (nieudany pierwszy przebieg; po poprawce skryptu **nieaktualny** — weryfikacja końcowa daje oczekiwane FAIL „script changed”) i `manifest-b3.json` (PASS po przebiegu i na koniec zadania; te same źródła `794AC991978C…` i binaria co `manifest-b`, dodany nowy skrypt). Weryfikacja na koniec zadania: `manifest-b` PASS, `manifest-b3` PASS, manifest rozszerzony PASS. Ustawienia enkodera odczytane ze sterownika, konfiguracje źródeł, parametry nagrań i hashe plików wynikowych są w plikach wyników (`raw_sha256`, `mp4_sha256`).

Środowisko: Windows 11 Pro (R-19), Ryzen 5 5600H, NVIDIA GeForce RTX 3060 Laptop (LUID tego uruchomienia `0x00000000_0x000124B9`, VEN_10DE) i AMD Radeon Graphics (`0x00000000_0x0001159D`, VEN_1002); sterowniki, daty i hashe bibliotek — `manifest-b-ext.json`. NVENC API 13.1 raportowane przez sterownik, AMF runtime 1.4.31.0, MFT sprzętowe: H.264 = `NVIDIA H.264 Encoder MFT`, `AMDh264Encoder`; HEVC = `NVIDIA HEVC Encoder MFT`, `AMDh265Encoder`.

## 3. Zrealizowana architektura PoC (szczegóły decyzji: ADR 0009)

`worker (WGC) → Frame Scheduler (CFR, sloty QPC) → Lease tekstury BGRA (pula ≤ 4) → Nv12Converter (D3D11 Video Processor, BT.709, zakres 16–235) → pierścień 8 tekstur NV12 → MfEncoder (MFT sprzętowy, async) → pakiety → Sink (plik .h264/.h265 + plik boczny PTS)`.
Wszystko na jednym urządzeniu D3D11 adaptera przechwytywania; brak odczytu klatki do CPU; kolejki ograniczone (pierścień 8, w locie < 7, nadmiar = odrzucenie i zliczenie); drain przy zakończeniu; limit rozmiaru zatrzymuje zapis; brak ścieżki programowej (jawny błąd `worker_init_error … no software fallback`). Dodatkowo `mf-encode` (zasilanie syntetyczne bez WGC: sceny SIMPLE/DYNAMIC generowane na GPU) do macierzy rate control.

Kopie GPU na klatkę: kopia schedulera (tekstura WGC → tekstura puli) + jedna konwersja BGRA→NV12; wewnętrzne kopie sterownika/MFT **nieobserwowalne (NIEZWERYFIKOWANE)** — **nie twierdzimy zero-copy**.

Odkrycia z pomiarów (D02/D05, wpływ na projekt):
1. **O dostępnym MFT decyduje preferencja GPU procesu**: w procesie na GPU zintegrowanym działa `AMDh264Encoder`, a `NVIDIA H.264 Encoder MFT` kończy aktywację `E_UNEXPECTED (0x8000FFFF)`; z wyeksportowaną wskazówką `NvOptimusEnablement` odwrotnie (AMD: `E_OUTOFMEMORY 0x8007000E`). Stąd binaria `*-dgpu`. Wskazówka dotyczy wyłącznie procesu; żadnych ustawień Windows nie zmieniono.
2. `MFTEnum2` z `MFT_ENUM_ADAPTER_LUID` **nie filtruje** po adapterze na tych sterownikach — wybór po identyfikatorze dostawcy MFT.
3. D3D11 Video Processor: tekstura wejściowa wymaga `RENDER_TARGET` obok SRV (samo SRV → `E_INVALIDARG` na NVIDIA).
4. NVIDIA MFT: `AVEncMPVDefaultBPictureCount` = „Not implemented” (B-klatki niedostępne); AMD przyjmuje 0.

## 4. Kryteria i wyniki scenariuszy (D01–D15)

Kryteria: nagłówek `scripts/run-p01d.ps1` (zarejestrowane przed pomiarami). „Czysty strumień” = sprzętowy MFT zgodny z producentem adaptera, pakiety = klatki zaakceptowane, remux `-c copy` dekoduje się bez żadnego komunikatu błędu (`ffmpeg -v error` puste, exit 0), `ffprobe -count_frames` = pakiety, kodek/rozmiar/`pix_fmt` zgodne, PTS z pliku bocznego dokładnie `floor(k·10⁷/fps)` i rosnące, pierwszy pakiet kluczowy, odstęp kluczowych ≤ 2×GOP, PSNR ≥ 20 dB (próg sanity).

| ID | Zakres | Status | Dowód (skrót) |
|---|---|---|---|
| D01 | inwentarz enkoderów | **PASS** | NVENC API 13.1; AMF 1.4.31.0; MFT H.264: AMD + NVIDIA; HEVC: AMD + NVIDIA; AV1 tylko rozpoznanie (nie tworzono enkodera) |
| D02 | NVENC H.264 smoke, 600 klatek, CBR 20 Mb/s | **PASS** | 600/600 pakietów, 21,18 Mb/s, PSNR 32,45 dB, SSIM 0,908, init 70 ms |
| D03 | AMF H.264 smoke, 600 klatek | **PASS** | 600/600, 20,06 Mb/s, PSNR 31,28 dB, SSIM 0,887, init 122 ms |
| D04 | integracja capture→scheduler→enkoder, 60 s/dostawcę | **FAIL** | NVIDIA: wszystkie kontrole PASS (3587/3589, 0 pominiętych slotów, 2 odrzucone = 0,056%). **AMD: `skipped_slots_le_0_1pct` FAIL — 236 pominiętych slotów (6,6%)**; pozostałe kontrole AMD PASS (3365/3365, 0 odrzuconych) |
| D05 | macierz adapterów render→capture+encode, 20 s | **PASS** | NV→NV, AMD→NV, NV→AMD, AMD→AMD: wszystkie czyste strumienie; pominięte sloty 0 / 1 / 3 / **88** (§6) |
| D06 | V4 per PID i LUID | **PASS** | NVIDIA `7|VideoEncode` 21,998% (max 22,56%), AMD `6|Video Codec 0` 16,888% (max 17,20%); baseline 0% |
| D07–D09 | macierz rate control × scena × kodek, 240 s | **FAIL (formalnie)** | usterka skryptu (§11); dane rozmiarów poprawne (§7); jakość uzupełniona (§8) |
| D10 | walidacja strumieni + jakość | **FAIL (formalnie)** | strumienie 240 s: `failed=[]` dla 14/14 (bez PSNR); PSNR/SSIM na 240 s tylko dla 1 strumienia (ręcznie); uzupełnienie próbek 30 s: **14/14 PASS** |
| D11 | 10 min integracyjnie, NVENC H.264 VBR 20/30 | **PASS** | §9 |
| D12 | przeciążenie i kolejki | **PASS** | §10 |
| D13 | zakończenie, drain, timeout, awarie | **PASS** | §10 |
| D14 | limity rozmiaru i dysku | **PASS** | `stopped_by_size_limit`, strumień 4 020 358 B przy limicie 4 000 000 B (+1 pakiet), 813 klatek odrzuconych po limicie, sesja `normal_end`, wolne 280,2 GiB, dane wideo 2,78 GiB |
| D15 | niepoprawna konfiguracja | **PASS** | 11 przypadków: exit 2 (feed) / 64 (worker), komunikat, brak strumienia, brak procesów |

Interpretacja D04: kryterium zarejestrowane (≤ 0,1% pominiętych slotów) — wynik AMD jest FAIL i pozostaje FAIL. Porównanie z przebiegami bez kodowania i z innymi kombinacjami (§6) wskazuje na korelację z obciążeniem iGPU, **nie dowodzi przyczyny**.

## 5. D04 — integracja (60 s, wejście: DYNAMIC 1080p60, VBR 20/30 Mb/s, GOP 120)

| | NVIDIA (RTX 3060, `mf-worker-dgpu`) | AMD (iGPU, `mf-worker`) |
|---|---|---|
| Klatki zaoferowane / zaakceptowane / pakiety | 3589 / 3587 / 3587 | 3365 / 3365 / 3365 |
| Odrzucone przez enkoder/konwerter; kolejka (pierścień) | 2 (0,056%); 0 | 0; 0 |
| Max klatek w locie | 1 | 1 |
| Scheduler: nowe / powtórzone / **pominięte sloty** | 3333 / 256 / **0** | 3343 / 22 / **236** (232 przedziały) |
| Średni bitrate | 19,93 Mb/s | 20,03 Mb/s |
| Opóźnienie submit→pakiet p50 / p95 / max | 10,5 / 15,5 / 29,4 ms | 16,2 / 32,1 / 50,7 ms |
| Koszt CPU konwersji (submit) średnia / p95 / max | 0,05 / 0,09 / 0,18 ms | 0,22 / 0,28 / 4,76 ms |
| Koszt CPU `ProcessInput` (submit) średnia / p95 / max | 0,70 / 0,91 / 6,6 ms | 0,45 / 0,47 / 20,8 ms |
| Klatki kluczowe; dekodowanie klatek | 30; 3587 | 29; 3365 |
| Luki w PTS (sloty) | 2 (= odrzucone) | 236 (= pominięte sloty) |
| Pamięć prywatna workera / CPU workera (% maszyny) | 138,1 MiB / 0,041% | 80,8 MiB / 0,018% |

PTS pakietów to podzbiór PTS slotów z dziennika schedulera w obu przypadkach (kontrola `pts_subset_of_slot_pts` PASS); osi czasu **nie deklarujemy jako ścisłego CFR** — luki są liczone.

## 6. D05 — macierz adapterów (render → capture+encode; 20 s; VBR 20/30 Mb/s)

| Render | Capture+encode | MFT | Klatki | Śr. bitrate | Opóźnienie p50 | Pominięte sloty | Uwagi |
|---|---|---|---|---|---|---|---|
| NVIDIA | NVIDIA | NVIDIA H.264 | 1189 | 20,00 Mb/s | 8,8 ms | 0 | to samo urządzenie |
| AMD | NVIDIA | NVIDIA H.264 | 1188 | 20,05 Mb/s | 5,8 ms | 1 | okno renderowane na AMD, przechwycone i kodowane na NVIDIA (kompozycja DWM) |
| NVIDIA | AMD | AMDh264Encoder | 1198 | 20,02 Mb/s | 14,3 ms | 3 | |
| AMD | AMD | AMDh264Encoder | 1112 | 20,02 Mb/s | 16,2 ms | **88** | wszystkie obciążenia na iGPU |

Uwaga: przebieg bazowy bez kodowania na AMD (D06, 30 s) miał 2 pominięte sloty z 1759, a przebieg bazowy NVIDIA 1 z 1786. Pominięte sloty o skali setek występują wyłącznie w układzie, w którym **ta sama iGPU** renderuje scenę DYNAMIC, przechwytuje, konwertuje i koduje. Niezweryfikowana hipoteza: rywalizacja o zasoby iGPU (generator sceny, kopia WGC, konwersja, VCN). Wymaga pomiaru w kolejnym zadaniu (np. źródło renderowane na dGPU, kodowanie na iGPU = wiersz NVIDIA→AMD: 3 pominięte sloty).

## 7. Macierz rozmiarów i bitrate (D07–D09; 14 400 klatek = 240 s, 1920×1080@60, GOP 120, bez B-klatek)

Wszystkie 14 strumieni: 14 400 klatek (ffprobe), 120 klatek kluczowych, najdłuższy odstęp 120, 0 luk w PTS, dekodowanie bez komunikatów, `failed=[]`. Rozmiar: B = bajty, MB = 10⁶ B, MiB = 2²⁰ B. Odchylenie = (średni − 20 Mb/s)/20 Mb/s dla trybów z celem 20 Mb/s. „Okno 1 s / 5 s” = największy bitrate w oknie startującym na pakiecie. Jakość (kolumna PSNR/SSIM) = **próbka 30 s** (1800 klatek, 9 klatek referencyjnych) z §8; wyjątek oznaczony. **Rozmiary z próbek 30 s nie zastępują rozmiarów 240 s.**

### Tabela J — Enkoder | Kodek | Scena | Rate control | Ustawienia (odczytane ze sterownika) | Rozmiar | Bitrate | Metryki jakości

| Enkoder | Kodek | Scena | Rate control (żądanie) | Ustawienia zastosowane (sterownik) | Rozmiar (B / MB / MiB) | Śr. / okno 1 s / okno 5 s [Mb/s] | Odchylenie od 20 Mb/s | PSNR / SSIM (próbka 30 s) |
|---|---|---|---|---|---|---|---|---|
| NVIDIA | H.264 | SIMPLE | CQP 23 | tryb 3 (Quality), QP 23, Mean 7,33 / Max 21,99 Mb/s (wartości domyślne sterownika), GOP 120 | 5 940 603 / 5,94 / 5,67 | 0,198 / 0,257 / 0,232 | — | 56,18 dB / 0,99933 |
| NVIDIA | H.264 | SIMPLE | VBR 20/30 | tryb 1, Mean 20, Max 30, QP 26 (stan sterownika), GOP 120 | 19 231 269 / 19,23 / 18,34 | 0,641 / 0,857 / 0,778 | −96,8% | 76,30 dB / 0,99999 |
| NVIDIA | H.264 | SIMPLE | CBR 20 | tryb 0, Mean 20, Max 21,99, QP 26, GOP 120 | 24 657 713 / 24,66 / 23,52 | 0,822 / 1,026 / 0,987 | −95,9% | 79,53 dB / 0,99999 |
| NVIDIA | H.264 | DYNAMIC | CQP 23 | jak wyżej | 1 800 753 160 / 1800,75 / 1717,33 | 60,025 / 65,707 / 63,786 | — | 39,22 dB / 0,97391 |
| NVIDIA | H.264 | DYNAMIC | VBR 20/30 | jak wyżej | 598 086 297 / 598,09 / 570,38 | 19,936 / 27,833 / 21,383 | −0,3% | 32,28 dB / 0,90643 |
| NVIDIA | H.264 | DYNAMIC | CBR 20 | jak wyżej | 601 512 085 / 601,51 / 573,65 | 20,050 / 24,058 / 22,292 | +0,3% | 32,19 dB / 0,90527 |
| NVIDIA | HEVC | SIMPLE | VBR 20/30 | tryb 1, Mean 20, Max 30, QP 26 | 24 838 296 / 24,84 / 23,69 | 0,828 / 1,028 / 0,988 | −95,9% | 75,90 dB / 0,99999 |
| NVIDIA | HEVC | DYNAMIC | VBR 20/30 | jak wyżej | 608 612 383 / 608,61 / 580,42 | 20,287 / 28,444 / 22,127 | +1,4% | 33,12 dB / 0,90729 |
| AMD | H.264 | SIMPLE | CQP 23 | tryb 3, QP 23, Mean/Max 20 Mb/s (nie używane przy CQP), GOP 120, B = 0 | 10 289 497 / 10,29 / 9,81 | 0,343 / 0,429 / 0,406 | — | 61,63 dB / 0,99974 |
| AMD | H.264 | SIMPLE | VBR 20/30 | tryb 1, Mean 20, Max 30, QP 25, B = 0 | 27 535 616 / 27,54 / 26,26 | 0,918 / 1,149 / 1,101 | −95,4% | 82,71 dB / 0,99999 |
| AMD | H.264 | SIMPLE | CBR 20 | tryb 0, Mean 20, Max 20, QP 25, B = 0 | 600 092 039 / 600,09 / 572,29 | 20,003 / 20,003 / 20,003 | 0,0% (**dopełnia do 20 Mb/s**) | 82,74 dB / 0,99999 |
| AMD | H.264 | DYNAMIC | CQP 23 | tryb 3, QP 23 | 2 921 822 991 / 2921,82 / 2786,47 | 97,394 / 108,371 / 105,615 | — | 41,00 dB / 0,98250 |
| AMD | H.264 | DYNAMIC | VBR 20/30 | tryb 1, Mean 20, Max 30, QP 25 | 600 140 130 / 600,14 / 572,34 | 20,005 / 27,648 / 20,770 | 0,0% | 31,17 dB / 0,88542 |
| AMD | H.264 | DYNAMIC | CBR 20 (przebieg odzyskany, patrz niżej) | tryb 0, Mean 20, Max 20, QP 25 | 600 126 853 / 600,13 / 572,33 | 20,004 / 25,609 / 20,480 | 0,0% | 31,19 dB / 0,88571 (30 s); **31,54 dB / 0,88923 (240 s, 10 klatek)** |

Wnioski (ograniczone do tej maszyny, scen syntetycznych i sterowników z manifestu):
- Cele 20 Mb/s w VBR/CBR **na scenie DYNAMIC** są utrzymane w średniej (−0,3…+1,4%), ale **okno 1 s przekracza cel** o 20–40% (NVIDIA CBR 24,06; AMD CBR 25,61; VBR do 27,8 — poniżej limitu szczytowego 30 Mb/s).
- Na scenie SIMPLE enkodery **nie dopełniają** do celu (NVIDIA ≈ 0,64–0,83 Mb/s), **z wyjątkiem AMD CBR, które dopełnia do 20,003 Mb/s** (600 MB na 240 s zawartości prawie statycznej). Ma to znaczenie dla sterowania rozmiarem pliku w trybie CBR.
- **CQP 23 nie jest porównywalne między dostawcami**: DYNAMIC NVIDIA 1,80 GB (60,0 Mb/s) vs AMD 2,92 GB (97,4 Mb/s); jakość próbki: 39,2 vs 41,0 dB. Wspólna wartość QP ≠ wspólny rozmiar ani jakość.
- Stosunek SIMPLE : DYNAMIC przy CQP 23: NVIDIA 1 : 303, AMD 1 : 284.
- Przy tym samym bitrate (20 Mb/s) na DYNAMIC: NVIDIA H.264 32,2–32,3 dB / SSIM 0,905–0,906; AMD 31,2 dB / 0,885; NVIDIA HEVC 33,1 dB / 0,907 (+0,84 dB względem H.264 NVIDIA VBR w próbce; jedna próbka, n = 1, bez przedziału ufności).
- Niezmierzone: AMF HEVC w macierzy 240 s (tylko 300 klatek diagnostycznie: AMD HEVC działa); B-klatki; CRF/ICQ.

**Przebieg „AMD H.264 DYNAMIC CBR 240 s”:** w oficjalnej macierzy został przerwany (§11); wykonano go ponownie w ramach uzupełnienia (14 400 klatek, 572,3 MiB, średnia 20,004 Mb/s). Walidacja strumienia wykonana **ręcznie** na zachowanych plikach: dekodowanie `ffmpeg -v error` — puste, exit 0; `ffprobe`: H.264 High, 1920×1080, yuv420p, `tv`, 14 400 klatek; PSNR/SSIM z plików referencyjnych pozostawionych przez skrypt; SHA-256 surowego strumienia `865D008B…EE55`, MP4 `DB04C0DC…523E`. Kontroli „sidecar PTS” skryptem dla tego jednego strumienia nie wykonano (brak w wynikach) — status tego wiersza: **dane poprawne, walidacja częściowa**.

## 8. Jakość — uzupełnienie (`run-p01d-supplement.ps1`, 1800 klatek, 9 klatek referencyjnych/strumień)

Referencja = klatka NV12 z wyjścia konwertera (ta sama, którą dostaje enkoder), dekodowana klatka o tym samym indeksie; `ffmpeg -lavfi "[0][1]psnr;[0][1]ssim"` (dekodowana pierwsza, referencja druga). Kryteria (zarejestrowane przed uruchomieniem, w nagłówku skryptu): czysty strumień, pakiety = klatki, ≥ 5 klatek porównanych, PSNR ≥ 20 dB. **Wynik: 14/14 PASS** (NV 8/8, AMD 6/6). Wartości PSNR/SSIM w tabeli J; minimalne PSNR w próbce: NV DYNAMIC VBR 31,75 dB, AMD DYNAMIC VBR 30,59 dB. To są **próbki 30 s** (nie pełne strumienie); wartości na klatkach referencyjnych nie opisują całego strumienia. VMAF (opcjonalny) — NOT RUN. PSNR/SSIM wysokie (> 75 dB) na scenie SIMPLE oznaczają niemal bezstratne odwzorowanie płaskich obszarów, nie „lepszy enkoder”.

## 9. D11 — test integracyjny 10 min (NVENC H.264 VBR 20/30, DYNAMIC, 1080p60, GOP 120)

| Wskaźnik | Wynik |
|---|---|
| Sesja | `normal_end`, 600,5 s, 2398 heartbeatów (0 odrzuconych), job pusty, wyjście potwierdzone |
| Klatki: zaoferowane / zaakceptowane / pakiety | 35 966 / 35 935 (99,914%) / 35 935 |
| Odrzucone przez enkoder/konwerter; kolejka (pierścień) | 31 (0,086%); 0 |
| Scheduler: nowe / powtórzone / pominięte sloty | 33 087 / 2879 / **23** (0,064%; 6 przedziałów; najdłuższy powtórzony ciąg 2) |
| Luki w PTS strumienia | 54 = 23 pominięte + 31 odrzuconych (zgodność) |
| Max klatek w locie | 1 (limit 7) |
| Opóźnienie submit→pakiet p50 / p95 / p99 / max | 10,6 / 15,8 / 16,7 / 45,9 ms |
| Koszt CPU konwersji (submit) śr. / p95 / max | 0,049 / 0,094 / 4,8 ms |
| Koszt CPU `ProcessInput` śr. / p95 / max | 0,70 / 0,84 / 324,6 ms (1 próbka powyżej zakresu histogramu) |
| CPU worker (% maszyny / % jednego rdzenia) | 0,046% / 0,556% |
| CPU supervisor / harness / generator źródła (% maszyny) | 0,000% / 0,003% / 0,093% (generator = artefakt testowy, nie część produktu) |
| **CPU łączne worker+supervisor+harness (próg 10%)** | **0,049% mocy maszyny** (12 wątków logicznych) |
| Pamięć prywatna workera | `WARMUP_THEN_STABLE`, wzrost po 60 s rozgrzewki +3,09 MiB (próg 8 MiB); WS max 63,3 MiB |
| Uchwyty workera | `STABLE` (515 → 509); supervisor 99 → 99 |
| Silniki GPU workera (LUID NVIDIA) | `7|VideoEncode` 22,01% (max 22,63%), `0|3D` 3,10% (max 3,97%) |
| Pamięć GPU (proces, LUID NVIDIA) | dedykowana 75,3 → 92,2 MiB; współdzielona 11,1–11,4 MiB (baseline 30 s bez kodowania: 50,3 / 0,8 MiB) |
| Zapis strumienia | 1 490 565 361 B w 600 s = 2,37 MiB/s; klatek kluczowych 300 (GOP 120); najdłuższy odstęp 120 |
| Hashe | raw `AD36266F…0555`, MP4 `B7CB5CA5…55BE` (pliki usunięte po rejestracji hashy — limit 8 GiB, §13) |

Zastrzeżenie: harness (profil `Gpu`) mierzy **worker**; dla procesu źródła i supervisora użyto profilu `Standard`. Koszt GPU konwersji (silnik wideo/3D) **nie jest odseparowany** (§12).

## 10. D12–D13 — przeciążenie i zakończenia

**D12** (NVENC, 20 s każdy): (a) odbiornik opóźniony o 40 ms na wyjście: 480 klatek zaoferowanych = zaakceptowanych, **709 pominiętych slotów** (scheduler nie nadrabia — zgodnie z zasadą), max w locie 1, leased 0; (b) enkoder nieobsługiwany 1500 ms co 5 s (hak testowy): 1189 zaoferowanych, 917 zaakceptowanych, **272 odrzucone i policzone**, max w locie 1, strumień czysty, luki w PTS = odrzucone (272). Kolejki ograniczone w obu przypadkach.

**D13** (NVENC): `cancel` po 6 s → `cancelled`, stop→exit 75,9 ms, drain OK, 315/315 klatek dekodowanych; `timeout` 5 s → `timeout`, 70,4 ms, 252/252; **awaria workera (kill)** → `killed_by_test`, częściowy strumień dekoduje się do ostatniego pakietu (288 klatek, bez komunikatów dekodera), kolejna sesja po awarii `normal_end` (348 pakietów, czysty strumień); **zamknięcie źródła** → `source_lost:window_gone`, drain OK, 302 pakiety; **brak sprzętowego enkodera** (`--enc-test-vendor 0x8086`) → `worker_init_error: hardware encoder initialisation failed (no software fallback): no hardware H.264 encoder MFT for vendor VEN_8086`, brak strumienia. Brak procesów pozostałych (Q-17).

## 11. Defekty narzędzi i incydenty procesu (zgłoszone, nie ukryte)

1. **Nadpisana zmienna w `run-p01d.ps1` (D0789):** `foreach ($p in $plan)` nadpisało `$P` (PowerShell nie rozróżnia wielkości liter) → puste `$P.frames` i `$P.refs`: nie zrzucono klatek referencyjnych (brak PSNR/SSIM w macierzy 240 s), a warunek wiersza `packets -eq $P.frames` był zawsze fałszywy → **14 wierszy ma formalny status FAIL**, choć strumienie są czyste (kryteria zarejestrowane nie zostały zmienione; wiersze nie zostały „przepisane na PASS”). Ta sama klasa błędu (`$v`/`$V`) wystąpiła wcześniej w przebiegach kontrolnych i została wykryta wtedy.
2. **Zabicie cudzego kodowania:** koniec scenariusza jednego toru (`Stop-MfLeftovers` zabija procesy `mf-*` po nazwie) przerwał ostatnie kodowanie drugiego toru (AMD DYNAMIC CBR) w oficjalnej macierzy. Obejście strażnikiem zewnętrznym (zawieszenie runnera AMD) było niewystarczające (kodowanie nadal trwało, gdy runner NV zakończył). Przebieg powtórzono w uzupełnieniu (§7). **Nowy skrypt uzupełniający nie zabija procesów po nazwie.**
3. **Nieudany pierwszy przebieg uzupełniający:** w skrypcie brakowało funkcji `Test-MfVendorMatch` (wykryta po zakończeniu kodowań); dopisana, utworzony nowy manifest, przebieg jakości powtórzony.
4. **Szczyt zajętości danych wideo:** równoległe pliki surowe i MP4 dla CQP DYNAMIC na obu torach groziły przekroczeniem 8 GiB; zmierzony szczyt ≈ 6,1 GiB; usunąłem **surowe** `.h264` (nieużywane przez kolejne kroki; hashe zarejestrowane) w katalogu zadania po sprawdzeniu ścieżki. Limit nie został przekroczony.
5. Pliki D11 (`d11-nv.h264/.mp4`, 2,8 GiB) usunięte po rejestracji hashy (limit 8 GiB). Wszystkie usunięte pliki leżały w `perf-results/task006/partB/video` utworzonym przez zadanie.

## 12. Czego nie zmierzono, ograniczenia i niewiadome

- **Czas GPU konwersji BGRA→NV12: NOT MEASURED** — zapytania znaczników czasu wokół `VideoProcessorBlt` zwracały 0 (praca silnika wideo nie jest objęta licznikiem 3D); koszt CPU konwersji (submit) jest zmierzony (§5, §9), koszt GPU dostępny wyłącznie jako obciążenie silników procesu.
- **HEVC przez worker (integracja)** i **V4 dla HEVC:** NOT RUN (HEVC zmierzone wyłącznie headless w macierzy; V4 tylko dla H.264). AMF HEVC: tylko diagnostyczne 300 klatek, bez oficjalnego wyniku. **AV1:** tylko rozpoznanie (D01 nie tworzy ani nie wymusza enkodera AV1 i nie sprawdza MFT AV1); status możliwości AV1 sprzętowego: NIEZWERYFIKOWANY.
- **VMAF:** NOT RUN. **B-klatki / lookahead:** niedostępne w MFT NVIDIA; reguła „w locie < RING−1” ważna wyłącznie bez nich.
- **Zero-copy:** brak dowodu; wewnętrzne kopie sterownika nieobserwowalne.
- NVIDIA H.264 (MFT) nie zapisuje informacji VUI o zakresie/macierzy kolorów (`ffprobe`: brak `color_range`); AMD H.264 i NVIDIA HEVC: `tv` (zakres ograniczony); macierz kolorów `unknown` w każdym. Kolor weryfikowany pomiarem względem konwertera (PSNR/SSIM), nie metadanymi.
- **Kontener:** MP4 jest remuxem technicznym (`-framerate 60 -c copy`), poprawnym dla strumieni bez luk; przy lukach prawdą o czasie jest plik boczny PTS. Docelowego muxera nie dotyczy P01-D.
- **Resize** źródła w trakcie sesji nie jest obsługiwany (klatki o innym rozmiarze odrzucane i liczone).
- **Jedna maszyna, sceny syntetyczne, n = 1 na konfigurację** (brak powtórzeń, brak przedziałów ufności); brak gier, HDR, pełnego ekranu wyłącznego, anty-cheatu, audio. D04 AMD→AMD: przyczyna pominiętych slotów niezbadana.
- Wyniki ważne dla wersji sterowników i systemu z lokalnego manifestu rozszerzonego.

## 13. Dowody i polecenia

Wyniki: `perf-results/task006/partB/results-p01d-integration.json` (D01–D06, D11–D15), `results-p01d-lane-nv.json`, `results-p01d-lane-amd.json` (D0789), `results-p01d-supplement-nv-q.json`, `results-p01d-supplement-amd-q.json` (jakość), `s-full-amd-h264-dynamic-cbr_20000000.json` (przebieg odzyskany; plik wyników skryptu nie powstał — skrypt zakończył się błędem po obliczeniu PSNR). Manifesty: `perf-results/task006/manifest-b.json` (+ `manifest-b-ext.json`), `manifest-b2.json`, `manifest-b3.json`. Logi: `run-b-integration.log`, `run-b-lane-{nv,amd}.log`, `run-b-sup*.log`, `guard-lanes.log`. Dziennik czasu: `budget-ledger.csv`.

Polecenia (z `Set-Location D:\Miki\Programowanie\MomentForge; . .\scripts\env.ps1`):
`pwsh -NoProfile -File scripts\run-p01d.ps1 -Scenarios D01,D02,D03,D04,D05,D11,D12,D13,D14,D15 -OutDir perf-results/task006/partB -ResultsFile results-p01d-integration.json -ManifestPath perf-results/task006/manifest-b.json -ExtManifestPath perf-results/task006/manifest-b-ext.json` → exit 1 (D04 FAIL);
`… -Scenarios D0789 -Lane NV|AMD …` → exit 1 (formalnie, §11);
`pwsh -NoProfile -File scripts\run-p01d-supplement.ps1 -Lane NV|AMD -Frames 1800 -ManifestPath perf-results/task006/manifest-b3.json -ExtManifestPath perf-results/task006/manifest-b-ext.json` → exit 0 (14/14 PASS).
Analiza ręczna AMD DYNAMIC CBR 240 s: `ffmpeg -f rawvideo -pix_fmt nv12 -s 1920x1080 -i <dec.yuv> -f rawvideo … -i <ref.yuv> -lavfi "[0][1]psnr;[0][1]ssim" -f null -` oraz `ffmpeg -v error -i <mp4> -f null -`, `ffprobe -count_frames …`.

## 14. Rekomendacje i następny krok (do decyzji koordynatora)

1. **Zatwierdzić albo zmienić** wybór ADR 0009 (MF) jako ścieżki PoC; porównanie z natywnym NVENC/AMF/FFmpeg odłożone (brak SDK i zgody).
2. Zbadać **D04 AMD→AMD** (pominięte sloty przy tym samym iGPU): źródło renderowane poza iGPU, mniejsza złożoność sceny, pomiar silników iGPU.
3. Jawna **polityka dopełniania CBR** (AMD dopełnia do celu na statyku; NVIDIA nie) przed ustalaniem rozmiarów plików w produkcie.
4. Poprawić orkiestrator pomiarów: brak nazw zmiennych różniących się tylko wielkością liter (reguła do AGENTS), brak zabijania po nazwie przy torach równoległych.
5. Dalsze zadania (P01-B/C/E–F) tylko na osobne zlecenie; **commit kodu P01-D wymaga nowej zgody właściciela** (warunki: komplet bramek PASS — spełnione na dzień sprawozdania, §2 manifesty).

## 15. Task 007 — ograniczone domknięcie P01-D (2026-12-01)

Decyzje koordynatora ([D-036](../DECISIONS.md)): ADR 0009 (Media Foundation) przyjęty jako ścieżka badawcza; natywne NVENC/AMF pozostają kandydatami (bez SDK); CBR nie jest preferowany dla lokalnego przechowywania i nie dopełniamy strumienia; produkcyjne ustawienia jakości nie są wybrane; HEVC przez worker pozostaje otwarty; **historyczne FAIL zachowane**. Zgody właściciela: do 20 min dodatkowych pomiarów, własne syntetyczne źródła i sprzętowe enkodery, warunkowy lokalny commit. Wykorzystano **ok. 14 min** aktywnego pomiaru (w tym ok. 5 min przebiegów kontrolnych `-Mini` bez manifestu, które nie są wynikami): oficjalny przebieg 1 (D01, D02, D14–D18) 4,7 min; oficjalny przebieg 2 (D04) 4,4 min; test równoległy ok. 0,6 min.

### 15.1. Audyt dowodów Task 006 (bez nowych nagrań; `perf-results/task007/audit-p01d.txt`)

| Sprawdzenie | Wynik |
|---|---|
| Tabela 14 konfiguracji ↔ surowe raporty | 13 wierszy macierzy 240 s zgodnych z raportami `feed` (scena, kodek, rate control, ustawienia zastosowane przez sterownik, GOP, MFT, LUID, bajty); czternasty (AMD DYNAMIC CBR) pochodzi z przebiegu `s-full` (14 400 pakietów, 600 126 853 B) — wiersz oficjalnej macierzy nie ma raportu (feed zabity) |
| Próbki jakości 30 s ↔ konfiguracje | wszystkie 13 próbek ma identyczne ustawienia (scena, kodek, żądany i zastosowany rate control, GOP, MFT, LUID) jak odpowiadający im przebieg 240 s; różnią się tylko liczbą klatek (1800 vs 14 400) |
| Wyrównanie referencji PSNR/SSIM | dla AMD DYNAMIC CBR 240 s, klatki 300 / 7500 / 14 000: PSNR dekodowanej klatki *n* względem referencji *n* = 31,63–31,70 dB, względem *n−1* = 23,1–26,6 dB, względem *n+1* = 23,3–26,3 dB — wyrównanie co do klatki potwierdzone (rozróżnialne o ok. 5–8 dB) |
| Format referencji | surowe NV12 1920×1080 z wyjścia konwertera (to, co dostaje enkoder); dekodowane klatki konwertowane do NV12 bez zmiany zakresu; `ffmpeg -lavfi "[0][1]psnr;[0][1]ssim"` (dekodowana pierwsza, referencja druga) — PSNR uśredniony po płaszczyznach (Y,U,V), SSIM „All” |
| Rzeczywiste dekodowanie | 3 zachowane MP4 (NV VBR, AMD VBR, AMD CBR 240 s): `ffmpeg -v error` puste, exit 0, 14 400 pakietów, 120 klatek kluczowych; SHA-256 surowych strumieni NV i AMD VBR zgodne z wynikami |
| PTS i DTS | w zachowanych MP4: **PTS = DTS dla 14 400/14 400 pakietów** (brak B-klatek; MFT zwraca wyłącznie czas próbki). Prawdą o osi czasu jest plik boczny PTS (sloty schedulera), nie czasy MP4 (remux w stałych 60 fps) |
| Moduły producentów | NVIDIA: `nvEncMFTH264x.dll`, `nvEncodeAPI64.dll`, `nvwgf2umx.dll` (DriverStore `nvaci.inf…`, sterownik 32.0.16.2101, 2026-10-19); AMD: `amdh264enc64.dll`, `atidxx64.dll`, `aticfx64.dll` (DriverStore `u0407052.inf…`, 31.0.21921.1000, 2024-08-19); hashe w `manifest-b-ext.json` |
| V4: PID i LUID | `gpu.csv` zawiera wyłącznie wiersze PID workera (`outcome.worker_pid`) i LUID adaptera przechwytywania (`report.capture_adapter_luid`), po 10 próbek silnika kodowania na dostawcę |
| Manifesty b, b2, b3 | na koniec Task 006: b PASS, b3 PASS, b2 FAIL (zgodnie z oczekiwaniem). **Po zmianach Task 007 (kod i skrypty) weryfikacja b/b3 daje FAIL „script/source changed” — to zamierzone; manifest zastąpiony przez `manifest-c.json` (generacja 2)** |
| CPU 0,049% | surowo: `cpu_time_ms` workera 3390,6 ms w 587 s próbkowania = 0,578% jednego rdzenia; normalizacja do całej maszyny przez 12 procesorów logicznych (6C/12T) = 0,048% (średnia z próbek: 0,556% rdzenia → 0,0464% maszyny); suma worker + supervisor + harness = 0,049% maszyny. Generator źródła (artefakt testowy) nie wchodzi do sumy |
| Budżet pomiarów Task 006 | dziennik (parsowany niezależnie od lokalizacji): część A 14,4; kontrolne 9,7; oficjalna część B 77,9 min **sumy torów równoległych** (ścianowo ok. 25,5 + 26,6 = 52 min); uzupełnienie 8,0 (sumy). Ścianowo część B ≈ 77 min (patrz §2) |

**Rozliczenie klatek i czasu** (szczegóły audytu): identyfikatory zachodzą w każdym przebiegu — `zaoferowane = nowe + powtórzone`, `zaakceptowane + odrzucone + porzucone = zaoferowane`, `pakiety = zaakceptowane`, a luki w PTS pliku bocznego = pominięte sloty + odrzucone klatki.

| Przebieg | Slotów widzianych (nowe + powtórzone + pominięte) | Pominięte | Odrzucone przez enkoder | Zakodowane (pakiety) | Rozpiętość PTS |
|---|---|---|---|---|---|
| D04 NVIDIA | 3589 = 3333 + 256 + 0 | 0 | 2 | 3587 | 59,800 s |
| D04 AMD | 3601 = 3343 + 22 + 236 | 236 (6,55%) | 0 | 3365 | 60,000 s |
| D11 NVIDIA | 35 989 = 33 087 + 2879 + 23 | 23 (0,064%) | 31 | 35 935 | 599,800 s |

Mianownik „pominięte %” = sloty widziane (nie `czas × 60`). Różnica 11 slotów w D04 NVIDIA i D11 (3589 i 35 989 zamiast 3600 i 36 000) wynika z opóźnienia pierwszej klatki WGC (187 ms ≈ 11 slotów) — oś czasu zaczyna się w chwili pierwszej klatki; na AMD pierwsza klatka po 11 ms (3601 slotów). W D11 mianownik wskaźnika „zaakceptowane/zaoferowane” to 35 966 (zaoferowane), nie liczba slotów.

**Czego nie uzupełniono:** PSNR/SSIM dla pozostałych strumieni 240 s (zachowano tylko 3 pliki, bez referencji, poza AMD CBR); sprawdzenie PTS skryptem dla strumienia AMD CBR 240 s — pozostają zapisane jako częściowe. 14/14 próbek PSNR/SSIM **nie jest** dowodem pełnej poprawności D07–D10 (próbki 30 s ≠ strumienie 240 s).

### 15.2. Diagnostyka AMD→AMD i poprawka (D16; `perf-results/task007/p01d/official-1`)

Pomiar etapów pętli workera i enkodera (20 s każdy, 1080p60 DYNAMIC, VBR 20/30, GOP 120; slotów ok. 1200):

| Wariant | Pominięte sloty | `encoder_poll` (ProcessOutput) średnia / p95 / max | Iteracji > 8 ms (dominujący etap) | Opóźnienie submit→pakiet p50 | Max w locie |
|---|---|---|---|---|---|
| a. AMD→AMD bez kodowania | 0 (0%) | 0,00 / 0,00 / 0,00 ms | 0 | — | — |
| b. AMD→AMD, domyślna konfiguracja (po poprawce) | 2 (0,167%) | 0,17 / 0,41 / 23,8 ms | 5 | 32,2 ms | 5 |
| c. render NVIDIA → kodowanie AMD | 0 (0%) | 0,11 / 0,22 / 1,2 ms | 3 | 14,3 ms | 1 |
| d. AMD→AMD, tryb niskich opóźnień **wymuszony ON** (zachowanie Task 006) | **67 (5,58%)** | **16,0 / 29,2 / 49,4 ms** | **1087 (1085 = `encoder_poll`)** | 16,0 ms | 1 |
| e. AMD→AMD domyślnie, oczekiwanie submit 0 ms | 1 (0,083%) | 0,15 / 0,41 / 1,8 ms | 4 | 32,2 ms | 7 |
| f. AMD→AMD domyślnie, oczekiwanie submit 8 ms | 1 (0,083%) | 0,14 / 0,41 / 1,8 ms | 2 | 31,7 ms | 4 |

**Przyczyna (zmierzona):** gdy `CODECAPI_AVLowLatencyMode` jest włączony, MFT AMD wykonuje `ProcessOutput` po zdarzeniu `METransformHaveOutput` **blokująco, ok. jednego okresu klatki** (średnio 16,0 ms w wariancie d); to wywołanie leży w tym samym wątku co pętla przechwytywania i schedulera, więc nie zdąża on obsłużyć kolejnych slotów (1085 z 1087 długich iteracji dominuje `encoder_poll`). Czas oczekiwania na `NeedInput` (≈ 0,00–0,04 ms średnio), konwersja BGRA→NV12 (średnio 0,2–0,4 ms CPU), submit (0,4–0,6 ms) i zapis pakietu (0,02–0,07 ms) **nie są przyczyną**; wariant NVIDIA nie wykazuje blokady. Ograniczenie „jedna klatka w locie” **nie serializowało** pipeline'u (limit pierścienia to 7 klatek w locie; maksimum zaobserwowane 1 przy trybie włączonym, 4–7 po wyłączeniu).

**Poprawka (prosta, wykonana):** domyślnie tryb niskich opóźnień jest **wyłączony dla AMD** (`mfenc::default_low_latency`), pozostaje włączony dla pozostałych dostawców (NVIDIA zweryfikowana z włączonym); nadpisanie: `--enc-low-latency 0|1`. Kosztem jest większe opóźnienie enkodera (p50 ≈ 32 ms zamiast ≈ 16 ms) i głębsze kolejkowanie (max 4–7 klatek w locie przy limicie 7; **ryzyko dopiero przy dłuższych przebiegach — pierścień 8 jest granicą, nie rezerwą**), bez wpływu na bitrate (20,0 Mb/s). Nie zwiększano żadnej kolejki.

**Weryfikacja na zamrożonym buildzie (D04, 60 s, `official-2`):** AMD→AMD **PASS** — 3599/3599 klatek zaakceptowanych, 2 pominięte sloty z 3601 (**0,056%**, próg 0,1%), czysty strumień, V4 `Video Codec 0` 17,73%, opóźnienie p50 32,0 / p95 49,0 ms; NVIDIA **PASS** — 3587/3590 (3 odrzucone, 0,083%), 0 pominiętych slotów z 3590, V4 `VideoEncode` 21,995%, opóźnienie p50 10,3 ms, CPU workera 0,054% maszyny. **Kryterium kwalifikacji z nagłówka D16** („domyślna konfiguracja ≤ 0,1% w D16”) **nie jest spełnione** w przebiegu 20 s (2/1200 = 0,167% — rozdzielczość 1 slotu = 0,083%), choć 60-sekundowe D04 je spełnia; dlatego **AMD→AMD 1080p60 pozostaje „niezweryfikowane do automatycznego wyboru wydajnego backendu”** (n = 1 przebieg 60 s po poprawce; brak testów długich i innych scen). Historyczny wynik D04 z Task 006 (FAIL: 236 slotów, 6,55%) nie zostaje zmieniony.

### 15.3. Oś czasu, twardy limit zapisu (D17, D18, D14)

**Oś czasu.** Pominięte sloty **nie skracają osi czasu** zapisanej w pliku bocznym PTS (AMD D04 w Task 006: 236 pominiętych slotów, rozpiętość PTS 60,000 s), natomiast **skracają film w kontenerze technicznym o stałym FPS** (ten sam strumień jako MP4 `-framerate 60 -c copy`: 56,08 s). Kontrolowany test D18 (feed 600 klatek, hak `--skip-every 10`, bez GPU-wrażliwych elementów): 540 pakietów, każdy PTS = `floor(k·10⁷/60)`, 59 wewnętrznych luk po jednym slocie, rozpiętość 599 slotów = 9,983 s; MP4 w stałych 60 fps = **9,000 s** (skrócone o 0,983 s); remux z czasami z pliku bocznego (ffmpeg `setts`, wzór zamknięty `pts=(N+floor(N/9))/60`) ma czasy pakietów zgodne z plikiem bocznym (max różnica 0,0003 ms) i długość **9,983 s**; dekodowanie bez komunikatów. **Nie deklarujemy ścisłego CFR przy lukach**, a pliku MP4 z remuxu w stałych 60 fps nie wolno używać jako dowodu czasu. Uniwersalny kontener z rzeczywistymi czasami wymaga muxera (P01-E).

**Twardy limit zapisu.** `SizeGate` (`mfenc.rs`): pakiet jest zapisywany **tylko w całości i tylko gdy `zapisane + długość ≤ limit`**; po pierwszej odmowie bramka zamyka się na stałe (żaden późniejszy mniejszy pakiet nie powstaje, więc strumień nie ma dziury i nie przekracza limitu). Brak zapisu niepełnych pakietów; limit dotyczy bajtów surowego strumienia Annex-B — **narzut kontenera i późniejszego drain nie są w tym pliku**, muxer musi uwzględnić własny narzut (REQ-SAV-06). Testy jednostkowe granic (równo z limitem, limit−1, limit+1, bramka zamknięta nie otwiera się, zero, przepełnienie `u64`) oraz D17/D14: feed 4 000 000 B → plik 3 992 962 B (72 pakiety, 2 odrzucone 100 633 B), 1 500 000 B → 1 493 639 B (18 pakietów), worker 4 000 000 B → 3 986 148 B (73 pakiety zapisane z 74 zaakceptowanych, `drain_ok`, `normal_end`); w każdym: rozmiar pliku = suma bajtów z pliku bocznego = `stream_bytes`, `ffprobe` = pakiety zapisane, dekodowanie czyste. Poprzedni wynik Task 006 (4 020 358 B przy limicie 4 000 000 B) **nie był zaliczeniem ścisłego limitu** i pozostaje zapisany jako taki.

### 15.4. Skrypty i procesy testowe (D19-równoważnik)

`run-p01d.ps1` generacji 2: brak sprzątania po nazwie (tylko PID uruchomione przez dany przebieg i ich bezpośrednie dzieci; worker = dziecko własnego supervisora); katalog i dziennik czasu **na przebieg** (`<OutDir>/<RunId>`, `budget-ledger-<RunId>.csv`, liczby w kulturze niezmiennej); `-LimitGiB` na przebieg; zmiana nazwy `$P`→`$Cfg`. Nowe: `scripts/check-ps-scripts.ps1` (R1 kolizja nazw zmiennych różniących się wielkością liter, R2 niezdefiniowana funkcja projektu, R3 nieistniejący parametr, R4 sprzątanie po nazwie), bramka **Q-19**, wywoływane też jako kontrola wstępna każdego przebiegu; **test niezależności** `scripts/test-p01d-parallel.ps1`: dwa przebiegi D14 jednocześnie, pierwszy kończy się (i sprząta) w trakcie pracy drugiego — oba PASS, osobne wyniki i dzienniki, brak procesów pozostałych (przebieg A 16:48:14–16:48:37, B 16:48:23–16:48:47). Negatywne testy bramek: **74 przypadki, 0 niezgodnych** (nowe N53–N68: manifest rozszerzony — brak pliku, nieczytelny, bez faktów, kontrola pozytywna, zmieniony sterownik / LUID / biblioteka / moduł; checker skryptów — kolizja, kill po nazwie ×2, niezdefiniowana funkcja, zły parametr, błąd składni, dozwolenie R4). Pełna bramka `-Strict`: **PASS=17**, 172 testy. Historyczne skrypty zamrożone manifestami (`run-task005.ps1`, `run-p01a.ps1`, `run-p01ar.ps1`, `run-p010-measurements.ps1`) zachowują sprzątanie po nazwie jako NOTE (R4) — nie wolno ich uruchamiać równolegle.

### 15.5. Warunki akceptacji części B (rozliczenie) i zakres domknięcia

| Warunek (Task 007 §20) | Wynik |
|---|---|
| Zweryfikowana główna ścieżka NVIDIA H.264 | **TAK na zamrożonym buildzie**: D02 (600/600, czysty), D04 NVIDIA 60 s PASS, D17 worker, V4 21,995%; test 10 min D11 pochodzi z buildu Task 006 (**nie powtórzony** na buildzie Task 007) |
| Prawidłowe rozliczenie osi czasu w zweryfikowanym zakresie | **TAK** (§15.1, §15.3: sloty, odrzucone, zakodowane, czas; D18) — zakres: strumienie raw+sidecar; kontenery z realnymi czasami poza zakresem |
| Poprawiony twardy limit zapisu | **TAK** (§15.3; testy jednostkowe + D14 + D17) |
| Bezpieczne zarządzanie procesami testowymi | **TAK** (§15.4: PID, Q-19, test równoległy) |
| Wiarygodne dowody jakości i rozmiarów w dostępnym zakresie | **CZĘŚCIOWO**: rozmiary i bitrate 240 s zweryfikowane (13/14 raportów + `s-full`); jakość tylko próbki 30 s + 3 punkty 240 s (§15.1) |
| Uczciwie opisane ograniczenia AMD, HEVC, kolorów, konwersji | **TAK** (§12, §15.2: AMD→AMD niekwalifikowane; HEVC przez worker NOT RUN; VUI NVIDIA brak; czas GPU konwersji niezmierzony) |
| Full `-Strict` PASS | **TAK** (PASS=17 przed zamrożeniem; powtórzone po zmianach dokumentacji przed commitem) |
| Aktualne manifesty | **TAK**: `manifest-c.json` + `manifest-c-ext.json` (PASS przed i po obu przebiegach); `manifest-b*` historyczne (nieaktualne z założenia) |

**Zakres domknięcia:** P01-D jest domknięte w zakresie: sprzętowe kodowanie H.264 1080p60 przez Media Foundation zintegrowane z workerem — NVIDIA (zweryfikowane), AMD (zweryfikowane po poprawce w D04 60 s, **niekwalifikowane do automatycznego wyboru**), V4, oś czasu raw+sidecar, twardy limit zapisu, bezpieczne skrypty. **Poza zakresem / otwarte:** HEVC przez worker, V4 dla HEVC, VMAF, B-klatki, czas GPU konwersji, kontener z rzeczywistymi czasami, natywne NVENC/AMF, test 10 min na buildzie Task 007, AMD→AMD w dłuższych/innych scenach.

### 15.6. Dowody i polecenia (Task 007)

`perf-results/task007/`: `audit-p01d.txt`, `manifest-c.json`, `manifest-c-ext.json`, `p01d/official-1/results-official-1.json` (D01, D02, D14–D18), `p01d/official-2/results-official-2.json` (D04, D06), logi `run-official-{1,2}.log`, dzienniki `budget-ledger-<RunId>.csv`, `parallel/` (test równoległy), `mini/` (kontrolne, nie wyniki). Migawka skryptów Task 006: `perf-results/task006/scripts-snapshot-task006/`.
`pwsh -NoProfile -File scripts\run-p01d.ps1 -Scenarios D01,D02,D14,D15,D16,D17,D18 -RunId official-1 -ManifestPath perf-results/task007/manifest-c.json -ExtManifestPath perf-results/task007/manifest-c-ext.json` → exit 0; `… -Scenarios D04 -RunId official-2 …` → exit 0; `pwsh -NoProfile -File scripts\test-p01d-parallel.ps1` → exit 0.

### 15.7. Rozliczenie liczb AMD→AMD (D04 / D16) — Task 008 (bez nowych pomiarów; z istniejących dowodów)

Różnice między historycznymi wynikami wynikają z **trzech czynników: build/konfiguracja kodera, długość przebiegu i mianownik wskaźnika**. Wszystkie wartości pochodzą z zapisanych wyników (`perf-results/task006/…`, `perf-results/task007/p01d/official-1|2/…`); nic nie zostało powtórzone ani zmienione.

| Wynik | Build / manifest | Tryb niskich opóźnień AMD | Czas | Mianownik (sloty widziane) | Pominięte | Wskaźnik | Status |
|---|---|---|---|---|---|---|---|
| **D04, Task 006** (historyczny) | build Task 006 (`manifest-b*.json`) | **WŁĄCZONY** (wymuszony domyślnie dla wszystkich dostawców) | 60 s | **3601** | **236** | **6,55%** | FAIL (zachowany) |
| D16-d, Task 007 (diagnostyka przyczyny) | build Task 007 (`manifest-c.json`), `--enc-low-latency 1` | **włączony (wymuszony)** | 20 s | **1200** | **67** | **5,58%** | diagnostyka (`encoder_poll` średnio 16,0 ms; 1085 z 1087 długich iteracji) |
| D16-b, Task 007 (po poprawce) | build Task 007, domyślnie | **wyłączony dla AMD** (`mfenc::default_low_latency`) | 20 s | **1200** | **2** | **0,167%** | kryterium D16 (≤ 0,1%) niezaliczone; **rozdzielczość = 1 slot = 0,083%** |
| **D04, Task 007 (po poprawce)** | build Task 007 (`manifest-c.json`, PASS przed i po) | **wyłączony dla AMD** | 60 s | **3601** | **2** | **0,056%** | PASS (próg 0,1%) |

**Dlaczego 0,167% i 0,056% nie są sprzeczne:** w obu przebiegach pominięto **te same 2 sloty**; różni je mianownik (1200 vs 3601 slotów). Przy 20 s jeden slot to 0,083%, więc kryterium „≤ 0,1%” dopuszcza 1 slot — 2 sloty dają 0,167% niezależnie od przyczyny; przy 60 s 2 sloty to 0,056%. **Zmiana między D04 Task 006 (6,55%) a po poprawce (0,056%)** wynika z wyłączenia trybu niskich opóźnień (blokujące `ProcessOutput` ≈ 1 okres klatki w tym samym wątku co pętla schedulera) — udowodnione wariantami a–f w §15.2 (zmieniono tylko ten parametr). Mianownik „pominięte %” to **sloty widziane**, nie `czas × 60` (3601 vs 3600). Status kwalifikacji pozostaje: **AMD→AMD 1080p60 niekwalifikowane do automatycznego wyboru** (n = 1 przebieg 60 s po poprawce, brak testów długich).
