# PERFORMANCE — budżety zasobów, metodologia, wyniki pomiarów

Źródło prawdy dla wydajności. **W Phase 00 nie wykonano żadnych pomiarów wydajności aplikacji** (aplikacja nie istnieje). Wszystkie liczby w §3 to **PROPOZYCJE wymagające potwierdzenia rzeczywistymi benchmarkami na laptopie** ([ENVIRONMENT.md](ENVIRONMENT.md)). Wyniki wpisywać wyłącznie z rzeczywistych uruchomień (§7).

## 1. Zasady

1. Pomiar = polecenie + wersja kodu + sprzęt/stan środowiska + data + surowe dane (poza repo: `/perf-results/` jest w `.gitignore`; w repo tylko zagregowane wyniki).
2. Powtarzalność: ≥ 5 przebiegów dla pomiarów krótkich; mediana + rozrzut (p95/min/max); brak „najlepszego z przebiegów”.
3. Stan środowiska zapisywany z każdym pomiarem: plan zasilania, zasilacz AC/bateria, zamknięte GG/Sonar (lub nie — odnotować), temperatura/throttling jeśli dostępne, wersja sterowników.
4. Budżety są zatwierdzane dopiero po pomiarach (ADR), do tego czasu = `PROPOZYCJA`.
5. Regresje: próg wykrycia regresji definiowany per metryka po ustaleniu szumu pomiarowego.

## 2. Plan pomiarów wg kategorii

| Kategoria | Przedmiot pomiaru | Metryki / źródło danych (Windows) | Od fazy |
|---|---|---|---|
| Idle | CPU, RAM, GPU bez aktywnych operacji | CPU%, private bytes, working set, uchwyty, wątki (`typeperf`/własne próbkowanie), liczniki „GPU Engine” | 01 (PoC UI), 02 |
| Startup | czas od uruchomienia do gotowości UI | znaczniki `tracing` (proces start → pierwszy poprawny frame/interaktywność) | 01, 02 |
| Capture | FPS nagrania, utracone klatki, stabilność kodowania | licznik klatek wejściowych/wyjściowych, `dropped_frames`, jitter PTS | 01 |
| Gaming | wpływ nagrywania na FPS/frametime gry | **PresentMon** lub ETW (frametime p50/p95/p99, 1% low) bez/z nagrywaniem | 01 |
| Memory | private bytes, working set, trend | próbkowanie co N s; regresja liniowa trendu po rozgrzewce | 01 |
| GPU | obciążenie 3D, Video Encode, Video Decode | liczniki „GPU Engine” (`engtype_VideoEncode/VideoDecode/3D`) per PID, `nvidia-smi` | 01 |
| VRAM | zużycie i odzyskiwanie zasobów GPU | „GPU Process Memory” (dedicated/shared per PID), `nvidia-smi` | 01 |
| Audio | synchronizacja, dryf, opóźnienia, utracone dane | różnica PTS audio–wideo w czasie, licznik luk/glitchy, test impulsu (klaps) | 01 |
| Library | czas indeksowania, responsywność | czas na 1k/10k/100k plików, p95 czasu klatki UI w trakcie indeksowania | 02 |
| Playback | czas otwierania, płynność, przewijanie | czas do pierwszej klatki, dropped frames, p95 seek | 03 |
| Export | prędkość kodowania, rozmiar, poprawność | x realtime, odchylenie rozmiaru od celu, wynik walidacji `ffprobe` | 05 |
| Storage | zapis, odczyt, cache, retencja, rezerwa | MB/s, zajętość bufora replay, zachowanie przy małej ilości wolnego miejsca | 01, 07 |
| Recovery | zachowanie podczas awarii, odzyskiwanie | % odzyskanych danych po kill procesu, czas odzyskania | 01 (PoC), 04, 07 |

## 3. Wstępne budżety (PROPOZYCJE — bez potwierdzenia pomiarami)

