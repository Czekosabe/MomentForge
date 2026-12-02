# Phase 01 / P01-G — Odtwarzanie i wielościeżkowe audio (PoC) — raport

**Status (2026-12-01, Task 008): ograniczony baseline dekodowania H.264 i miksowania audio — BEZ commita** (wymagana kontrola cyklu życia L38-B ma w rejestrze FAIL; diagnostyka pokazuje plateau; decyzja po stronie koordynatora). **Dopisek korygujący (Task 008): zakres deklaracji z §1–§16 jest skorygowany w [§17.1](#171-korekta-wcześniejszych-deklaracji-zgodnie-z-zadaniem-4-wyniki-g01g12-task-007-zachowane-bez-zmian)** — G09 nie mierzył obecności sygnałów po seeku, „prezentacja” = powierzchnia poza ekranem, HEVC nie działa w Media Foundation, liczby L-38 były artefaktami krótkich serii.

*Stan z Task 007:* **WYKONANE, NIEZATWIERDZONE (Task 007, część C; 2026-12-01).** Phase 01 nie jest ukończona; P01-B/C/E/F nie rozpoczęte, P01-H nie rozpoczęte. Wszystkie liczby pochodzą z wykonanych pomiarów (`perf-results/task007/`, katalog ignorowany przez Git). **Zakres PoC jest wąski:** syntetyczne materiały, **bez okna, bez urządzenia audio, bez słyszalnego dźwięku**, jedna maszyna, n = 1 przebieg na konfigurację — wyniki dotyczą dekodowania, tempa dostarczania klatek, seeku i miksowania w buforach, nie wyświetlania na ekranie (§9).

Powiązania: [ADR 0010](../adr/0010-playback-backend-poc.md) (backend: Media Foundation Source Reader — wybór badawczy), [DECISIONS D-039](../DECISIONS.md), [FEATURE_BACKLOG](../FEATURE_BACKLOG.md) (REQ-PLY-07…10, REQ-AUD-09, REQ-EDT-10, REQ-LIB-15, REQ-SCL), [RESEARCH.md](../RESEARCH.md), [UNSAFE_INVENTORY](../UNSAFE_INVENTORY.md), skrypty `scripts/run-p01g.ps1` (kryteria zarejestrowane w nagłówku przed pomiarami oficjalnymi), `scripts/make-p01g-media.ps1`.

## 1. Wynik w skrócie

- **G01–G12: wszystkie PASS** wg kryteriów zarejestrowanych przed oficjalnym przebiegiem (ok. 11,7 min aktywnego pomiaru; manifest przed i po: PASS; pliki wejściowe niezmienione).
- **Sprzętowe dekodowanie H.264 1080p60 potwierdzone** na NVIDIA i AMD: wszystkie klatki jako tekstury GPU (`IMFDXGIBuffer`), 0 klatek w pamięci systemowej, **silnik dekodowania w licznikach per PID i LUID**: NVIDIA `3|VideoDecode` ≈ 11,7%, AMD `6|Video Codec 0` ≈ 20,1%; CPU procesu ≈ 0,06% mocy maszyny. Kontrast: wymuszona ścieżka bez menedżera D3D = 0 tekstur GPU, 10 800 klatek w pamięci systemowej, **CPU 35,1% maszyny** (dowód, że zapis „ścieżki” rozróżnia przypadki).
- **Odtwarzanie 1080p60 przez 300 s z 2 miksowanymi ścieżkami audio:** 18 001 klatek zaprezentowanych (konwersja GPU do powierzchni poza ekranem), 0 odrzuconych jako spóźnione, interwał prezentacji p95/p99 16,78/16,91 ms, 0 niedoborów audio po pierwszej sekundzie, pamięć STABLE (+3,6 MiB po 30 s), CPU 0,03% maszyny.
- **Seek:** pierwsza klatka p95 47 ms; dokładny seek p95 114 ms (cel 250 ms), seek do klatki kluczowej p95 37 ms, **0 błędnych klatek na 200 + 200 + 30 + 50 seeków**; nieaktualne żądania w serii są porzucane (74 anulowane seeki w decoderze).
- **Mikser 1/2/4/8 ścieżek:** każdy ton 0,0882–0,0886 (oczekiwane 0,0884), 0 niedoborów po rozgrzewce, 0 clippingu; niezależny mute/gain; nadmiarowy gain jest **liczony** (95 132 próbek).
- **Najważniejsze ograniczenia:** **HEVC nie jest dekodowane** na tej maszynie (brak rozszerzenia systemowego); kolejność strumieni audio MP4 jest odwrócona względem pliku; D3D11 zwalnia zasoby dopiero po `Flush` (znaleziono i naprawiono wzrost 8,5 MiB/cykl); tworzenie nowego urządzenia D3D11 w każdym cyklu zostawia ok. 18 MiB na urządzenie (przyczyna niewyjaśniona).
- Budżet: 16,2 min w dziennikach + ≈ 17 min szacunku poza dziennikami = ≈ 34 min z 45 min (§2).

## 2. Zgody, budżet, identyfikowalność

Zgody właściciela (Task 007, [D-036](../DECISIONS.md)): przygotowanie i lokalne odtwarzanie syntetycznych multimediów oraz do 45 min pomiarów P01-G. **Nie udzielono** (i nie użyto): bibliotek natywnych/SDK, słyszalnego dźwięku, prywatnych klipów (SteelSeries), katalogów GG, przechwytywania monitora, gier, mikrofonu. Nie zainstalowano niczego; `ffmpeg`/`ffprobe` (lokalny build GPL) użyto wyłącznie do wygenerowania i weryfikacji materiałów (narzędzie deweloperskie, poza produktem).

| Pozycja | Min |
|---|---|
| oficjalny przebieg G01–G12 (dziennik `budget-ledger-official-g1.csv`: 703,7 s) | 11,7 |
| przebiegi kontrolne `-Mini` (bez manifestu; nie wyniki; dzienniki `budget-ledger-mini1.csv` 211 s, `mini2` 57 s) | 4,5 |
| **Razem w dziennikach (zweryfikowane)** | **16,2** |
| próby ręczne `mf-play`, diagnostyka wycieku zasobów, próbki seeku/miksera, generacja i weryfikacja materiałów — **poza dziennikami, tylko szacunek z przebiegu sesji, niezweryfikowany** | ≈ 17 |
| **Razem łącznie z szacunkiem** | **≈ 34** (limit 45; pojedynczy scenariusz ≤ 20: najdłuższy G05 = 5 min) |

Identyfikowalność: pełna bramka `-Strict` przed zamrożeniem (PASS=17, 179 testów; Q-11: 20 plików z unsafe/FFI, 246 miejsc, wszystkie udokumentowane; Q-19 czyste), build release, **manifest** `perf-results/task007/manifest-d.json` (66 źródeł, 5 konfiguracji, 12 binariów, 9 skryptów) zweryfikowany przed i po przebiegu (PASS). Pliki wejściowe: `perf-results/task007/media/media-manifest.json` (SHA-256 każdego pliku, narzędzie i parametry generacji; hashe zweryfikowane przed i po — niezmienione). Konfiguracja miksera zapisana w wynikach: 48 kHz, 2 kanały, blok 480 klatek (10 ms), kolejka 1 s na ścieżkę, polityka headroomu „suma liniowa, wzmocnienie główne 1,0, twardy clip do [−1, 1], liczone próbki obcięte”. Moduły stosu dekodowania faktycznie załadowane przez `mf-play` (z hashami): `mfreadwrite.dll` 10.0.22621.5547, `mfplat.dll`/`mfcore.dll` 10.0.22621.4741, `mfmp4srcsnk.dll`, `MSAudDecMFT.dll` 10.0.22621.6133, `d3d11.dll`/`dxgi.dll` 10.0.22621.5415, sterownik NVIDIA `nvwgf2umx.dll` 32.0.16.2101. **Brak nowych pakietów zewnętrznych** w `Cargo.lock` (dodany tylko wpis członka workspace `playback-poc`; nowe features `windows`: `Win32_System_ProcessStatus`).

## 3. Architektura PoC (ADR 0010)

Demuxer + dekoder = **Media Foundation Source Reader** (video: menedżer urządzeń D3D11 → próbki NV12 jako tekstury GPU; audio: **jeden czytnik na ścieżkę**, wyjście PCM float 48 kHz stereo); **zegar** = zegar systemowy (pauza/wznowienie/seek, testy jednostkowe); **mikser** = własny (ograniczone kolejki 1 s, `TrackCtl` mute/gain bez blokad, hard clip z licznikiem, analiza Goertzel co 100 ms); **renderer** = konwersja NV12→BGRA procesorem wideo D3D11 do powierzchni poza ekranem (bez okna i bez swap chain); **sterowanie** = wątek dekodera wideo + kanał 3 klatek, generacje seeków (nieaktualne żądania porzucane), przełączanie plików. Podział modułów: `media`, `clock`, `mixer`, `sink`, `player`, `sysinfo`; `unsafe` tylko w `media`, `sink`, `sysinfo` (bez nowych bibliotek). Kopie GPU na klatkę: powierzchnia dekodera → **jedna** konwersja do powierzchni poza ekranem; **brak odczytu pełnych klatek do CPU** (w trybach testowych odczytywany jest wyłącznie pasek 256×16 luma z numerem klatki).

## 4. Materiały testowe (deterministyczne, `make-p01g-media.ps1`)

1080p60 `testsrc2`, **16-bitowy numer klatki w pasku** (bloki 16×16 px, odczyt z dekodowanej płaszczyzny luma), GOP 60 (klatka kluczowa co 1 s, zweryfikowane `ffprobe`), dwie klatki B; `main_h264_{1,2,4,8}a.mp4` (180 s; 1/2/4/8 ścieżek AAC, ścieżka *k* = sinus 300 + 200 k Hz), `main_h264_8a.mkv`, `vp9_opus_2a.webm` (30 s), `hevc_2a.mp4` (60 s), `av1_1a.mp4` (20 s), `main_4k60_1a.mp4` (30 s), `long_h264_2a.mp4` (600 s; odtworzono 300 s), `second_h264_2a.mp4` (30 s) oraz uszkodzone: `truncated_half`, `truncated_header`, `empty`, `garbage`, `corrupt_middle`, plik nieistniejący. Łącznie 2,2 GiB (poza repozytorium). Amplituda oczekiwana tonu w kanale: 0,125 × 0,707 (mono → stereo −3 dB) = **0,0884**.

## 5. Kryteria i wyniki G01–G12

Kryteria: nagłówek `scripts/run-p01g.ps1` (zarejestrowane przed oficjalnym przebiegiem; po shakedownie zmieniono i **zarejestrowano przed oficjalnym przebiegiem**: G05 600 → 300 s, G10 dodano wzrost na cykl ≤ 0,5 MiB i rozgrzewkę, G10 nowe urządzenie — pamięć tylko raportowana, G06 cele seeku ćwierć klatki po granicy klatki z kalibracją przesunięcia kontenera).

| ID | Zakres | Status | Skrót wyniku |
|---|---|---|---|
| G01 | inwentaryzacja backendów i formatów | **PASS** | dekodery MFT: H.264 ×1, VP9 ×1, AV1 ×1, **HEVC ×0**; 11/11 plików się otwiera; dla HEVC negocjacja dekodera kończy się błędem |
| G02 | otwieranie i lista ścieżek | **PASS** | liczba ścieżek zgodna (1/2/4/8/8/2), 1080p, czas trwania ±0,5 s, mediana czasu otwarcia 14,8–28,9 ms; mapowanie ścieżek → tony potwierdzone |
| G03 | dekodowanie sprzętowe H.264 | **PASS** | §6 |
| G04 | HEVC i pozostałe kodeki | **PASS** (wynik jawny) | HEVC: błąd `0xC00D5212` (brak dekodera) — **nieobsługiwane**; VP9 i AV1: odtwarzane, 725/725 klatek jako tekstury GPU |
| G05 | odtwarzanie 1080p60, 300 s | **PASS** | §7 |
| G06 | pierwsza klatka i seek | **PASS** | §8 |
| G07 | szybkie przełączanie plików | **PASS** | 100 przełączeń: do pierwszej klatki p50/p95 31,5/42,3 ms; uchwyty 570 → 570, pamięć 195,7 → 206,4 MiB |
| G08 | mikser 1–8 ścieżek | **PASS** | §10 |
| G09 | głośność, mute, clipping, seek | **PASS** (z zastrzeżeniem w §10) | §10 |
| G10 | cykle otwarcia i zwalnianie zasobów | **PASS** | §11 |
| G11 | uszkodzone pliki, błędy, zakończenie | **PASS** | §12 |
| G12 | 4K60 (opcjonalnie) | **PASS** | 30 s: 1800 klatek (oczekiwane 1793), 0 spóźnionych, interwał p95/p99 16,78/16,91 ms, `3|VideoDecode` 42,0%, CPU 0,047% maszyny |

## 6. Sprzętowe dekodowanie (G03, G04)

| | NVIDIA (RTX 3060) | AMD (iGPU) |
|---|---|---|
| Klatki jako tekstury GPU / w pamięci systemowej | 2402 / 0 | 2402 / 0 |
| Dekoder zadeklarował Direct3D 11 (`MF_SA_D3D11_AWARE`); format wyjścia | tak; NV12 | tak; NV12 |
| Zaprezentowane / oczekiwane (40 s) | 2398 / 2394 (1,0017) | 2398 / 2394 (1,0017) |
| Spóźnione i odrzucone | 0 | 0 |
| Interwał prezentacji p95 / p99 / max | 16,84 / 16,91 / 18,46 ms | 16,72 / 16,78 / 31,09 ms |
| Czas do pierwszej klatki od otwarcia (w przebiegu) | 106 ms | 112 ms |
| **V4: silnik dekodowania (średnia; PID + LUID)** | `3|VideoDecode` 11,67% | `6|Video Codec 0` 20,10% |
| CPU procesu (% maszyny, średnia) | 0,056% | 0,063% |
| Czas GPU konwersji do powierzchni (submit, średnia / max) | 0,40 / 4,2 ms | 0,17 / 21,9 ms |

Kontrast **programowy** (wymuszone: brak menedżera D3D, NVIDIA, 15 s): **0 tekstur GPU, 10 800 klatek w pamięci systemowej (ścieżka programowa lub kopiująca — jawnie oznaczona), `3|VideoDecode` 0%, CPU 35,1% maszyny**. Klatki w pamięci systemowej nie są prezentowalne przez prezenter GPU i są liczone (`system_memory_frames_not_presentable`). Uwaga: dekoder `Microsoft H264 Video Decoder MFT` deklaruje świadomość D3D11 także w ścieżce programowej, więc **sama deklaracja nie jest dowodem** — dowodem są tekstury `IMFDXGIBuffer` oraz silnik GPU. Nazwa MFT dekodera nie jest dostępna z atrybutów transformaty (pole puste).

Pozostałe kodeki (G04): **VP9** (WebM) i **AV1** (MP4) odtwarzane z teksturami GPU (725/725 klatek; rozszerzenia systemowe obecne na tej maszynie), V4 dla nich **nie mierzono**; **HEVC: `SetCurrentMediaType(NV12)` → `0xC00D5212`** (brak dekodera HEVC; kontener i ścieżki audio otwierają się).

## 7. Odtwarzanie 1080p60 przez 300 s (G05; NVIDIA; 2 ścieżki audio miksowane w czasie rzeczywistym)

| Wskaźnik | Wynik |
|---|---|
| Klatki zaprezentowane / oczekiwane / spóźnione | 18 001 / 17 983 / 0 |
| Interwał prezentacji: średnia / p95 / p99 / max | 16,67 / 16,78 / 16,91 / 25,26 ms |
| Opóźnienie względem terminu (zegar systemowy): p95 / max | 0,03 / 8,36 ms |
| Czas submitu konwersji GPU (średnia / p99 / max) | 0,39 / 0,59 / 2,56 ms |
| Audio: zmiksowane / niedobory po 1. s / obcięte próbki | 300,03 s / 0 i 0 / 0 (4 niedobory ścieżki 1 w 0–30 ms startu — poza kryterium) |
| Głębokość kolejki audio (średnia) / opóźnienie miksera (max) / czas bloku (średnia / max) | 994 ms z 1000 / 0 ms / 0,02 / 2,39 ms |
| CPU procesu (% maszyny: średnia / max; % jednego rdzenia: średnia / max) | 0,03 / 0,26; 0,42 / 3,13 |
| Zestaw roboczy / pamięć prywatna | 134–144 MB / 199,8–209,9 MB; wzrost po 30 s: **+3,58 MiB**, werdykt `WARMUP_THEN_STABLE` |
| Uchwyty | 673–692, werdykt `STABLE` |
| V4 | `3|VideoDecode` 11,52% (średnia) |

Zastrzeżenie: „prezentacja” = zakończenie konwersji GPU do powierzchni poza ekranem w terminie wg zegara systemowego; **nie** zmierzono wyświetlenia w oknie, kompozycji ani VSync (§9).

## 8. Pierwsza klatka, wznowienie, seek (G06; NVIDIA, `main_h264_8a.mp4` jeśli nie napisano inaczej)

| Pomiar | n | Wynik | Kryterium |
|---|---|---|---|
| Otwarcie → pierwsza przekonwertowana klatka | 20 | p50 41,2 / p95 46,8 / max 108,7 ms (samo otwarcie p50 23,2 ms) | p95 ≤ 1000 ms |
| Wznowienie → następna klatka | 20 | p50 16,8 / p95 17,0 ms | p95 ≤ 50 ms |
| **Dokładny seek** (doczytanie od klatki kluczowej) | 200 | p50 77,3 / p95 113,8 / p99 121,8 / max 134,9 ms; **0 błędnych klatek** | p95 ≤ 250 ms (cel badawczy) |
| Seek do klatki kluczowej | 200 | p50 30,7 / p95 37,3 / max 39,4 ms; **0 błędnych** | p95 ≤ 250 ms |
| Seria 8 żądań co 5 ms | 30 | p95 163,7 ms od początku serii (w tym 35 ms odstępów); **0 błędnych klatek końcowych**; 74 seeki porzucone w dekoderze, 68 klatek starej generacji odrzuconych | błędne = 0, porzucone > 0 |
| Dokładny seek w MKV | 50 | p95 89,8 ms; 0 błędnych (przesunięcie kontenera +21 ms skalibrowane) | błędne = 0 |
| Dokładny seek na AMD (raportowane) | 50 | p95 166,0 ms; 0 błędnych | — |

Reguły pomiaru: „błędna klatka” = numer odczytany z paska ≠ oczekiwany (dokładny: pierwsza klatka o znaczniku ≥ cel − pół klatki; kluczowy: klatka kluczowa przed celem); **cele leżą ćwierć klatki po granicy klatki** osi kontenera (żeby zaokrąglenie czasów MKV do 1 ms nie zmieniało oczekiwanej klatki — bez tego jeden z 60 seeków w MKV był niejednoznaczny); odczyt numeru to 256×16 luma (test). Seek „kluczowy” i „dokładny” są rozróżnione i mierzone osobno. Przeglądanie wielu fragmentów (REQ-EDT-10) wymaga tych prymitywów; nie zaimplementowano pełnego podglądu.

## 9. Czego NIE zmierzono / zakres poza PoC

- **Wyświetlanie w oknie, kompozycja, VSync, jakość prezentacji obrazu:** NOT RUN (brak okna i swap chain).
- **Słyszalny dźwięk i urządzenie audio:** NOT RUN (brak zgody; mikser zapisuje do cichego ujścia); synchronizacja z zegarem sprzętowym audio i dryf A/V — **nie badane**; zegarem głównym jest zegar systemowy.
- **HEVC:** brak dekodera na tej maszynie; **V4 dla VP9/AV1** nie mierzono; HEVC przez FFmpeg/libmpv — nie badane (brak zgody na pobranie bibliotek).
- Pliki z VFR, B-piramidą, wieloma ścieżkami wideo, napisami, HDR: nie badane. Wiele plików równocześnie (podgląd miniaturek): nie badane (P01-H/Phase 02).
- Prywatne klipy SteelSeries GG: **nie otwierano** (brak zgody).
- Testy wielogodzinne (8–24 h): nie wykonano; najdłuższy przebieg 300 s.

## 10. Wielościeżkowy mikser (G08, G09)

Mapowanie ścieżek (tony 300 + 200 k Hz): **MP4 — Source Reader wylicza strumienie audio w odwróconej kolejności pliku** (ordinal 0 = ostatnia ścieżka, 1700 Hz; zmierzone dla 8 ścieżek), **MKV i WebM — w kolejności pliku** (ordinal 0 = 300 Hz). Odtwarzacz mapuje logiczną ścieżkę → strumień przez opcję kolejności (`--order reverse` dla MP4); **tożsamość ścieżki nie może wynikać z indeksu MF** — wymaga metadanych kontenera (do zbadania).

| Przypadek | Tony (amplituda 0,0884 ± 0,012) | Niedobory po 1. s | Obcięte | Opóźnienie miksera (max) |
|---|---|---|---|---|
| MP4 1 ścieżka, 20 s, czas rzeczywisty | 0,0882 | 0 | 0 | 0,13 ms |
| MP4 2 ścieżki | 0,0882; 0,0884 | 0 | 0 | 0,20 ms |
| MP4 4 ścieżki | 0,0882; 0,0884; 0,0883; 0,0883 | 0 | 0 | 0,14 ms |
| MP4 8 ścieżek | 0,0882–0,0884 (×8) | 0 | 0 | 0,13 ms (czas bloku max 0,5 ms) |
| MKV 8 ścieżek, offline | 0,0882–0,0884 | — | 0 | — |
| WebM (Opus) 2 ścieżki, offline | 0,0886; 0,0885 | — | 0 | — |

(Na starcie każdego przebiegu 4 niedobory jednej ścieżki w 0–30 ms — przed pierwszymi danymi dekodera; poza kryterium „po pierwszej sekundzie”, ale **raportowane**.) Ośmiu ścieżek użyto jako scenariusza testowego, nie ograniczenia produktu.

G09 (kontrole, 4 ścieżki MP4, offline; 100 ms okna, średnie): P0 wszystkie włączone 0,088–0,089; **P1 mute ścieżki 1 → 0,000** (pozostałe bez zmian); **P2 gain 0,5 ścieżki 0 → 0,044**, ścieżka 1 przywrócona 0,088; **P3 gain 16 ścieżki 2 → ton 1,152, 95 132 próbek obciętych (liczone)**, pozostałe tony zniekształcone (0,043; 0,013; 0,017 — intermodulacja clippingu); P4 powrót do 1× → 0,088. Zmiany stosowane dokładnie na granicy bloku 10 ms; w czasie rzeczywistym (12 s) 0 niedoborów po pierwszej sekundzie. Po seeku do 40 s: pierwsze znaczniki wszystkich 4 ścieżek = 40,000 s, rozrzut **0 ms** (limit 25 ms). **Zastrzeżenie:** warunek z nagłówka „tony obecne w ciągu 1 s po seeku” **nie został policzony przez skrypt** (sprawdzano tylko rozrzut znaczników) — status G09 pozostaje PASS wg skryptu, ale ten jeden warunek jest NIEZWERYFIKOWANY.

## 11. Cykl życia i zwalnianie zasobów (G10)

| Przypadek | Wynik |
|---|---|
| 50 cykli otwarcia + 30 klatek + zamknięcia (wideo + 2 audio; wspólne urządzenie; cykl 0 = rozgrzewka poza bazą) | uchwyty 585 → 590 (seria 585, 588, 590, 590, 590, 590), pamięć prywatna po 10. cyklu 239,8 → 242,7 MiB po 50.; **wzrost 0,071 MiB/cykl** |
| 50 cykli „anuluj tuż po otwarciu” | uchwyty 576 → 578; pamięć prywatna 156,5 → 198,0 MiB (**+41,5 MiB / 50 cykli ≈ 0,8 MiB/cykl — nie oceniano, ryzyko**) |
| 10 cykli z NOWYM urządzeniem D3D11 | uchwyty 585 → 589; **pamięć prywatna 196,1 → 375,2 MiB (≈ 18 MiB na utworzenie urządzenia; przyczyna niewyjaśniona — raportowane, nie oceniane)** |

**Znalezisko z budowy PoC (naprawione):** w pierwszej wersji każdy cykl dokładał **ok. 8,5 MiB** pamięci prywatnej przy płaskich uchwytach. Sonda rozdzielająca składniki pokazała, że źródłem było zwykłe `CreateTexture2D` (BGRA 1080p) tworzone i zwalniane w pętli, **na obu GPU**, a po dodaniu `Flush` pamięć była płaska (68,3 MiB); to znaczy, że **Direct3D 11 zwalnia pamięć zniszczonego zasobu dopiero przy `Flush` kontekstu**. `VideoPlayer::close` zwalnia teraz prezenter i wykonuje `Flush`. Ścieżka audio (czytniki + mikser) była płaska od początku (+0,01 MiB/cykl).

## 12. Błędy, uszkodzone pliki i zakończenia (G11)

Wszystkie sześć przypadków (`does-not-exist` 0x80070002, `empty` 0xC00D36C4, `garbage` 0xC00D36C4, `truncated_half` / `truncated_header` 0xC00D36E5, `corrupt_middle`) **zwróciło wynik w 50–352 ms** — bez zawieszenia i paniki; błędy mają czytelny tekst z HRESULT. `corrupt_middle.mp4` otwiera się i odtwarza (901 klatek w 15 s, kod wyjścia 0) — dekoder maskuje uszkodzenie (jakość obrazu w tym miejscu **nie oceniano**). Proces odtwarzacza zabity w trakcie dekodowania nie zostawia procesu, a plik daje się potem otworzyć.

## 13. Defekty narzędzi i incydenty procesu (zgłoszone)

1. Shakedown wykrył **błędy moich testów**, nie odtwarzacza: bazę zasobów liczoną przed rozgrzewką (pierwsze użycie urządzenia i MF alokuje ok. 180 uchwytów i ok. 150 MiB), oczekiwany numer klatki liczony z metadanych MKV (30 fps zamiast 60; czasy MKV w ms z przesunięciem +21 ms), niedobór audio „po 1. sekundzie” będący artefaktem zamykania (czyszczenie kolejek przed zatrzymaniem miksera). Naprawione przed oficjalnym przebiegiem; kryteria dopisano do nagłówka przed pomiarem.
2. Pierwsza wersja `player.rs` zawierała szkice (porzucone) — przepisana; bramki (clippy `-D warnings`, `undocumented_unsafe_blocks`) zaliczone.
3. Warunek G09 „tony po seeku” zadeklarowany w nagłówku, lecz nieobliczany (§10).
4. Subagenci odczytujący dokumentację: część stron nieczytelna (Source Reader D3D/DXVA — 404; `HWAccelIntro`, `crates.io` — blokada); luki opisano w [RESEARCH](../RESEARCH.md) i ADR 0010.

## 14. Ograniczenia, ryzyka i niewiadome

- **HEVC niedostępne przez MF na tej maszynie** (REQ-STO-02/PLY): decyzja o rozszerzeniu systemowym albo drugim backendzie (FFmpeg LGPL) — otwarta; **nie instalowano niczego**.
- Kolejność strumieni audio MP4 odwrócona; tożsamość ścieżki przez metadane do zbadania (REQ-AUD-09/10).
- Metadane tempa klatek MKV mogą być błędne; seek dokładny opiera się na zmierzonych odstępach klatek.
- Pamięć: ok. 18 MiB/urządzenie przy tworzeniu nowego urządzenia D3D11 oraz ok. 0,8 MiB/cykl przy anulowaniu zaraz po otwarciu — niewyjaśnione; wymaga zbadania przed produkcyjnym użyciem (L-38).
- Brak okna/VSync/urządzenia audio/zegara audio; wyniki to dekodowanie i terminy dostarczania na zegarze systemowym.
- Jedna maszyna, jeden zestaw sterowników (z [manifestu](../PERFORMANCE.md)), n = 1; sceny syntetyczne (testsrc2) nie odzwierciedlają treści gier.

## 15. Dowody i polecenia

`perf-results/task007/`: `manifest-d.json`, `media/media-manifest.json`, `p01g/official-g1/results-official-g1.json` (+ `harness-g03-*`, `harness-g05`, `harness-g12`, wyjścia `play-*.json`), `run-p01g-official.log`, dziennik `budget-ledger-official-g1.csv`, `p01g-collect.txt`; przebiegi kontrolne: `p01g-mini/`.
`pwsh -NoProfile -File scripts\make-p01g-media.ps1 -Include4K` (i `-OnlyLong -LongSeconds 600 -IncludeAv1`); `pwsh -NoProfile -File scripts\run-p01g.ps1 -RunId official-g1 -ManifestPath perf-results/task007/manifest-d.json` → exit 0 (12/12 PASS); `target\release\mf-play.exe <polecenie>` (inventory, info, tones, play, seek-bench, first-frame, resume-bench, switch, cycle, mix, bad, leak-probe).

## 16. Rekomendacje i następny krok (do decyzji koordynatora)

1. Zatwierdzić albo zmienić ADR 0010 (MF jako backend PoC) oraz **zdecydować o HEVC** (rozszerzenie systemowe vs drugi backend; wymaga zgody na instalację/pobranie).
2. Kolejne zadanie wg priorytetu właściciela: **P01-H** (UI: wirtualna siatka i lista, miniaturki na żądanie, wideo jako tekstura, benchmarki 100…50 000 klipów) — korzysta z prymitywów tego PoC (seek, miniaturki).
3. Przed produkcyjnym odtwarzaczem: metadane ścieżek kontenera, okno + swap chain + VSync, urządzenie audio i zegar audio (dryf A/V), zbadać wzrost pamięci przy tworzeniu urządzeń i anulowaniu otwarć.
4. **Commit kodu P01-G wymaga osobnej zgody właściciela** (nie wykonano).

## 17. Domknięcie P01-G — Task 008, część A (2026-12-01)

**Status po Task 008: P01-G = OGRANICZONY BASELINE dekodowania H.264 i miksowania audio, BEZ commita.** Powód braku commita jako „zweryfikowanego baseline'u”: wymagana kontrola cyklu życia (L38-B, przełączanie 4 plików) ma w rejestrze **FAIL** (generacja 2: dryf trzeciej serii 5,7 MiB > 4 MiB), choć diagnostyczna seria 600 cykli pokazuje plateau (§17.3). Decyzję o zaakceptowaniu mimo to podejmuje koordynator/właściciel. Zakres PoC bez zmian: syntetyczne materiały, bez okna i urządzenia audio w tym raporcie (okno: raport P01-H).

### 17.1. Korekta wcześniejszych deklaracji (zgodnie z zadaniem §4; wyniki G01–G12 Task 007 zachowane bez zmian)

| Deklaracja z §1–§16 | Korekta |
|---|---|
| G09 „PASS: tony obecne po seeku” | **Nie było mierzone** (skrypt sprawdzał tylko rozrzut znaczników). Zastąpione przez G09R (§17.4). Przy okazji G09R **wykrył dwa prawdziwe defekty** (poniżej), których G09 nie wykrywał. |
| „prezentacja klatek” | = konwersja GPU do powierzchni poza ekranem; **nie** wyświetlanie. Rzeczywiste okno: raport P01-H (`PHASE_01_P01_H_UI_PERFORMANCE.md`, osobny commit). |
| zegar audio / urządzenie audio / dryf A/V | nadal **NOT RUN** (brak zgody na dźwięk). |
| „CPU 0,26% max” (G05) | Artefakt ziarna: `cpu_time_ms` ma rozdzielczość 15,625 ms, więc pojedynczy tik w próbce 1 s daje 1,56% jednego rdzenia = 0,13% maszyny (12 procesorów logicznych). **Weryfikacja normalizacji z surowych danych G05:** 1218,75 ms CPU w 293,0 s = 0,416% jednego rdzenia = 0,03466% maszyny (raport: 0,03466%); wzór `cpu_pct_total = Δcpu_ms / Δwall_ms × 100 / available_parallelism()`. Średnie i sumy są wiarygodne, maksima pojedynczych próbek — nie. |
| „≈ 18 MiB na każde nowe urządzenie D3D11” i „≈ 0,8 MiB na cykl anulowania” (L-38) | **Artefakty zbyt krótkich serii z bazą po cyklu 0**, a nie tempa wzrostu (§17.2). |
| „21 ms przesunięcia MKV”, „błędne metadane fps MKV” (L-39) | Wyjaśnione i rozróżnione (§17.5). |
| „MP4 odwraca kolejność ścieżek” | Potwierdzone, wyjaśnione i objęte weryfikowanym powiązaniem (§17.5). |
| „HEVC nie działa” | Dotyczy wyłącznie Media Foundation na tej maszynie; ścieżka FFmpeg LGPL zmierzona w spike'u (§17.6, [ADR 0011](../adr/0011-hevc-backend-ffmpeg-lgpl.md)). |

**Dwa defekty znalezione przez G09R (naprawione, kod w tym diffie):** (1) **wyścig po seeku** — mikser resetował pozycję po zmianie generacji, zanim wątki audio wyczyściły kolejki, więc pierwsze okno po seeku zawierało próbki starej pozycji (zmierzone 0,024 na częstotliwości starego segmentu obok 0,048 nowego); naprawa: potwierdzenia generacji (`Ctl::acks`), mikser czeka na wszystkie wątki audio (ograniczone do 3 s); (2) **brak umieszczania bloków audio na wspólnej osi czasu** — kolejka FIFO ignorowała znaczniki czasu (poza przycięciem po seeku), więc opóźniona ścieżka byłaby przesunięta wcześniej (zerowanie offsetu A/V, zabronione w zadaniu); naprawa: każdy blok trafia pod własny znacznik (cisza przy luce/offsecie, przycięcie nakładania, tolerancja 10 ms na dokładność znaczników kontenera — bez niej MKV (1 ms) było zniekształcane między blokami AAC). Negatywna kontrola „przed naprawą” = zrzut z pierwszego przebiegu diagnostycznego (nie powtarzany po naprawie z powodu budżetu).

### 17.2. L-38 — cykl życia pamięci i zasobów

Narzędzie: `mf-life` (nowe binarium; `poc/playback-poc/src/bin/mf-life.rs`), liczniki żywych obiektów (`live.rs`: źródła wideo/audio, prezentery, klatki, uchwyty `Gpu`, wątki), licznik referencji COM urządzenia (`AddRef`/`Release`), pamięć GPU procesu (DXGI `QueryVideoMemoryInfo`, dedykowana i współdzielona), pamięć prywatna, working set, uchwyty. Kryteria: nagłówek `scripts/run-p01g-r.ps1` (zarejestrowane przed przebiegiem oficjalnym; generacja 2 kryterium GPU — jawnie oznaczona).

**Przyczyna dawnych liczb (zmierzona w shakedownach):** pamięć prywatna procesu z GPU rośnie w **ograniczonej rozgrzewce** (anulowanie otwarć: liniowo 8,4 MiB/cykl przez 14 cykli 88→198 MiB, potem płasko co do 1 MiB przez 100 cykli) i oscyluje „piłą” (nowe urządzenie z dekoderem: 157–201 MiB w 120 cyklach). Okno 10–50 cykli z bazą po cyklu 0 mieszało rozgrzewkę i piłę ze wzrostem.

| Przypadek (oficjalny `official-r1`, 100 cykli po rozgrzewce, NVIDIA) | Nachylenie MiB/cykl | Średnie trzecich (MiB) | Dryf ostatnia−środkowa | Uchwyty | GPU shared first→last | Wynik (rejestr) |
|---|---|---|---|---|---|---|
| A player-shared | 0,062 | 223 / 226 / 227 | 1,7 | +1 | +3,0 | **FAIL** (kryterium GPU gen. 1) |
| B przełączanie 4 plików | 0,086 | 208 / 212 / 214 | 1,9 | +3 | +6,0 | **FAIL** (kryterium GPU gen. 1) |
| C0 anulowanie 0 ms | −0,456 | 113 / 112 / 85 | −27,5 | 0 | 0 | PASS |
| C5 anulowanie po 5 ms | −0,005 | 196 / 196 / 196 | −0,4 | +2 | 0 | PASS |
| C40 anulowanie po 40 ms | 0,021 | 197 / 197 / 198 | 1,2 | 0 | 0 | PASS |
| E błędy (6 uszkodzonych/brakujących + HEVC) | 0,013 | 169 / 171 / 170 | −1,1 | +2 | +6,0 | **FAIL** (kryterium GPU gen. 1) |
| D1 nowe urządzenie ×100 | 0,081 (ost. trzecia 0,005) | 22 / 26 / 28 | 1,3 | 0 | 0 | PASS |
| D2 nowe urządzenie + dekoder ×300 | 0,031 (ost. trzecia −0,042) | 272 / 277 / 277 | 0,6 | +2 | 0 | PASS |

Dowody wspólne: **żywe obiekty aplikacji = 0 po każdym przypadku** (gpu_handles = 1 przy współdzielonym urządzeniu); licznik referencji urządzenia **wraca do wartości bazowej (3) po uspokojeniu** (chwilowo 4 tuż po cyklu — asynchroniczne zwalnianie Source Readera); zniszczenie urządzenia udowodnione: po zwolnieniu opakowania zostaje 1 referencja, ostatnie `Release` zwraca 0; pamięć GPU procesu wraca do 0 po zwolnieniu dekodera (przy żywym dekoderze: 46 MiB dedykowanej + 19–51 MiB współdzielonej).

**Kryterium GPU, generacja 1 vs 2.** Gen. 1 („pamięć GPU first→last ≤ 2 MiB”) dało FAIL dla A, B, E, ponieważ pamięć GPU zmienia się **skokami po 3 MiB** (ziarno alokacji): A +3 MiB raz w cyklu 44 i płasko przez 56 cykli; B skoki w cyklach 15 i 37 i płasko przez 63 cykle; E oscyluje w 43,5–49,5 MiB. Gen. 2 (zarejestrowana PO zobaczeniu tych danych, jawnie jako korekta, na nowym manifeście `manifest-a2.json`): „ograniczone” = maksimum ostatniej trzeciej ≤ maksimum dwóch pierwszych trzecich + 3,2 MiB i zakres ≤ 12 MiB. Powtórka (`official-r2`, 22 s): **A PASS, E PASS, B FAIL** — pamięć GPU ograniczona we wszystkich trzech, ale **B przekracza kryterium dryfu pamięci prywatnej (thirds 212 / 213 / 218, dryf 5,7 MiB > 4)**; poprzedni przebieg B miał dryf 1,9 MiB (n = 1 na przebieg; zmienność między przebiegami ≈ ±4 MiB).

### 17.3. Diagnostyka B: 600 cykli przełączania (poza kryteriami oficjalnymi; ≈ 40 s, w dzienniku)

Średnie pamięci prywatnej kolejnych setek cykli: **214,0 → 225,7 → 227,2 → 227,8 → 228,1 → 228,3 MiB**; maksimum 228,9 MiB od cyklu ≈ 300; nachylenie ostatniej trzeciej **−0,0009 MiB/cykl**; uchwyty +1; working set 124 / 132 / 133 MiB. Wniosek: **ograniczona rozgrzewka ≈ 150 cykli (+14 MiB), potem płasko** — 100 cykli z rozgrzewką 10 było dla tego scenariusza za krótkie. Mechanizm samej rozgrzewki (pula sterownika/alokatora) **nie został zidentyfikowany** (zgłoszony jako niewyjaśniony, ograniczony). Nie ma to statusu zaliczenia kryterium.

### 17.4. G09R — poprawny dźwięk po seeku (kod: `mf-play mixr`, `mixer::goertzel_amplitude_hann`, `make-p01g-r-media.ps1`)

Sygnał: ścieżka *k* niesie sinus `300 + 200k + 25·(⌊t/4 s⌋ mod 8)` Hz (mono, amplituda 0,125; Media Foundation upmixuje mono→stereo bez tłumienia, więc 0,125 na kanał), czyli zawartość identyfikuje i ścieżkę, i pozycję. Analiza okien 100 ms z oknem Hanna (okno prostokątne przecieka ≈ 13% do kandydata odległego o 25 Hz — wykryte w shakedownie jako fałszywe „stare dane”). 7 seeków (22,0 1,0 13,0 30,0 9,0 25,0 0 s), ścieżka 0 z gainem 0,5, ścieżka 1 wyciszona.

| Przypadek (`--order auto`, mikser w czasie rzeczywistym) | Okna ścieżek sprawdzone | Okna z segmentem sprzed seeka w ciągu 1 s | Okna błędne od 200 ms po celu | Pierwsze w pełni poprawne okno | Niedobory po 1. s |
|---|---|---|---|---|---|
| 1 / 2 / 4 / 8 ścieżek × MP4 i MKV (8 przebiegów) | 77 / 154 / 308 / 616 na format | **0** | **0** | ≤ 300 ms po celu (każdy seek) | 0 |
| Offset kontenera (`pos_offset`, ścieżka 1 opóźniona: MP4 0,228 s, MKV 0,25 s) | — | — | 0 niepoprawnych przed/po offsecie | — | — |

Zachowane: mute i gain po seeku (ścieżka 1 ≤ 0,012; ścieżka 0 = 0,5 × poziomu); tożsamość ścieżek nie przesuwa się; rzeczywiste offsety audio zachowane (ścieżka opóźniona milczy do swojego offsetu); kolejki opróżniane. Pierwsze okno po seeku bywa wypełnione częściowo (rozgrzewka dekodera; przejście tonu daje przeciek widmowy) — raportowane, nie oceniane. **Zakres:** bufory miksera bez urządzenia audio; to **nie** potwierdza synchronizacji z urządzeniem (NOT RUN).

### 17.5. L-39 — tożsamość ścieżek, FPS i znaczniki czasu (kod: `container.rs`, `mf-play tracks|streams`)

- **Co udostępnia backend (zmierzone, `mf-play streams`):** MP4: strumienie źródła w **odwrotnej kolejności pliku** (audio na pozycjach 0–3, wideo — pierwsze w pliku — na pozycji 4); deskryptor strumienia audio ma tylko `MF_SD_MUTUALLY_EXCLUSIVE=1` (**brak identyfikatora ścieżki, nazwy i języka**). Dlatego tożsamość pochodzi z własnego parsera kontenera.
- **Model:** `TrackMeta` (kolejność w pliku, `track_ID`/`TrackNumber`, `TrackUID`, rodzaj, kodek, język, nazwa, parametry audio/wideo, offsety listy edycji, liczba próbek, nominalne i średnie fps, CFR/VFR) + `bind_audio` (powiązanie ścieżek z kolejnością backendu: **najpierw po właściwościach** (kanały, częstotliwość), regułą kontenera tylko gdy właściwości nie rozstrzygają; niespójność = „UNVERIFIED”, odtwarzacz nie może etykietować ścieżek).
- **Wyniki (official-r1):** `props_4a` (4 ścieżki o różnych kanałach/częstotliwościach, języki eng/pol/und/deu): MP4 wykrywa odwrócenie z właściwości (mapa 3,2,1,0), MKV kolejność naturalna (0,1,2,3); dominujący ton każdej ścieżki = jej indeks (PASS); `pos_{1,2,4,8}a` MP4+MKV (10/10 plików) — powiązanie istnieje, ton ordinalu = indeks ścieżki. **Ograniczenie:** dla identycznych właściwości (typowe wiele ścieżek tego samego kodeka) powiązanie opiera się na **regule zmierzonej dla rodziny kontenera** (MP4: odwrócona; MKV: naturalna) — niewery­fikowalnej z metadanych; zmierzone na plikach z ffmpeg (inne muxery — NIEZWERYFIKOWANE). Nazwy ścieżek w MP4: ffmpeg zapisuje tylko `handler_name` (brak tytułu) — parser czyta nazwę z `hdlr`.
- **FPS (official-r1):** CFR 60: kontener nominalny 60, średni 60,00; backend zgłasza 60 (MP4) i **30 (MKV)**; zmierzone czasy klatek z backendu: 60,005. **Media Foundation raportuje dla MKV połowę nominalnej liczby klatek (60→30, 30→15 w czterech plikach)** — nie wolno używać `MF_MT_FRAME_RATE` dla MKV. NTSC 29,97 (`30000/1001`): CFR, nominalny 29,970, backend 29,97. VFR (co 5. klatka usunięta, czasy zachowane): kontener klasyfikuje VFR, **nominalny 60, średni 47,99–48,04**, backend obserwuje 47,96; MP4 backend raportuje 48,04 (średnia), MKV 30.
- **Offsety:** `pos_offset.mp4`: opóźniona ścieżka startuje 0,228 s (pusta edycja listy edycji) = pierwszy znacznik z backendu 0,228 s; MKV 0,25 s = 0,25 s. **„21 ms” z Task 007:** `main_h264_8a.mkv` — wideo startuje 0,021 s (kontener: pierwszy blok), audio 0 s; backend zgłasza 0,021 s. To rzeczywisty offset pliku (remuks ffmpeg zachował preroll AAC 1024 próbki = 21,33 ms), a nie błąd odtwarzacza. Odtwarzacz **nie zeruje** znaczników czasu poszczególnych ścieżek (§17.1, defekt 2).
- Czas: nominalny (kontener) ≠ średni (znaczniki) ≠ zgłaszany przez backend; źródłem prawdy dla seeku pozostają znaczniki klatek.

### 17.6. HEVC — spike z FFmpeg LGPL (zgoda właściciela; [ADR 0011](../adr/0011-hevc-backend-ffmpeg-lgpl.md))

Źródło: BtbN FFmpeg-Builds, wariant `lgpl-shared`, plik `ffmpeg-n8.1-latest-win64-lgpl-shared-8.1.zip` (81 579 969 B), **SHA-256 `7f94eabdb39b346b705bd10a1f72c4327a7c7c026cbd5c20a2b0f019a30b5f59` zgodny z `checksums.sha256` tego samego wydania**; wersja `n8.1.3-1018-g945159fc5b-20261130`; instalacja wyłącznie `tools/ffmpeg-lgpl/` (ignorowane przez Git, bez PATH). Użyto **tylko narzędzi wiersza poleceń** (`ffmpeg.exe`, `ffprobe.exe`) jako instrumentów pomiarowych; brak wiązań i brak integracji.

| ID | Wynik | Dane |
|---|---|---|
| H01 build/licencja | **PASS** | LGPL v3 (`--enable-version3`, bez `--enable-gpl` i `--enable-nonfree`), `libx264`/`libx265` wyłączone; hwaccels: cuda, vaapi, dxva2, qsv, d3d11va, opencl, vulkan, d3d12va, amf; dekodery `hevc`, `hevc_cuvid`, `hevc_amf`, `hevc_qsv` |
| H02 otwarcie MP4/MKV | **PASS** | HEVC Main 1920×1080, 60/1, 2 ścieżki audio, 60 s w obu |
| H03 dekodowanie 1080p60, 20 s, `d3d11va` | **PASS** | NVIDIA: 1200/1200 klatek, **`3|VideoDecode` 4,86%** (V4 potwierdzone), CPU 0%; AMD: 1200/1200, **`6|Video Codec 0` 29,5%**, CPU 0,007%; kontrast programowy: 1200 klatek, brak silnika wideo, CPU 0,21% (syntetyczna, łatwa treść) |
| H04 pierwsza klatka (start procesu → wyjście) | **PASS** | HW mediana 393 ms (363–1002; pierwszy przebieg zimny), programowo 129 ms (górna granica dla biblioteki: dominuje start procesu i ładowanie 94 MB `avcodec`) |
| H05 dokładny seek, 20 + 20 | **FAIL 1/20 (MP4)**, MKV 0/20 | MP4: cel 53,9708 s zwrócił klatkę 3240 (pts 54,0) zamiast 3239 — seek tuż przed klatką kluczową otwartego GOP (x265): ffmpeg wybiera klatkę kluczową wg DTS, a poprzedzające ją w kolejności wyświetlania klatki B są nieodtwarzalne; identycznie programowo i sprzętowo (diagnostyka), więc to nie wada dekodera GPU; wymaga wyboru **poprzedniej** klatki kluczowej dla celów w oknie wiodących klatek |
| H06 oś czasu | **PASS** | 3600 pakietów, CFR (16,666–16,667 ms MP4; 16–17 ms MKV z rozdzielczością 1 ms), start MP4 0, MKV 0,021 s |
| H07 zwalnianie zasobów | **NOT RUN** | proces CLI nie pokaże cyklu otwarć w jednym procesie; wymaga wiązania biblioteki (brak zgody) |

### 17.7. Regresja na tym buildzie, budżet, identyfikowalność

- **REG (`run-p01g.ps1`): G02, G03, G06, G08, G09, G11 — PASS**: G03 NVIDIA/AMD 2403 klatek jako tekstury GPU, 0 w pamięci systemowej, V4 potwierdzone, CPU 0,10% / 0,07%, kontrast programowy 39,7%; G06 pierwsza klatka p95 23 ms, wznowienie p95 16,9 ms, dokładny seek p95 94 ms (0 błędnych), kluczowy p95 24 ms, seria 8 żądań p95 163 ms (184 anulowane), MKV p95 94 ms (0 błędnych), AMD p95 154 ms; G08, G09, G11 PASS (G11: odrzucenie przez `container::quick_check`, komunikaty własne). **G05, G07, G10, G12 NIE powtórzone** — wyniki Task 007 (starszy build) i tak oznaczone.
- **Defekt L-41 (nowy):** `MFCreateSourceReaderFromURL` **wycieka 4 uchwyty na każde nieudane otwarcie** pliku, którego Media Foundation nie rozpoznaje (obcięty, pusty, śmieciowy; liniowo, 200 cykli: 738→2337); nie wycieka dla pliku nieistniejącego ani dla HEVC odrzuconego przy negocjacji dekodera. **Zabezpieczenie:** `container::quick_check` przed oddaniem pliku backendowi (MP4: `moov`; MKV: Segment + Tracks); po zabezpieczeniu 0 uchwytów/cykl dla tych plików. Plik uszkodzony w środku (`corrupt_middle`, parsowalny) nadal trafia do MF: +2 uchwyty/100 cykli (w granicy).
- **Budżet Task 008 część A:** **23,1 min z 25** (dzienniki: `manual` 590 s + `official-r1` 645 s (zawiera REG) + spike HEVC 105 s + `official-r2` 22 s + diagnostyka 600 cykli ≈ 40 s; shakedowny skryptów w pozycjach `manual`; pozostałe dzienniki `quick*`/`hevc-quick*` dublują pozycje wrapperów i nie są liczone podwójnie). Przed pomiarem oficjalnym: pełna bramka `-Strict` PASS=17 (187 testów, 21 plików z unsafe/FFI, 260 miejsc, wszystkie udokumentowane), fmt, release, manifest `perf-results/task008/manifest-a.json` (70 źródeł, 13 binariów, 13 skryptów) zweryfikowany przed i po (PASS); manifest `manifest-a2.json` dla `official-r2`.
- **Dowody:** `perf-results/task008/p01g-r/official-r1/results-official-r1.json`, `.../official-r2/results-official-r2.json`, `p01g-regr/regr-official-r1/`, `hevc-spike/hevc-1/results-hevc-1.json`, `diag/` (w tym `life-switch600.json`, `tracks-*.json`, `mixr*.json`), `media/media-manifest.json` (SHA-256 plików), dzienniki `budget-ledger-*.csv`. Polecenia: `pwsh -NoProfile -File scripts\run-p01g-r.ps1 -RunId official-r1 -ManifestPath perf-results/task008/manifest-a.json` (exit 1: L38-A/B/E wg gen. 1), `… -RunId official-r2 -Sections L38 -OnlyCases L38-A,L38-B,L38-E -ManifestPath …manifest-a2.json` (exit 1: L38-B), `pwsh -NoProfile -File scripts\run-hevc-spike.ps1 -RunId hevc-1` (exit 1: H05).

### 17.8. Lista obsługiwanych formatów po Task 008 (zakres baseline'u)

| Kategoria | Wsparcie | Dowód |
|---|---|---|
| Kontenery | MP4/MOV/M4A (z `moov` na początku lub końcu), Matroska/WebM; **inne kontenery są odrzucane przez `quick_check`** (AVI/WMV/ASF/TS nie są wspierane w PoC) | G02, L39 |
| Wideo (Media Foundation) | **H.264 sprzętowo (NVIDIA, AMD)**, VP9 i AV1 przez rozszerzenia systemowe (V4 niemierzone) | G03, G04 |
| Wideo HEVC | **NIE przez Media Foundation (brak dekodera)**; przez FFmpeg LGPL zmierzone tylko jako narzędzie CLI (§17.6) | G04, H01–H06 |
| Audio | AAC (MP4/MKV), Opus (WebM); Vorbis/FLAC niesprawdzone | G08, G02 |
| Ścieżki audio | dowolna liczba (testy 1/2/4/8), tożsamość z metadanych kontenera + weryfikowane powiązanie | L39, G09R |
| Nie obsługiwane / nie mierzone | okno i VSync (P01-H), urządzenie audio i zegar audio, HDR, napisy, wiele ścieżek wideo, VFR w seeku dokładnym (tylko klasyfikacja), pliki > kilka godzin | — |

## 18. Uzupełnienie akceptacyjne i zakres commita (Task 009, 2026-12-02)

**Decyzja koordynatora (Task 009 §3):** P01-G jest zaakceptowane jako **ograniczony baseline badawczy** dekodowania, odtwarzania i miksowania. To nie jest zatwierdzenie produkcyjnego odtwarzacza. Historyczne FAIL pozostają w rejestrach, żaden status nie został zmieniony.

- **L38-B zachowuje FAIL.** Diagnostyczna seria 600 cykli przemawia za ograniczoną rozgrzewką, ale nie rozstrzyga pierwotnego mechanizmu wzrostu pamięci. Serii nie powtarzano w celu zmiany statusu.
- **G09R** zaakceptowane w zakresie testów buforów. Fizyczne urządzenie audio, zegar audio i dryf A/V pozostają **niezweryfikowane**.
- **L-39:** mapowanie ścieżek wymagające heurystyki pozostaje ryzykiem; kolejność ścieżek nie jest uniwersalną gwarancją.
- **L-41:** preflight kontenera ogranicza wykryty przypadek wycieku uchwytów, ale nie dowodzi bezpieczeństwa wobec wszystkich uszkodzonych plików.
- HEVC sprawdzono wyłącznie przez CLI (narzędzie), bez integracji z aplikacją. **REQ-PLY-11 pozostaje otwarte.**

**Zakres commita P01-G i przypisanie pomiarów (uczciwie):**

- Commit zawiera `poc/playback-poc`, skrypty `make-p01g*`, `run-p01g*`, `run-hevc-spike`, `mf-budget`, ADR 0010/0011, ten raport i wiersze rejestrów dotyczące P01-G. Dodatki P01-H (`Presenter::new_scaled`, `Presenter::read_back`, `VideoPlayer::open_scaled`, `VideoPlayer::read_back` oraz pola `target/out_size/format/stage`) **nie należą** do tego commita.
- Hashe SHA-256 porównano z `manifest-a.json` (Task 008): **11 z 13 plików `playback-poc` jest zgodnych bajt w bajt**, w tym `player.rs` po usunięciu dodatków H (zgodność odtworzona).
- **`sink.rs` NIE jest zgodny bajt w bajt** z `manifest-a.json`: oryginalnej treści sprzed dodatków H nie udało się odtworzyć dokładnie (próby rekonstrukcji nie dały zgodnego hasha), a po usunięciu dodatków trzeba było dodatkowo usunąć dwa nieużywane importy (`DXGI_FORMAT`, `DXGI_FORMAT_R8G8B8A8_UNORM`), żeby spełnić Clippy `-D warnings`. Zmiany względem kodu zmierzonego dotyczą wyłącznie struktury `Presenter` (usunięte pola i metody P01-H); ścieżki wywoływane przez scenariusze G nie zostały zmienione, ale **pomiary z `manifest-a.json` nie są przypisane do dokładnych bajtów `sink.rs` z tego commita**. Pomiarów nie powtarzano (Task 009: bez ponownych macierzy).
- Bramki dla tego zakresu: `quality.ps1 -Mode full -Strict` **PASS=17** (187 testów debug i release), `check-docs.ps1 -Mode All` PASS.