| Metryka | Propozycja budżetu | Uzasadnienie / do potwierdzenia |
|---|---|---|
| UI idle (biblioteka otwarta, brak operacji) | CPU < 1% jednego rdzenia; RAM (private bytes) ≤ ~200 MiB | zależne od frameworka UI (P01-H) |
| Startup do interaktywnego UI | ≤ 2 s (zimny start), ≤ 1 s (ciepły) | zależne od UI i bazy |
| Silnik nagrywania, 1080p60 H.264 HW + 3 ścieżki audio | RAM ≤ ~250 MiB; CPU ≤ ~5% całkowitego; 0 trendu wzrostu pamięci; Video Encode na GPU | do potwierdzenia P01 |
| Wpływ na grę | spadek średniego FPS ≤ ~3–5% i p99 frametime bez istotnej degradacji | wymaga pomiaru na grach referencyjnych |
| Utrata klatek podczas nagrywania | < 0,1% klatek w 1 h (bez przeciążenia GPU gry) | do potwierdzenia |
| Dryf A/V | |PTS_audio − PTS_video| ≤ ±40 ms w całym nagraniu (nie narastający) po 2 h | typowy próg zauważalności; potwierdzić |
| Instant Replay (np. 2 min, 1080p60, ~15–20 Mb/s) | RAM ≤ budżet konfigurowalny (domyślnie np. 256 MiB) lub dysk; wzrost pamięci = 0 po rozgrzewce | wybór RAM/dysk — P01-E |
| Zapis klipu z replay (2 min) | < 2 s do rozpoczęcia, < 10 s do ukończenia (stream copy) | do potwierdzenia |
| Biblioteka 100 000 plików | indeksowanie bez zamrożenia UI (p95 klatki UI < 50 ms); RAM ≤ ~500 MiB; przewijanie listy ≥ 60 FPS | Phase 02 |
| Odtwarzacz | czas do pierwszej klatki < 500 ms (lokalny SSD, H.264 1080p); seek p95 < 300 ms | Phase 03 |
| Eksport z limitem rozmiaru | wynik ≤ limit w 100% oznaczonych sukcesem; ≤ 3 próby przekodowania | Phase 05 (parametr prób) |
| Cache miniaturek | domyślnie ≤ 1 GiB na dysku, konfigurowalny | Phase 02 |
| Uchwyty/wątki | brak trendu wzrostu po rozgrzewce | Phase 01+ |

## 4. Narzędzia pomiarowe

| Narzędzie | Do czego | Status lokalny |
|---|---|---|
| Liczniki wydajności Windows „GPU Engine”, „GPU Process Memory”, `Process` | GPU per silnik/PID, VRAM per proces, pamięć/uchwyty | **dostępne** (zweryfikowano istnienie zestawów liczników) |
| `typeperf`, `wpr` (+ WPA) | próbkowanie, ETW | `typeperf` ✔, `wpr` ✔ |
| `nvidia-smi` | VRAM/GPU NVIDIA (łącznie, per proces ograniczone) | ✔ |
| PresentMon | frametime gier | **[BRAK]** — zainstalować po zgodzie; zweryfikować licencję/źródło |
| `tracing` + własne metryki | wewnętrzne liczniki potoków | od Phase 01 |
| Debug Heap/UMDH/ETW heap, `dhat`/własny alokator licznikowy | profilowanie pamięci Rust i natywnej | do oceny w Phase 01/08 |
| Application Verifier / GPU-Z-podobne | dodatkowe | opcjonalnie, do oceny |

## 5. Metodologia wykrywania wycieków

Cel: odróżnić **rozgrzewanie cache** (ograniczony wzrost do plateau) od **nieograniczonego wzrostu** (wyciek lub brak limitu).

**Metryki per proces (próbkowane co 5–10 s, zapis CSV):** Private Bytes, Working Set, Page File Bytes, liczba uchwytów (Handle Count), liczba wątków, GDI/USER objects, dedicated/shared GPU memory per PID, licznik zasobów własnych (aktywne tekstury, dekodery, bufory, sesje WASAPI, zadania) — wszystkie metryki własne wystawiane przez `tracing`/licznik.

**Protokół:**
1. **Rozgrzewka:** pierwsze T_w (np. 10 min lub N operacji) odrzucone z analizy trendu; zapisujemy poziom po rozgrzewce.
2. **Okno analizy:** ≥ 60 min dla nagrywania/replay (docelowo 8 h w Phase 07/08), ≥ 1000 cykli dla operacji powtarzalnych (otwórz/zamknij).
3. **Trend:** regresja liniowa metryki względem czasu/cyklu w oknie analizy; raportujemy nachylenie ± przedział ufności oraz *odchylenie względem limitu* (każda struktura ma limit z [ARCHITECTURE.md §5](ARCHITECTURE.md#5-budżety-i-polityki-zasobów-zasada-brak-nieograniczonych-struktur)).
4. **Kryterium wycieku (proponowane):** nachylenie > 0 istotne statystycznie **i** wartość końcowa przekracza plateau o > X% (np. 10%) **lub** liczba uchwytów/zasobów własnych rośnie monotonicznie z liczbą cykli. Rozgrzewanie cache = wzrost zatrzymuje się na limicie struktury.
5. **Test kontrolny:** do harnessu wstrzykiwany *celowy wyciek* (np. `Box::leak` na cykl), który **musi** zostać wykryty — dowód, że metodologia działa (bez tego wynik „brak wycieku” nie jest wiarygodny).
6. **GPU/VRAM:** osobna seria (VRAM per PID + `nvidia-smi`); po zamknięciu źródła/pliku zużycie wraca do poziomu bazowego ± tolerancja w ciągu T_r.
7. **Natywne wycieki (FFmpeg/COM):** porównanie *Private Bytes* z licznikami własnymi — rozjazd sugeruje wyciek natywny; uzupełniająco Debug Heap/UMDH/ETW heap (Phase 08).
8. **Artefakty:** surowe CSV poza repo; w repo: wykres/tabela, parametry, werdykt.

### 5.1. Implementacja metodologii w P01-0 (zarejestrowane parametry)

Metodologia powyżej została zaimplementowana w `poc/measurement-harness` (`mf-harness`, `mf-target`; kod EKSPERYMENTALNY, nie produkcyjny). Parametry klasyfikacji trendu zostały **ustalone przed pierwszym pomiarem** i nie są dostrajane po fakcie (kod: `poc/measurement-harness/src/stats.rs`; testy: H09):

| Element | Wartość zarejestrowana |
|---|---|
| Wyłączenie rozgrzewki | jawny parametr `--warmup-s` (domyślnie 60 s); próbki z `t < warmup_s` są pomijane |
| Okno minimalne / liczba próbek | ≥ 120 s i ≥ 20 próbek; krócej = `INSUFFICIENT_DATA` (**to nie jest zaliczenie**) |
| Estymator nachylenia | Theil–Sen (mediana nachyleń par), po decymacji do ≤ 600 punktów medianami bloków |
| Istotność | z-score Mann–Kendalla z korektą remisów; próg z ≥ 3,0 |
| Ogon | ostatnie 50% okna (po czasie) |
| Trwały wzrost (`GROWING`) | ogon: z ≥ 3,0 **i** nachylenie ≥ próg **i** szacowany wzrost w ogonie ≥ minimalny; pamięć: 0,5 MiB/min i 1 MiB; liczniki (uchwyty, wątki): 1/min i 4 jednostki |
| Rozgrzewanie (`WARMUP_THEN_STABLE`) | brak trwałego wzrostu w ogonie, ale dolna obwiednia (10. percentyl) ogona ≥ obwiednia głowy (pierwsze 10% okna) + minimalny wzrost; obwiednia zamiast mediany, żeby cykle alokacja/zwolnienie nie były mylone z rozgrzewaniem |
| Minimalna wykrywalna szybkość | zależy od progów: poniżej 0,5 MiB/min (pamięć) i 1/min (uchwyty) harness **nie zgłosi** wzrostu — to udokumentowane ograniczenie, nie dowód braku wycieku. Wolniejsze wycieki wymagają dłuższych pomiarów i niższych progów (decyzja per scenariusz, z zapisem przed pomiarem) |
| Braki danych | niedostępna metryka = `NA` w CSV i `null` w JSON; **nigdy zero**; próbki `NA` są pomijane w analizie |
| Granice zasobów harnessu | ≤ 20 000 próbek w pamięci (domyślnie, `--max-samples`), `samples.csv` ≤ 16 MiB (`--max-bytes`), czas ≤ 1200 s bez `--allow-long`, interwał 50–60 000 ms; sprzątanie wyłącznie plików wymienionych w manifeście przebiegu (`mf-harness clean`) |

Kryteria akceptacji konkretnych scenariuszy (H01–H05, H10, GPU) są zapisane na początku `scripts/run-p010-measurements.ps1` (z hashem skryptu w wynikach).

## 6. Scenariusze

Docelowe scenariusze wydajnościowe i odpornościowe (implementacja stopniowa: od Phase 01 — te oznaczone PoC; pozostałe w miarę powstawania funkcji; pełne w Phase 08). Mapowanie do testów: [TESTING.md §5](TESTING.md#5-scenariusze-odpornościowe).

| # | Scenariusz | Faza |
|---|---|---|
| S-01 | Wielogodzinne nagrywanie (≥ 4 h; PoC 1 h) | 01 → 08 |
| S-02 | Długotrwały Instant Replay (≥ 8 h) | 07 → 08 |
| S-03 | Wielokrotne zapisywanie klipów (100× pod rząd) | 07 |
| S-04 | Wielokrotne otwieranie/zamykanie odtwarzacza (1000×) | 03 |
| S-05 | Szybkie przewijanie dużych nagrań (np. 2 h, 20+ GB) | 03 |
| S-06 | Nagrywanie i edycja klipów jednocześnie | 06 → 08 |
| S-07 | Nagrywanie podczas eksportu | 06 → 08 |
| S-08 | Nagrywanie z dynamiczną liczbą ścieżek audio (1…N) | 01 → 06 |
| S-09 | Odłączenie mikrofonu | 06 |
| S-10 | Restart Discorda/gry w trakcie nagrywania | 06 |
| S-11 | Zmiana urządzenia audio w trakcie | 06 |
| S-12 | Zapełnienie przestrzeni dyskowej (symulowane: mały wolumin/VHD) | 01 (PoC zapisu) → 07 |
| S-13 | Nieoczekiwane zakończenie procesu (kill) | 01 → 07 |
| S-14 | Uszkodzenie pliku (obcięty, zerowe bajty, losowe bajty) | 02/03 |
| S-15 | Utrata urządzenia GPU (TDR/wyłączenie sterownika — testy kontrolowane) | 08 |
| S-16 | Restart/uśpienie systemu w trakcie nagrywania | 08 |
| S-17 | Anulowanie i ponawianie eksportu | 05 |
| S-18 | Bardzo duże biblioteki (10k, 100k, 1M wpisów syntetycznych) | 02 → 08 |

## 7. Wyniki pomiarów

**Brak pomiarów aplikacji MomentForge** — aplikacja nie istnieje. Poniżej wyłącznie wyniki **walidacji harnessu pomiarowego na kontrolowanych procesach testowych** (P01-0, 2026-11-30); **nie wolno ich przypisywać przyszłej aplikacji**. Pełne tabele, kryteria zarejestrowane przed pomiarami, ograniczenia i przyczyny niepowodzeń: [phases/PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md §5–§7](phases/PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md#5-wyniki-testów-h01h10). Syntetyczne testy możliwości enkoderów/dekoderów FFmpeg z Phase 00 (poziomy V1–V3, **nie** wydajność): [ENVIRONMENT.md §3.1](ENVIRONMENT.md#31-wyniki-syntetycznych-testów-kodowaniadekodowania-ffmpeg-81-1080p60-testsrc2-2-s--null).

### 7.1. Walidacja harnessu (proces testowy `mf-target`; Windows 11; Ryzen 5 5600H; plan Ultimate Performance; binaria release)

| ID pomiaru | Data | Scenariusz | Wynik | Status | Dowód (lokalnie, poza Git) |
|---|---|---|---|---|---|
| H01 | 2026-11-30 | stabilny proces 64 MiB, 240 s, interwał 1 s, rozgrzewka 60 s | private/handles/threads `STABLE`; mediana 64,7 MiB; 240 próbek (przebieg 1 i powtórzony na finalnym buildzie) | PASS | `perf-results/p010/h01-*` |
| H02 | 2026-11-30 | celowy wzrost 1 MiB/min, 600 s | `GROWING`, nachylenie ogona **1,004 MiB/min** (z = 24,5) | PASS | `h02-*` |
| H03 | 2026-11-30 | rozgrzewanie 64 MiB w 60 s, 300 s | `WARMUP_THEN_STABLE` (rozgrzewka 0) / `STABLE` (rozgrzewka 60) | PASS | `h03-*` |
| H04 | 2026-11-30 | cykl alokacja/zwolnienie 32 MiB, 240 s | `STABLE`; amplituda 32,2 MiB (alokator zwracał pamięć) | PASS | `h04-*` |
| H05 | 2026-11-30 | +20 uchwytów/min do 128, 300 s | uchwyty `GROWING` **20,00/min** (z = 17), 63 → 162 | PASS | `h05-*` |
| H06–H08 | 2026-11-30 | zakończenie celu / błędne wejścia / anulowanie | testy end-to-end, `cargo test` | PASS | `poc/measurement-harness/tests/e2e.rs` |
| H09 | 2026-11-30 | statystyki na danych syntetycznych | 11 przypadków | PASS | `cargo test` |
| H10 przebieg 1 | 2026-11-30 | narzut harnessu 1 s / 100 ms | 1 s: CPU 0,154% rdzenia, WS 4,9 MiB, **koszt próbki p95 10,6 ms**; 100 ms: CPU 1,65% | **FAIL** (koszt > 5 ms) | `results-run1.json` |
| H10 przebieg 2 | 2026-11-30 | po zamianie Toolhelp → `NtQuerySystemInformation` | 1 s: CPU **0,126%** rdzenia, WS 5,9 MiB, koszt p95 **4,89 ms** (margines 0,1 ms), błąd interwału p95 0,33 ms; 100 ms: CPU 0,383%, koszt p95 5,10 ms | PASS (marginalnie) | `results-run2-h10.json` |
| GPUPROBE | 2026-11-30 | odczyt liczników GPU dla `dwm.exe` (tylko weryfikacja instalacji liczników) | 46 wierszy silników, 4 pamięci, 2 adaptery | PASS | `gpuprobe-dwm.txt` |

**Interpretacja i ograniczenia:** przeszły scenariusze odtwarzające *zaprogramowane* zachowanie procesów testowych; dowodzą, że harness odróżnia wzrost od stabilizacji **powyżej progów** 0,5 MiB/min (pamięć) i 1/min (liczniki) w oknie ≥ 120 s. Nie dowodzą niczego o zachowaniu przyszłej aplikacji, innych maszyn ani wolniejszych wycieków. Kryteria H10 (CPU < 1% rdzenia, WS < 20 MiB, p95 kosztu < 5 ms) są **propozycjami budżetu narzutu**, potwierdzonymi tylko dla tej maszyny przy ok. 320 procesach w systemie.

### 7.2. Rewalidacja harnessu na finalnym buildzie (P01-0R, 2026-11-30; binaria `mf-harness` SHA-256 `BB0F199B…`, `mf-target` `7447885B…`)

Pojęcia (obowiązują od P01-0R): **czas ścienny** — czas trwania operacji (np. jednego ticku próbkowania); **zużycie CPU** — czas procesora zużyty przez proces; **% jednego logicznego procesora** (`cpu_pct_core`; 100 = jeden logiczny CPU w pełni zajęty — w tej jednostce wyrażone są kryteria H10); **% całkowitej mocy CPU** (`cpu_pct_total` = `cpu_pct_core` / 12 logicznych CPU); **margines** — limit minus wartość zmierzona; **p95** — 95. percentyl rozkładu (koszt p95 to czas ścienny ticku, nie CPU).

| ID pomiaru | Data | Scenariusz | Wynik | Status | Dowód (lokalnie, poza Git) |
|---|---|---|---|---|---|
| H01 | 2026-11-30 | stabilny 64 MiB, 240 s | STABLE (private/handles/threads), mediana 64,7 MiB | PASS | `perf-results/p010/results-measure-full-run-1422.json` |
| H02 | 2026-11-30 | wzrost 1 MiB/min, 600 s | GROWING, 1,004 MiB/min (z = 24,5) | PASS | j.w. |
| H03 / H04 / H05 | 2026-11-30 | rozgrzewka / piła / wyciek uchwytów | WARMUP_THEN_STABLE→STABLE; STABLE (amplituda 32,1 MiB); handles GROWING 20/min | PASS | j.w. |
| H10 #1 | 2026-11-30 | 1000 ms / 180 s, wątki co 5 s | CPU 0,036% jednego CPU; WS max 6 MiB; **koszt p95 4,306 ms** (margines 0,69 ms); błąd interwału p95 0,38 ms; 168 B/próbkę | PASS (kryterium < 5 ms); **cel < 3 ms niespełniony** | j.w. |
| H10 #2 | 2026-11-30 | j.w. | CPU 0,036%; koszt p95 **4,25 ms** (margines 0,75 ms); interwał p95 0,39 ms | PASS; cel < 3 ms niespełniony | j.w. |
| H10 #3 | 2026-11-30 | j.w. | CPU 0,054%; koszt p95 **4,529 ms** (margines **0,47 ms**); interwał p95 0,35 ms | PASS; cel < 3 ms niespełniony | j.w. |
| H10 100 ms (wątki wył.) | 2026-11-30 | informacyjnie | CPU 0%; koszt p95 0,262 ms | PASS (informacyjnie) | j.w. |
| H10 1000 ms (wątki wył.) | 2026-11-30 | informacyjnie | koszt p95 0,243 ms | PASS (informacyjnie) | j.w. |
| TESTS | 2026-11-30 | 73 testy harnessu (release) | w pełnym przebiegu FAIL z przyczyny narzędziowej (dopasowanie nazw modułu `h09_*`), po poprawce PASS (`missing=[]`) | PASS po poprawce | `results-measure-20261130-150312.json` |

**Interpretacja:** średni koszt próbki 1,08 ms; p95 wyznaczają odczyty wątków (~4,8 ms, co piąty tick), dlatego p95 mieści się w limicie z małym marginesem, a bez odczytu wątków wynosi 0,24–0,26 ms. Wyniki dotyczą **harnessu na procesie testowym**, nie aplikacji; wartość CPU z P01-0 (0,126%) pochodzi z wcześniejszego buildu i nie jest porównywalna 1:1. Aktywny pomiar: 40,1 min. Szczegóły: [raport P01-0R](phases/PHASE_01_P01_0R_HARNESS_HARDENING.md).

### 7.3. PoC przechwytywania obrazu P01-A (własne okno testowe, jeden laptop; n = 1 przebieg na scenariusz; Windows 11; AMD iGPU `…11420` podłączone do panelu 1920×1080@144 Hz, DPI 125%)

**Nie dotyczą aplikacji MomentForge** — wyłącznie syntetycznego źródła D3D11 (nie gra) i narzędzia `mf-capture`. Pełne wyniki i zastrzeżenia: [raport P01-A](phases/PHASE_01_P01_A_VIDEO_CAPTURE.md).

| ID | Data | Scenariusz | Wynik | Status |
|---|---|---|---|---|
| A03 | 2026-11-30 | WGC 1080p60, 600 s | 36 001 unikalnych klatek, wskaźnik **100%** (próg 99,5%); dostarczono 73 494 (51% duplikatów); odstęp przybycia p50/p95/p99 7,3/16,1/17,2 ms; źródło→przybycie p50/p95/p99 5,7/19,5/20,4 ms; klatek trzymanych max 3, żywych na końcu 0; proces: WS 20,9–25,5 MiB, uchwyty 280–290, CPU 0,15% jednego CPU; VRAM 34,1 MiB; pamięć prywatna 6,8→13,6 MiB schodkowo (`WARMUP_THEN_STABLE`; hipoteza: wektory diagnostyczne) | PASS |
| A12 | 2026-11-30 | DXGI DD, `\\.\DISPLAY1`, 30 s | 1802 aktualizacje obrazu (60,1/s), 602 samego kursora, 100% unikalnych id, źródło→przybycie p50/p95/p99 2,2/2,8/3,2 ms, symulowane odzyskanie `ACCESS_LOST` 0,43 ms | PASS |
| A10 | 2026-11-30 | macierz adapterów 4×20 s | 100% / ~121–123 dostarczonych kl./s we wszystkich 4 kombinacjach (w 1. przebiegu ze źródłem z defektem: 94,3–95,7% dla przechwytywania na NVIDIA) | PASS |
| A08 | 2026-11-30 | odbiorca 50 ms/klatkę | 393 przetworzone, wskaźnik 32,9% (802 id nieprzechwycone po stronie systemu), klatek trzymanych max 2, 0 żywych | PASS |
| A07 | 2026-11-30 | start/stop ×20 | uchwyty 191→227 (+2,0/cykl) | **FAIL**; A07B (jeden element): 191→193 PASS |
| A04 / A06 | 2026-11-30 | źródło statyczne / zamknięcie źródła | 165 klatek w 8 s dla okna statycznego; zdarzenie `Closed` nie nadeszło | **FAIL** / **FAIL** |

Szablon wpisu wyniku (do użycia od Phase 01):

```text
ID pomiaru | data | commit | scenariusz | stan środowiska | polecenie | n przebiegów | mediana [p95; min–max] | werdykt względem budżetu
```

### 7.4. P01-AR (Task 004): niezawodność capture i scheduler klatek (własne okno syntetyczne, WGC, jedno urządzenie; n = 1 na scenariusz)

Pełne tabele, polecenia i hashe binariów: [raport P01-AR §13](phases/PHASE_01_P01_AR_CAPTURE_RELIABILITY.md). Skrót wyników zmierzonych (bez ekstrapolacji na gry/inne konfiguracje):

| Wielkość | Wynik |
|---|---|
| A03R 1080p60, 10 min, scheduler CFR 60 | 100% unikalnych klatek (PRIMARY i strict), 36 000/36 000 slotów z nową klatką, 0 pominiętych, PTS monotoniczne; tick schedulera p95 1,66 ms |
| Dostawy API | 73 282 na 36 001 unikalnych id (51% re-dostaw; nie traktowane jako defekt) |
| Pamięć procesu capture | prywatna STABLE: −0,09 MiB po 60 s rozgrzewki (wcześniej P01-A: +6,8 MiB), WS max 22,1 MiB, CPU 0,14% rdzenia, uchwyty 276 → 271 |
| Koszt kopii klatki do tekstury aplikacji | CPU kolejkowania < 0,1 ms; GPU ≈ 0,42 ms (p95 0,53 ms) @1080p — **nie zero-copy** |
| Wykrycie utraty źródła | 38–63 ms (14 powtórzeń; kryterium ≤ 2000 ms) |
| A15 10 min (animacja–statyk–animacja, 720p60) | pamięć STABLE (15,14 → 15,16 MiB), 21 675 slotów `new`, 14 325 `repeated`, 0 pominiętych; CPU w fazie statycznej 0% (A04R) |
| Przeciążony odbiornik (40 ms/wyjście) | 885 pominiętych slotów w 612 przedziałach (raportowane), 2857 klatek odrzuconych w ograniczonej kolejce, max 3 klatki trzymane |
| Narzut harnessu z GPU (A11R) | odczyt GPU średnio 1,08–1,23 ms (p95 1,6 ms); p95 ticku 4,59/5,49/5,07 ms zdominowany przez odczyt wątków co 5 s (poza nim ≈ 0,3 ms) — **kryterium p95 < 5 ms niespełnione w 2 z 3 profili** |
| Podstawa czasu | QPF 10 MHz; `SystemRelativeTime` późniejszy niż callback w 100% dostaw (p50 −14,1 ms) i niż `Present` (+18,1 ms) |

Zarejestrowane FAIL (zachowane): A04R (`max_repeat_run`), A07R `same-item` (nachylenie 0,103 > 0,1; przebiegi uzupełniające 40 cykli PASS), A11R. Ważność: jedno urządzenie, jedno okno, 1 przebieg; Windows 11 (R-19); procesy SteelSeries uruchomione (R-16).

### 7.5. Task 005: rewalidacja końcowa na zamrożonym buildzie (2026-12-01; własne okno syntetyczne, WGC; Windows 11; AMD iGPU `…1159D` renderuje i przechwytuje; plan Ultimate Performance; n = 1 przebieg 10-minutowy na scenariusz)

Źródło każdej liczby: [raport końcowy](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md) i pliki w `perf-results/task005/` oraz `perf-results/p010/results-measure-20261201-091714.json`; manifest `perf-results/task005/manifest-final.json` (źródła, konfiguracja, skrypty i 8 binariów o zapisanych SHA-256 — niezmienione po pomiarach). Dotyczy **modelu Supervisor + Worker**, nie aplikacji.

| Pomiar | Wynik |
|---|---|
| A03F: 1080p60, 10 min, worker + scheduler CFR 60 | **99,994%** unikalnych klatek (kryterium ≥ 99,5%); sloty 35 995 `New` / 1 `Repeated` / **4 pominięte**; opóźnienie ticku p50 0,59 / p95 1,22 / max 14,1 ms; kopia GPU 0,49 ms; prywatna pamięć workera STABLE (−0,10 MiB po rozgrzewce), WS max 20,5 MiB, VRAM dedykowana 51,1 MiB stała; supervisor 99 uchwytów stałe, WS 5,7 MiB, CPU 0,003% |
| Narzut izolacji procesowej | start workera → pierwszy postęp 388 ms; zakończenie kontrolowane 25–32 ms od `STOP`; supervisor: 99 uchwytów, 0,003% rdzenia, 1 MiB prywatnej pamięci |
| A04R2 (statyk 240 s) | **FAIL** (1 pominięty slot w fazie animowanej); statyk: 14 339/14 339 slotów z poprawnym id, 0 błędów PTS/osi czasu; 17 598 slotów z tym samym id co poprzedni |
| A15F (10 min animacja–statyk–animacja) | PASS: prywatna pamięć workera STABLE 15,21 → 15,25 MiB, uchwyty 276 → 272, dzierżawy 0, 1 pominięty slot z 36 000 |
| A07R2-A (2 × 40 cykli tego samego elementu) | PASS ×2: uchwyty baseline 194 → końcowo 195 / 196 (jednorazowy skok `Event`+wątek), ALPC 10 → 9 / 10 |
| A07R2-B (2 × 20 zmian źródła, izolacja) | PASS ×2: uchwyty supervisora 118 stałe, ALPC 1 stały, Job 0 / Process 1 / File 16 stałe, 0 pozostałych procesów |
| A06F utrata źródła | 14/14, wykrycie 54–79 ms (≤ 2000 ms) |
| A08F przeciążenie odbiornika | 901 pominiętych slotów (raportowane), max 3 klatki naraz, pula max 2 dzierżawy, 0 na końcu |
| A11R2 profil GPU (3 × 180 s) | p95 całkowitego kosztu ticku 1,63–2,24 ms (< 5), CPU harnessu ≤ 0,05%, błąd interwału p95 0,36–0,41 ms, odczyt GPU średnio 1,15–1,67 ms, 36 odczytów w odstępach 5000 ± 1,4 ms, 0 spóźnionych ticków |
| H10 @1000 ms ×3 (180 s) | **FAIL ×3**: p95 kosztu ticku 11,1–11,8 ms (< 5 ms wymagane), zdominowany przez odczyt wątków co 5 s (p95 12,2–15,5 ms; zależny od stanu systemu: 4,8 → 11,7 → 12–15 ms w kolejnych sesjach); kontrola A/B z harnessem `9bc7493` w tym samym stanie systemu: ten sam koszt (brak regresji); ticki bez odczytu wątków p95 0,84 ms |
| A12 (DXGI, monitor, za zgodą) | PASS: 2 210 aktualizacji, 99,944% zgodności ze źródłem, odzysk po symulowanej utracie dostępu 1/1 |
| A14F podstawa czasu | 5 083 wierszy, 0 niezgodności, QPF 10 MHz w obu procesach |

Zastrzeżenia: jedno urządzenie, własne okno (nie gra), n = 1 na scenariusz, procesy SteelSeries aktywne (R-16), Windows 11 (R-19); VRAM dotyczy procesu workera (liczniki per PID), nie całego adaptera (L-26); `STABLE` ≠ dowód braku wycieku (L-15, L-27). Wartości historyczne (§7.1–§7.4), w tym FAIL A04R, A07R `same-item`, A11R, **nie zostały zmienione**.

### 7.6. Task 006, część A: A04R3 i H10R (2026-12-01; zamrożony build `task006-a-1`; własne okno syntetyczne; n = 1 / 3 przebiegi)

Źródło: `perf-results/task006/results-task006-a.json`, manifest `perf-results/task006/manifest-a.json`, [raport końcowy §P](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md#p-formalne-domknięcie-capture-task-006-część-a-2026-12-01).

| Pomiar | Wynik |
|---|---|
| A04R3 (90 s animacja – 120 s statyk – 90 s animacja, 720p60, CFR 60) | **PASS**: 0 z 18 000 pominiętych slotów, statyk 7 140/7 140 slotów z poprawnym id, PTS i oś czasu dokładne, brak fałszywej utraty źródła, prywatna pamięć workera −0,14 MiB, opóźnienie ticku p95 1,72 ms |
| H10R (profil Standard, 3 × 180 s) | **PASS**: p95 całkowitego kosztu próbki 0,30–0,32 ms (< 5), CPU 0–0,009% (< 1%), working set 5,5 MiB (< 20), błąd interwału p95 0,375 ms (< 20), 0 spóźnionych ticków |

