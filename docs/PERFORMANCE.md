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

## 3a. Budżety stanów aplikacji (Task 007 — PROPOZYCJE)

Wynika z [REQ-PERF-01…05](REQUIREMENTS.md#s-wydajność-produktowa-perf). **Wszystkie wartości to propozycje/cele badawcze; żadna nie została osiągnięta ani zmierzona na właściwej aplikacji** (aplikacja nie istnieje; PoC są syntetyczne). Dla każdego stanu zapisano **co mierzymy**; progi liczbowe zapisano tylko tam, gdzie padły (właściciel/koordynator), pozostałe zostaną zaproponowane po pomiarach.

| Stan | Mierzone (wszystkie procesy aplikacji) | Propozycja / cel badawczy | Faza weryfikacji |
|---|---|---|---|
| Bezczynność (okno otwarte, brak operacji) | CPU, RAM (private), uchwyty, wątki, GPU, wybudzenia | CPU < 1% całkowitej mocy maszyny; reszta po pomiarze | 01 (P01-H), 08 |
| Tryb zasobnika (tray) | CPU, RAM, brak renderowania UI | RAM bez nagrywania < 100 MB; brak renderowania ukrytego UI | 08 |
| Nagrywanie wyłączone (REQ-MOD-02) | procesy, uchwyty, VRAM, GPU engines | brak capture/enkodera/audio capture; zero zasobów modułu | 06, 08 |
| Instant Replay | CPU, RAM/dysk bufora, Video Encode, wpływ na FPS gry | wg wcześniejszych propozycji §3 (do potwierdzenia) | 07, 08 |
| Aktywne nagrywanie | CPU, RAM, VRAM, 3D/Copy/Video Encode, 1% low gry, rozmiar | wg §3 (do potwierdzenia); CPU łączne < 10% (próg PoC P01-D, zmierzony tylko syntetycznie) | 06, 08 |
| Przeglądanie biblioteki | czas klatki UI, opóźnienie reakcji, RAM/VRAM cache, I/O | płynność przy dziesiątkach tysięcy wpisów (cel badawczy), UI 60 FPS | 01 (P01-H), 02, 08 |
| Odtwarzanie | CPU, RAM, VRAM, Video Decode, czas prezentacji klatki, utrata klatek | 1080p60 płynnie; pierwsza klatka ≤ 1 s, P95 dokładnego seek < 250 ms (cele PoC P01-G, [raport](phases/PHASE_01_P01_G_PLAYBACK.md)) | 01-G, 03 |
| Edycja | CPU/RAM, opóźnienie podglądu, seek między fragmentami | do zdefiniowania po P01-G | 04 |
| Eksport | CPU/GPU, przepustowość, precyzja limitu rozmiaru, zasoby po zakończeniu | do zdefiniowania; limit rozmiaru weryfikowany na pliku | 05 |

Testy wielogodzinne **8–24 h** i brak niekontrolowanego wzrostu zasobów są warunkami przed wydaniem (Phase 08).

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

### 7.7. Task 006, część B — P01-D: sprzętowe kodowanie (2026-12-01; zamrożony build, manifesty `manifest-b*.json`; własne okno/generator syntetyczny; Windows 11; RTX 3060 Laptop + AMD iGPU; n = 1 na konfigurację)

Pełne tabele, definicje i zastrzeżenia: [raport P01-D](phases/PHASE_01_P01_D_HARDWARE_ENCODING.md). Skrót wyników:

| Wskaźnik | NVIDIA (NVENC, MF) | AMD (VCN, MF) |
|---|---|---|
| D04, 60 s, 1080p60 VBR 20/30: klatki zaakceptowane/zaoferowane; pominięte sloty | 3587/3589; 0 | 3365/3365; **236 (6,6%) — FAIL** |
| Opóźnienie submit→pakiet p50 / p95 (D04) | 10,5 / 15,5 ms | 16,2 / 32,1 ms |
| V4: silnik kodowania (średnia, baseline 0%) | `VideoEncode` 21,998% | `Video Codec 0` 16,888% |
| D11, 10 min: CPU worker+supervisor+harness | **0,049% mocy maszyny** (próg 10%) | nie mierzono |
| D11: klatki 35 935/35 966, pominięte sloty 23, max w locie 1, pamięć +3,09 MiB (STABLE), uchwyty STABLE | PASS | — |
| Koszt CPU `ProcessInput` p95 / konwersja p95 (D04) | 0,91 / 0,09 ms | 0,47 / 0,28 ms |
| Macierz 240 s (DYNAMIC, 20 Mb/s): średni bitrate VBR / CBR | 19,94 / 20,05 Mb/s | 20,01 / 20,00 Mb/s |
| Rozmiar DYNAMIC CQP 23 (240 s) | 1,80 GB (60,0 Mb/s) | 2,92 GB (97,4 Mb/s) |
| Rozmiar SIMPLE CBR 20 (240 s) | 24,7 MB (0,82 Mb/s) | 600 MB (dopełnia do 20,0 Mb/s) |

Czas GPU konwersji i HEVC przez worker: **NOT MEASURED / NOT RUN**. Szybkości kodowania w macierzy nie są wynikami wydajności (tory równoległe, wspólne zasoby).

## 8. Przyszłe benchmarki (Task 007)

Plan, **nie wyniki**. Obowiązują zasady z §1 (identyfikowalność, manifest, brak wymyślonych liczb).

**Biblioteka (REQ-SCL-07):** korpus syntetyczny o rozmiarach **100, 1000, 5000, 10 000, 50 000** wpisów; mierzone: czas otwarcia biblioteki, przewijanie (czas klatki UI, p95/p99), wyszukiwanie, filtrowanie (wiele filtrów), opóźnienie reakcji na wejście, pamięć (RAM/VRAM, trend), zachowanie w długim przeglądaniu (≥ 30 min), zachowanie przy zmianie jednego pliku (brak pełnego odświeżenia). Cele badawcze: UI 60 FPS i 50 000 wpisów — **niezmierzone**.

**MomentForge vs SteelSeries GG (REQ-PERF-05):** ten sam komputer, ta sama gra i scena, porównywalne ustawienia i jakość obrazu (zmierzona metryką, nie deklarowana), na zmianę uruchamiane (nie jednocześnie). Mierzone **wszystkie procesy obu aplikacji** (drzewa procesów, nie tylko okno główne): CPU, RAM (private bytes), VRAM, osobne silniki GPU (3D, Copy, Video Encode/Decode), I/O dysku, średni FPS gry, **1% low**, stabilność (utrata klatek, błędy), rozmiary filmów, płynność biblioteki dla tej samej kolekcji. Wymaga **osobnej zgody właściciela** (uruchomienie gry/GG, przechwytywanie). Do czasu istnienia aplikacji MomentForge zadanie jest tylko zaplanowane.

### 7.8. Task 007, część B — domknięcie P01-D (2026-12-01; zamrożony build `task007-partB-1`, `manifest-c.json`; n = 1 na konfigurację)

Szczegóły: [raport P01-D §15](phases/PHASE_01_P01_D_HARDWARE_ENCODING.md#15-task-007--ograniczone-domknięcie-p01-d-2026-12-01).

| Wskaźnik (D04, 60 s, 1080p60 VBR 20/30) | NVIDIA | AMD (tryb niskich opóźnień wyłączony — domyślnie) |
|---|---|---|
| Klatki zaakceptowane / zaoferowane | 3587 / 3590 (3 odrzucone, 0,083%) | 3599 / 3599 |
| Pominięte sloty | 0 z 3590 | 2 z 3601 (0,056%) — Task 006: 236 (6,55%) |
| Opóźnienie submit→pakiet p50 / p95 | 10,3 / 15,1 ms | 32,0 / 49,0 ms |
| V4 (silnik kodowania, baseline 0%) | `VideoEncode` 21,995% | `Video Codec 0` 17,73% |
| Max klatek w locie | 1 | 4 |
| CPU workera (% maszyny) | 0,054% | 0,100% |

D16 (20 s): AMD→AMD z wymuszonym trybem niskich opóźnień 5,58% pominiętych slotów (`ProcessOutput` średnio 16,0 ms w wątku przechwytywania); domyślnie 0,167% (2 z 1200), warianty z oczekiwaniem submit 0/8 ms 0,083%. D17: twardy limit — pliki 3 992 962 / 1 493 639 / 3 986 148 B przy limitach 4 000 000 / 1 500 000 / 4 000 000 B. D18: MP4 w stałych 60 fps 9,000 s vs oś slotów 9,983 s. **Nie zmierzono:** czas GPU konwersji; test 10 min na tym buildzie.

### 7.9. Task 007, część C — P01-G: odtwarzanie i miksowanie (2026-12-01; zamrożony build `task007-p01g-1`, `manifest-d.json`; syntetyczne materiały 1080p60; bez okna i bez urządzenia audio; n = 1)

Pełne tabele, definicje i zastrzeżenia: [raport P01-G](phases/PHASE_01_P01_G_PLAYBACK.md).

| Wskaźnik | NVIDIA (RTX 3060) | AMD (iGPU) |
|---|---|---|
| H.264 1080p60, 40 s: klatki jako tekstury GPU / w pamięci systemowej | 2402 / 0 | 2402 / 0 |
| V4: silnik dekodowania (PID + LUID), średnia | `3|VideoDecode` 11,67% | `6|Video Codec 0` 20,10% |
| CPU procesu (% maszyny) | 0,056% | 0,063% |
| Interwał prezentacji p99 / max | 16,91 / 18,46 ms | 16,78 / 31,09 ms |
| Kontrast: dekodowanie bez menedżera D3D (NVIDIA, 15 s) | 0 tekstur GPU, 10 800 klatek w pamięci systemowej, **CPU 35,1% maszyny** | — |

300 s, 1080p60, 2 miksowane ścieżki (NVIDIA): 18 001 klatek, 0 spóźnionych, interwał p95/p99 16,78/16,91 ms, CPU 0,03% maszyny (max 0,26%), zestaw roboczy 134–144 MB, pamięć prywatna +3,6 MiB po 30 s (STABLE), uchwyty 673–692 (STABLE), 0 niedoborów audio po 1. s. Seek: dokładny p95 114 ms (200), kluczowy p95 37 ms (200), 0 błędnych klatek; pierwsza klatka p95 47 ms; wznowienie p95 17 ms. G12 (4K60, 30 s): 1800 klatek, 0 spóźnionych, `3|VideoDecode` 42,0%, CPU 0,047%. **Nie zmierzono:** wyświetlania w oknie/VSync, audio sprzętowego, testów wielogodzinnych, HEVC.

### 7.10. Task 008, część B — P01-H: interfejs (2026-12-01; zamrożone buildy `manifest-b.json`/`manifest-b2.json`; egui/eframe 0.37.0 + wgpu 30.0.2 DX12; NVIDIA RTX 3060, panel 144 Hz na iGPU AMD; syntetyczne dane; n = 1 przebieg oficjalny + 2 dodatkowe dla wariancji)

Pełne tabele i zastrzeżenia: [raport P01-H](phases/PHASE_01_P01_H_UI_PERFORMANCE.md).

| Wskaźnik | Wynik |
|---|---|
| Przewijanie 3000 px/s, 100…50 000 klipów (zimne i ciepłe) | interwał klatek p50/p95/p99 6,9 / 7,5 / 7,8 ms, max 8,1–14,2 ms; 0 interwałów > 33 ms; 28 kart rysowanych niezależnie od N |
| Pierwsze karty / 90% miniaturek (zimna pamięć) | 10–15 ms / 23–28 ms |
| 50 000 klipów: generacja / sort po nazwie / filtry i wyszukiwanie | 26 ms / 13 ms / ≤ 3,3 ms |
| Pamięć procesu (private) po 100 → 50 000 klipów | 527 → 611 MiB (+84 MiB); ≈ 397 MiB zaraz po starcie; VRAM dedykowana 253 MiB (płaska) |
| Wideo 1080p60 w oknie (20 s, podgląd 960×540) | 1199/1200 klatek, 0 odrzuconych, UI p99 7,8 ms; odczyt GPU→CPU 1,10 ms (p95 1,78), wysłanie CPU→GPU 0,80 ms (p95 1,12); CPU 0,81% maszyny; `3|VideoDecode` 17,4% |
| Dokładny seek / przełączenie klipu (w oknie) | mediana 69 ms (p95 110) / 83 ms (p95 126); 0 błędnych klatek |
| Bezczynność (okno 10 s po stabilizacji) | 1 klatka (3 przy minimalizacji), CPU ≈ 0% |
| Wolne I/O miniaturek (8 ms/kafel) | anulowano 3820 / 1524 żądań, UI p99 7,7–7,8 ms |
**Nie zmierzono:** fizycznego wyświetlenia, opóźnienia wejścia w systemie, zero-copy, Slint/iced, audio.
### 7.11. Task 009 — Phase 02-A: biblioteka klipów (2026-12-02; zamrożony build, manifest `manifest-lib-3.json` PASS przed i po; jedna maszyna; korpus rzeczywistych plików wygenerowany przez projekt + 50 000 rekordów syntetycznych w SQLite)

Kryteria LIB-01…15 zarejestrowane **przed** pomiarem ([raport §1](phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md#1-kryteria-lib-zarejestrowane-przed-pomiarem)); ocena mechaniczna `scripts/eval-library-bench.ps1`. Przebieg końcowy (run 3, 175 s aktywnie): **PASS** LIB-01…11, 13, 15; **FAIL** LIB-12 (pamięć prywatna cykl 8 vs 2: +29,4 MiB, próg 20 MiB; uchwyty stałe) i LIB-14 (cold: 114,3 % po 2. przejściu vs 1., próg 110 %; trzy przebiegi: 120,8 / 106,7 / 114,3 %). Wybrane wartości: pierwsza strona 757 ms (warm, 1000) / 769 ms (50 000); przewijanie: mediana odstępu klatek 6,9 ms, P99 ≤ 9 ms, 0 odstępów > 100 ms (monitor ≈ 144 Hz); sort/filtr UI P95 7,6 ms (1000) i 57,3 ms (50 000); baza 50 000: P95 81,8 ms; indeksowanie 5000 plików z nagłówkami 4108 plików/s, anulowanie 1,9 ms; 594 miniatury zdekodowane przy 2 workerach (cold). **Pamięć:** ≈ 470 MiB private tuż po starcie okna; ≈ 1,06–1,2 GiB po dekodowaniu miniatur (≈ +580 MiB private, ≈ +700 uchwytów — L-52); 491 MiB stałe bez dekodowania (50 000 rekordów). Metoda, definicje (private / working set / uchwyty / VRAM), inwentarz pamięci i ograniczenia: [raport §3–§6](phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md#3-wyniki--przebieg-końcowy-run-3). Nie ma porównania z innymi programami.

### 7.12. Task 010 — Phase 02-B: pamięć miniatur i okna (2026-12-02; zamrożony build, manifest `manifest-task010.json`; ten sam zestaw 1000 wpisów / 18 plików korpusu; jedna maszyna; n = 1 przebieg końcowy, cold ×2)

Kryteria LIB-12R…27 zarejestrowane **przed** pomiarem ([raport §1](phases/PHASE_02_B_LIBRARY_RELIABILITY.md#1-kryteria-lib-zarejestrowane); skrót bloku w raporcie); ocena mechaniczna `scripts/eval-task010.ps1`; łącznie ≈ 16,2 min aktywnych pomiarów z 40 min. Pomiar obejmuje **wszystkie procesy drzewa** (pamięć prywatna; bez podwójnego liczenia pamięci współdzielonej).

| Wielkość | Wynik |
|---|---|
| Szczyt pamięci prywatnej drzewa, 562 miniatury, 1 worker (LIB-16) | **594,9 / 604,3 MiB** (próg < 800) — PASS; przy 2 workerach 903,7 MiB (informacyjnie) |
| Powrót po zakończeniu pracy (LIB-17) | **10,3 / 10,6 MiB** po 10 s bezczynności przy żywych workerach (Task 009: 532 MiB przy 2 workerach) |
| Cykle otwarcia klipu (LIB-12R, 110 cykli po rozgrzewce) | 123,7 → maks. 140,2 MiB (limit 187,7), uchwyty 622 → 625 (limit 654) — PASS |
| Okno cold / warm, maksimum pamięci prywatnej procesu (LIB-14R) | **958,6 / 903,0 MiB** wobec < 800 — **FAIL**; renderer przy starcie ≈ 452 MiB; po bezczynności 494 / 493 MiB; kryteria wzrostu między przejściami i powrotu spełnione |
| Czas do ustalenia widocznych miniatur (LIB-24) | cold 0,575 s (15 kart), warm 0,022 s; pierwsza strona 1110 / 874 ms |
| Płynność przewijania | p99 interwału 8,0–13,4 ms, 0 interwałów > 33 ms (≈ 144 Hz) |
| CPU / I/O / uchwyty | 1,97 s CPU na 22 s generowania; odczyt 11,4 GiB, zapis 23,2 MiB; uchwyty po zwolnieniu usługi +457 względem startu (L-57); GPU (silniki) **NOT RUN** |

Pełne tabele, model kosztu (stały koszt na workera), odrzucone warianty (wspólne urządzenie ≈ 2,2× wolniej, dekodowanie programowe ≈ 5× wolniej) i ograniczenia: [raport Phase 02-B §4–§6](phases/PHASE_02_B_LIBRARY_RELIABILITY.md#4-część-b--diagnoza-pamięci-miniatur), L-56…L-61. Nie ma porównania z innymi programami.

## 9. Wyniki Task 011 (Phase 03-A, przebieg końcowy na zamrożonym buildzie; szczegóły w [raport Phase 03-A](phases/PHASE_03_A_MEDIA_PLAYER_AUDIO.md))

- Odtwarzacz (materiał syntetyczny): 99,5 % oczekiwanej liczby klatek 1080p60, 0 spóźnionych; seek: pierwsza klatka ≤ 143 ms (dokładny co do klatki); skew A/V na etapie prezentera p95 2,4 ms (model urządzenia), 8,1 ms (rzeczywisty punkt końcowy, wyciszony); wzrost zasobów po 10 cyklach: 0 uchwytów / −0,01 MiB na cykl. Pomiar nie obejmuje fizycznego opóźnienia głośnik/monitor.
- Renderer (UI-R01): puste okno 450–550 MiB pamięci prywatnej na NVIDIA niezależnie od backendu; domyślny Vulkan ≈ +80 MiB względem jawnego Vulkan/DX12; bez progu — rekomendacja w raporcie.
- Biblioteka (LIB-14R2): cold maks. 826,6 MiB (**FAIL** progu 800), warm 769,4 MiB; miniatura czyta ≤ 26 % pliku i ≤ 3,2 MiB (odczyt logiczny; dysk fizyczny NOT RUN).
- Rzeczywiste klipy (PLY-13, 5 klipów): 3 s odtwarzania ≥ 0,85 × fps; seek 25/50 % w oknie, seek 75 % poza zarejestrowanym oknem, jeden seek 1169 ms; **FAIL**.

## 10. Wyniki Task 012 (Phase 03-A2/B; przebiegi na zamrożonym buildzie; szczegóły w [PHASE_03_A2](phases/PHASE_03_A2_PLAYBACK_ACCURACY.md) i [PHASE_03_B](phases/PHASE_03_B_HEVC_BACKEND.md))

* **Seek dokładny (MF, syntetyczne, 1824 seeki):** pierwsza klatka p50 166,5 / p95 439,7 / max 649,3 ms; 0 niezgodności; 300 seeków: −0,2 MiB pamięci prywatnej, uchwyty 703 → 700.
* **Seek dokładny (FFmpeg HEVC, 1824 seeki):** p95 612 / max 911 ms; 0 niezgodności; 300 seeków: −1,6 MiB, uchwyty 611 → 609.
* **Rzeczywiste klipy GG (5):** czas pierwszej klatki dokładnego seeku ≤ 831 ms w czterech klipach; w klipie z długim GOP 1080p60 1049 / 989 ms (próg 1000 ms; przebiegi 1 i 2).
* **HEVC, dekodowanie sprzętowe (jedno urządzenie):** silnik „Video Codec 0” procesu max 28,4 % (1080p60) / 56,4 % (4K30); zero klatek w pamięci systemowej; pamięć prywatna stabilna; 0 uchwytów na cykl otwórz/graj/zamknij; czas otwarcia 256–267 ms. Czas procesora ≈ 1 % rdzenia — **orientacyjnie** (gruby krok pomiaru, L-67).
* **Znalezisko:** ładowanie/zwalnianie DLL FFmpeg przecieka ≈ 34 uchwytów na cykl (L-69) — biblioteki ładowane raz na proces.

## 11. Wyniki Task 013 (Phase 04-A; przebiegi na zamrożonych binariach, release; szczegóły w [raport fazy](phases/PHASE_04_A_MULTI_RANGE_EDITOR.md))

Jedna maszyna, materiał syntetyczny, plik w pamięci podręcznej systemu (zimny dysk: NOT RUN, L-83). Przebieg oficjalny r2 (manifest `task013-official-r2`): **RUN FAIL** z powodu jednego kryterium cykli (poniżej); r1 (bez cykli): PASS.

* **Skan pakietów:** 9000 pakietów (5 min) 77 ms; 300–1800 pakietów 5–16 ms; ładowanie FFmpeg ≈ 440–450 ms (SHA-256 DLL); proces mediana 471–559 ms.
* **Okno, edytor:** otwarcie 599–618 ms (klip 30 s) / 751–759 ms (5 min); dokładny seek 7–8 ms; klatka UI p95 8,1–8,3 ms, maks. 9,2–10,4 ms (r1 z zapisem zrzutu ekranu: maks. 65–70 ms — jedna wolna klatka z kodowania PNG, zrzut usunięty z pomiaru); working set szczytowy 361–380 MiB, CPU 0,9–1,4 s na samotest.
* **Zapis szybki w oknie (UI nie blokuje się):** 35–42 ms (30 s), 416–451 ms (5 min, 121 s wyniku); maks. klatka UI w trakcie zapisu 7,2–8,5 ms.
* **Podgląd połączony:** 0 próbek w odrzuconej luce; p95 A/V ≤ 2,4 ms.
* **HEVC w oknie:** otwarcie 793 ms (8-bit), 819 ms (Main10); working set 329–330 MiB.
* **Zapis (19 scenariuszy): 19 PASS**; SHA-256 11 oryginałów bez zmian.
* **Cykle otwarcia/zamknięcia edytora (8):** uchwyty +0,0/cykl; pamięć prywatna H.264 **+36,3 MiB (FAIL, kryterium ≤ 20 MiB)**, HEVC −5,2 MiB; diagnostyka 30 cykli (nieoficjalna): 626–644 MiB bez trendu liniowego (L-86).
* **Nie mierzono:** zimny dysk, nagrania > 5 min, interakcja myszą, zapis dokładny.

## 12. Wyniki Task 014 (Phase 04-B; zamrożone binaria generacji task014-g1/g2-large; szczegóły w [PHASE_04_B](phases/PHASE_04_B_ACCURATE_SAVE_RELIABILITY.md))

Pomiary własne, jeden komputer, materiał syntetyczny; liczby poniżej to wyniki przebiegów oficjalnych, nie obietnice wydajności.

* **ENC-01 (120 s, 720p30):** `h264_nvenc` 10,7 s (11,2× czasu rzeczywistego), 80,7 MiB, PSNR 52,5 dB, SSIM 0,9989, sprzęt wykazany; `h264_mf` 10,6 s, 72,8 MiB, PSNR 49,6 dB, SSIM 0,9981, sprzęt niewykazany.
* **EDIT-14R (okno, 30 cykli):** H.264: uchwyty +0,1/cykl, pamięć prywatna +17,9 MiB (limit 20); HEVC (FFmpeg): −0,0/cykl, −1,9 MiB; szczytowy working set okna 409 / 350 MiB.
* **EDIT-25 (źródło 1080p 4,76 GiB):** dokładny zapis 20 s ze środka 6,8 s (×2,9 czasu rzeczywistego), szczytowy working set procesu narzędzia 32 MiB; zapis szybki 2×60 s: 5,2 s, 39 MiB; szczytowy working set 32–39 MiB przy źródle 4,76 GiB (porównania z małym źródłem nie mierzono, więc zależności od rozmiaru nie wnioskujemy).
* **Dokładny zapis, małe klipy (720p):** ≈ 2 s dla 1…10 s materiału (stały koszt uruchomienia procesu, weryfikacji przypięć i odczytu zwrotnego dominuje); 5 min → 2 min (EDIT-16a) 11 s (×10,8).
* Budżet pomiarów aktywnych: ≈ 49 min wg szacunku z logów (zgoda ≤ 60 min).

## Task 015 — pomiary eksportu (generacja `task015-g3`, materiał syntetyczny, NVENC H.264, LGPL FFmpeg n8.1.3)

Pomiar, nie obietnica; jedna maszyna, jedna scena na przypadek, brak powtórzeń statystycznych (jeden przebieg oficjalny na grupę w g3 plus g2). Surowe wyniki: `perf-results/task015/official-g3-*.json` (poza Git).

| Przypadek | Wynik |
|---|---|
| Cały film 720p30 30 s, jakość | 17,56 MB, 5,75 s |
| 1080p60 60 s (scena zaszumiona), limit 25 MB | 23 408 040 B (93,6 %), 1 próba, ok. 21 s |
| to samo, limit 25 MiB | 23 408 099 B (89,3 % limitu), 1 próba |
| to samo, limit 12 MB | brak pliku; koder zostaje przy ok. 14,7 MB (L-93) |
| film 720p30 90 s, 25 MB | 23 748 858 B (95 %), 1 próba, ok. 11 s |
| film 720p30 90 s, 10 MB | brak pliku; ok. 10,5 MB po 3 próbach (L-93) |
| EXP-14 zasoby (1080p60 60 s, 25 MB) | 22,6 s; okno 19,4 MiB; proces kodujący szczyt 833 MiB, CPU 32,5 s, odczyt 1152 MiB, zapis 22 MiB; GPU Video Encode: 11 niezerowych próbek z 58 |
| Skan przez pomocnika vs w procesie (mediana) | 529 vs 13,5 ms (30 s); 621 vs 74,5 ms (300 s); 1980 vs 1402 ms (duży plik) |
| Szybki zapis przez pomocnika vs w procesie | 1,5 s vs 0,5 s, bajty identyczne |

Wnioski ograniczone: narzut procesu pomocniczego to głównie start i ładowanie bibliotek (rzędu 0,5 s); wykorzystanie limitu 89–95 % wynika z ostrożnej rezerwy modelu i może być poprawione dopiero po kalibracji na więcej scen. Brak pomiarów na realnych nagraniach z gier.

## Task 016 — koszty zasobów eksportu (generacja `task016-g3`, materiał syntetyczny, NVENC; jedno urządzenie)

Metodyka: PHASE_05_B §8 (próbki całego drzewa procesów w tej samej chwili; VRAM i GPU Video Encode co 4. próbkę). Pomiar, nie budżet ani gwarancja.

| Scenariusz | Czas | Szczyt drzewa (prywatna / WS, jedna chwila) | VRAM dedykowana | CPU drzewa | I/O | Wynik |
|---|---|---|---|---|---|---|
| 1080p60, 60 s, H.264, limit 25 MB (scenariusz EXP-14 z Task 015, ścieżka zwykła) | 22,8 s | 863 / 661 MiB | 207 MiB | 78,9 s (347 % rdzenia) | 363 MiB | 23,4 MB, GPU Video Encode: 5 próbek niezerowych |
| 1080p30, 30 s, HEVC, limit 10 MB | 7,5 s | 671 / 440 MiB | 234 MiB | 4,0 s (54 % rdzenia) | 310 MiB | 9,84 MB, GPU Video Encode: 1 próbka niezerowa |

„833 MiB” z Task 015 = szczyt jednego procesu kodującego (nie drzewa); „19,4 MiB” (proces okna) — **nie zweryfikowane ponownie** (NOT RUN, L-98); różnica CPU 32,5 s vs 78,9 s niewyjaśniona (L-99). Sumy szczytów poszczególnych procesów z różnych chwil (1035 MiB) nie są szczytem drzewa.

## Task 017-S — koszt walidacji pliku wynikowego (OUT-RES-01; informacja, nie ocena wydajności)
Generacja `task017s-g4`/`g5`, dane syntetyczne (`film_5tracks.mp4` 10 s/5 ścieżek, `film5min.mp4` 300 s/3 ścieżki), NVENC, 720p30, 5000 kbit/s, ścieżki osobno; pojedyncze przebiegi, próbnik drzewa procesów co ≈ 200–300 ms (`perf-results/task017s/res-1/summary.json`). Film 300 s: eksport 27,1 s (kodowanie ≈ 16 s), walidacja samodzielna 4,7 s, szczyt pamięci prywatnej drzewa 495 MiB, Video Encode do 99,9 %, Video Decode 0 % (dekodowanie programowe), brak procesów po zakończeniu. Pamięć procesu dekodującego (25 ms): 86,7 / 81,2 / 110,2 MiB dla 10 / 30 / 300 s. Anulowanie walidacji: zatrzymanie ≈ 40 ms po żądaniu. Zastrzeżenia: L-117.

## Task 017-T — koszt miniatur i przebiegów fali (informacja, nie ocena wydajności)
Generacje `task017t-g3` (usługi, `mf-edittool`) i `task017t-g4` (okno); materiał syntetyczny 640×360, 297–300 s; pojedyncze oficjalne przebiegi, jedno urządzenie; wartości z [LIBRARY_EDITOR_UX §13.6](phases/LIBRARY_EDITOR_UX.md). Miniatury: kompletny widok 10–14 kafelków 0,75 s (jeden helper, klatki kluczowe); zoom+przewijanie 10 widoków ≈ 1,8 s; cache nigdy ponad budżet. Fale: pierwszy wynik 0,79 s, komplet 297 s × 3 ścieżki w 1,38 s (analiza dekodowania ≈ 200× czasu rzeczywistego), obwiednia 178 320 B, pliki robocze ≤ 2,88 MB, 1 proces `ffmpeg.exe` naraz. Okno: prywatna pamięć 514 → 549 MiB (otwarty edytor + odtwarzacz), po zamknięciu wszystkiego 532 MiB (+17,6), wzrost w cyklach 1,6 MiB; VRAM 286,3 → 288,1 MiB; CPU 0,27 → 4,66 s po trzech cyklach; odczyty procesu okna ≈ 345 MiB na cykl (przyczyna niezbadana). Nie mierzono filmów 4K, HEVC ani ≥ 1 h (NOT RUN).

## Task 017-U — koszt autosave/watchera i odczyty edytora (informacja, nie ocena wydajności; dane syntetyczne, zamrożone `task017u-g4`/`g6`)

Źródła: `perf-results/task017u/` (`watch-window-g6-run1.json`, `io-attrib-g6-run1.json`, `ux-res-g6-run1.json`, `cycles-g6-run1.json`); wyniki i granice: [LIBRARY_EDITOR_UX §14](phases/LIBRARY_EDITOR_UX.md).
- **Bezczynność okna (20 s, pusta biblioteka):** CPU 0,0 s zarówno z watcherem, jak i z `--no-watch`; zestaw roboczy 274,2 vs 273,6 MiB; pamięć prywatna 475,3 vs 473,8 MiB; uchwyty 1180 vs 1173; wątki 56 vs 54.
- **Czas od gotowego pliku do widoku w bibliotece:** ≈ 3,3 s (test LIB-WATCH-01 S1), 3,8–4,4 s w oknie (okres ciszy + dwie kontrole stabilności; nie jest optymalizowany).
- **Autosave:** pierwszy zapis 706–726 ms po zmianie, seria 40 zmian = 1 zapis; najdłuższy czas niezapisanej zmiany ≈ 3 s + zapis (konstrukcja, nie pomiar). Koszt CPU/pamięci podczas aktywnego zapisu nie był mierzony osobno (NOT RUN).
- **Odczyty procesu okna (logiczne, `ReadTransferCount`) na otwarcie edytora:** `g2` ≈ 344 MiB (dwie weryfikacje SHA-256 zestawu FFmpeg ≈ 178 MiB każda, po jednej w usłudze miniatur i w usłudze fal) → `g4`/`g6` ≈ 184 MiB (jedna wspólna weryfikacja, D-104); skok w ≈ 1,5 s po „Edytuj zakresy”, brak odczytów przy zaznaczeniu klipu; CPU okna na otwarcie ≈ 1,5 → ≈ 1,0 s.
- **UX-RES (g6):** pamięć prywatna przed 513,3 → edytor otwarty 549,0 → po zamknięciu edytora (podgląd otwarty) 548,0 (+34,7, **UX-RES-01 FAIL**, próg 20 MiB bez zmian) → po zamknięciu wszystkiego 527,1 (+13,8, UX-RES-02 PASS); 3 cykle 527,1 / 530,6 / 531,4 MiB (UX-RES-03 PASS, +4,3).
- **10 cykli (g6, diagnostyka):** prywatna pamięć 525,4 (cykl 1) → 548,9 MiB (cykl 10), zestaw roboczy 316,5 → 337,4 MiB, uchwyty 1578 → 1574, wątki 68 → 66, procesy pomocnicze 0, odczyty liniowo ≈ 184 MiB/cykl; trend wzrostu pamięci prywatnej nierozstrzygnięty (L-130). NOT RUN: materiał godzinny, 4K, HEVC, VRAM.

## Task 017-V — diagnostyka pamięci edytora (informacja, nie ocena wydajności; dane syntetyczne, zamrożone `task017v-g2`)

Kryteria werdyktu zapisane w nagłówku `scripts/task017v-mem-diag.ps1` przed przebiegiem; po rozgrzewce 3 cykle. **Edytor + odtwarzacz, 10 cykli:** pamięć prywatna: średnia pierwszej trzeciej 550,2 MiB, ostatniej 553,9 MiB, nachylenie 0,51 MiB/cykl, uchwyty −13, wątki −8 → BOUNDED-OBSERVED. **Tylko odtwarzacz, 8 cykli:** 481,4 → 488,3 MiB, 0,99 MiB/cykl, uchwyty −10, wątki −5 → BOUNDED-OBSERVED. Progi UX-RES (20 MiB) bez zmian: UX-RES-01 **FAIL** (+34,7 MiB, Task 017-U), UX-RES-02 PASS (+13,8), UX-RES-03 PASS (+4,3). To obserwacja w oknie 10 cykli, nie dowód braku wycieku (L-130 otwarte). Koszt watchera: jeden dodatkowy skan uzgadniający folderu po jego uzbrojeniu; maks. nieaktualność po utracie informacji ≈ 30 s + skan (zmierzone 30,0–30,1 s w S12/WATCH-R03).

## Task 025 — koszt wykrywania gier (informacja, nie ocena wydajności całej aplikacji; zamrożona generacja `disc-r2`)

Mierzony wyłącznie własny proces `mf-gamedisc watch` (komputer dowodowy, 12 rdzeni, ≈ 300 procesów w systemie), binaria zamrożone, kryteria zarejestrowane w nagłówku `scripts/measure-task025-discovery.ps1` przed przebiegiem. **Wynik: 15/15 PASS.** IDLE (120 s, 1000 ms): CPU 0,54 % jednego rdzenia, uchwyty 120 → 120, wzrost pamięci prywatnej po rozgrzewce +0,17 MiB, migawka mean/p95/max 15,7/20,5/22,2 ms, klasyfikacja 0,65 ms. STRESS (60 s, 250 ms): CPU 2,35 %, uchwyty 114 → 114, −0,05 MiB, migawka p95 21,7 ms. CHURN (205 s, 26 atrap okien, 8 zabitych): CPU 0,77 %, 26/26 `Started` i 26/26 `Ended` (po PID), 0 pozostałych procesów, uchwyty 114 → 114, −0,02 MiB. Szczyt zestawu roboczego ≈ 7 MiB. Wcześniejszy oficjalny przebieg `disc-r1` (te same binaria) miał 2 kryteria FAIL z powodu wady oceniacza (dopasowanie po nazwie pliku zamiast po PID) — zachowany w `perf-results/task025/disc-r1-result.json`. **Niezmierzone:** wpływ na liczbę klatek uruchomionej gry (L-185), GPU (N/A). Szczegóły: [raport §8](phases/GAME_DISCOVERY.md).

## Task 026 — weryfikacja końcowa: generacja `rec-g3` (końcowy kandydat; to NIE jest pomiar nagrywarki)

Generacja `rec-g3` zbudowana i zamrożona z końcowych źródeł (L-200 zamknięte; `rec-g1`/`rec-g2` zachowane), te same kryteria REC-SYN-01…04, rozszerzone raportowanie. **29/29 PASS** (26 kryteriów + 3 pozycje raportujące rozliczenie klatek), 0 FAIL, 0 BLOCKED. 720p30/30 s i 300 s oraz 1080p60/30 s: wszystkie klatki źródła dostarczone, zakodowane i **obecne w pliku jako różne obrazy** (900/900, 9000/9000, 1800/1800), 0 odrzuconych, 0 powielonych, 0 utraconych; przesunięcie A/V 0 ms na źródłach syntetycznych (zgodne z konstrukcją; nie dowodzi synchronizacji rzeczywistego przechwytywania). CPU całego potoku (rejestrator + helper): 2,8 % / 10,1 % / 2,7 % jednego rdzenia (720p30 / 1080p60 / 300 s); pamięć prywatna helpera szczyt 290–340 MiB, rejestratora 4–17 MiB; GPU VideoEncode szczyt 9,4 % / 40,2 % / 9,9 %, pamięć GPU dedykowana helpera 125–146 MiB; zapis na dysk 1,5 / 5,6 / 2,3 MiB/s; 25 cykli: uchwyty 73 → 73, pamięć −0,07 MiB, 0 procesów potomnych; 300 s: nachylenie pamięci rejestratora −0,07, helpera −0,04 MiB/min. Szczegóły, metody i zastrzeżenia: [raport Task 026 §14.6](phases/RECORDING_CORE_FOUNDATION.md). Nie mierzono wpływu na FPS gry ani rzeczywistego przechwytywania.
## Task 026 — koszt i stabilność syntetycznego potoku nagrywania (informacja o fundamencie; to NIE jest pomiar nagrywarki; zamrożona generacja `rec-g2`)

Mierzony własny proces `mf-rec-synth` i jego procesy potomne (helper FFmpeg, NVENC), na obrazach i tonach generowanych w tym samym procesie (komputer dowodowy, 12 rdzeni logicznych); binarium, skrypt i źródła zamrożone, kryteria REC-SYN-01…04 zarejestrowane w nagłówku `scripts/measure-task026-recording.ps1` przed przebiegiem. **Wynik: 26/26 PASS.** 720p30 przez 30 s: 900/900 klatek, 0 zgubionych, przesunięcie A/V 0 ms (po ponownym zdekodowaniu pliku), CPU rejestratora/helpera 0,7 %/1,8 % jednego rdzenia, licznik GPU kodowania ≤ 4 %. 1080p60 przez 30 s: 1800/1800, 0 zgubionych, CPU 2,3 %/13 %, GPU ≤ 17,3 %. 25 nagrań po 2 s w jednym procesie: uchwyty 79 → 75, wątki 6 → 1, pamięć −1,75 MiB, 0 procesów pozostałych. 720p30 przez 300 s: 9000/9000, nachylenie pamięci rejestratora 0,017 MiB/min i helpera 0,205 MiB/min, uchwyty 79 → 70. Szczyt pamięci prywatnej helpera 288–349 MiB. **Zastrzeżenia:** rejestrator sam generuje obrazy i kopiuje je przez CPU (L-190); CPU potomków jest dolnym oszacowaniem; **niezmierzone:** wpływ na liczbę klatek gry, rzeczywiste przechwytywanie i audio, nagrania dłuższe niż 300 s, dysk. Wcześniejszy oficjalny przebieg `rec-g1` (to samo binarium) miał wadę ewaluatora w trzech kontrolach końcowych REC-SYN-03 (puste próbki po zakończeniu procesu) — zachowany w `perf-results/task026/rec-g1-result.json`, przeliczenie w [raporcie §5](phases/RECORDING_CORE_FOUNDATION.md). Pierwszy przebieg deweloperski ujawnił start kodera ≈ 1 s (34 z 240 klatek zgubionych) — L-197.

## Task 027 — koszt i stabilność przechwytywania okna testowego (informacja, nie ocena wydajności; zamrożona generacja `cap-g1`, przebieg oficjalny r1, 905 s)

Źródło: okno testowe własnego procesu, NVENC, jedna maszyna (nie izolowana). Kryteria zarejestrowane przed przebiegiem; 78 PASS, 0 FAIL, 6 N/A. Średnie CPU (% jednego rdzenia, względem czasu nagrania; dolne ograniczenie, L-209): 720p30 worker 0,8 / koder 2,7 / potok 3,5; 1080p30 1,8 / 2,8 / 4,6; 720p60 1,1 / 5,4 / 6,5; 1080p60 3,5 / 5,4 / 8,9; 300 s 720p30 0,4 / 2,4 / 2,8. Pamięć prywatna szczyt: worker 42 (720p) / 86 MiB (1080p), koder 288–348 MiB. GPU: VideoEncode kodera max 9,8 / 20 / 18,9 / 40,4 %; kopia GPU→CPU średnio 1,0–1,1 ms (720p), 2,4–2,5 ms (1080p). Zapis 1,2–2,0 MiB/s. Stabilność: 300 s — nachylenie pamięci workera −0,13 MiB/min, uchwyty 297 → 188; 25 sesji — uchwyty nadzorcy 88 → 88. Pokrycie: 0 % brakujących obrazów okna w 720p30/1080p30/720p60/300 s, 1080p60 2,95 % (tylko raportowane). Pełne tabele: [raport](phases/WINDOW_CAPTURE_INTEGRATION.md) §7. Nie zmierzono opóźnienia ani wpływu na grę.

## Task 028 — przechwytywanie 1080p60 (informacja; zamrożona generacja `cap-g3`, jedna maszyna, nie izolowana)

Źródło: własne okno testowe (D3D flip model), NVENC, 8000 kb/s. Szczegóły i ograniczenia: [CAPTURE_PERFORMANCE_1080P60](phases/CAPTURE_PERFORMANCE_1080P60.md) §7–§10.

| Przebieg | Utrata od źródła do pliku | Uwagi |
|---|---|---|
| 1080p60 D3D 3 × 30 s | 0 / 0 / 0 % | po 1 powtórzeniu na krawędzi startu |
| 1080p60 D3D 300 s | **1,078 %** (FAIL, limit 0,5 %) | 188 przerzedzeń przy opóźnieniach wątku producenta ≈ 100 ms |
| 720p30 przed → po | 0 → 0 % | |
| 1080p30 przed → po | 0,111 → 0 % | |
| 720p60 przed → po | 8,0 → **15,3 %** (FAIL) | postój zapisu do kodera 0,3 s / 1,94 s (L-215) |

Przebieg 300 s: CPU worker 3,8 % jednego rdzenia, koder 9,7 %, potok 13,4 %; pamięć prywatna workera 113,3 MiB (bez wzrostu); GPU workera 3D 18,7 % (średnia), koder VideoEncode 40,3 %; malowanie → wejście kodera mediana 40,2 ms, p99 59,1 ms. Opóźnienie szkło → plik NOT MEASURED (L-217).

## Task 028 runda 2 — przechwytywanie 1080p60 (informacja; zamrożona generacja `cap-g4`, jedna maszyna, nie izolowana)

Źródło: własne okna testowe, NVENC; przebiegi oceniające utratę/opóźnienie **bez zewnętrznego próbnika** (próbnik wewnątrzprocesowy). Szczegóły i ograniczenia: [CAPTURE_STABILIZATION_R2](phases/CAPTURE_STABILIZATION_R2.md) §9–§10. Nie porównywać wprost z `cap-g3` (inny tryb próbkowania).

| Przebieg | Utrata od źródła do pliku | Uwagi |
|---|---|---|
| 1080p60 D3D 3 × 30 s | 0 / 0 / 0,056 % | 1 powtórzenie na przebieg; opóźnienie slotu p99 1,2–1,5 ms, maks. 3,0–4,1 ms; 0 postojów |
| 1080p60 D3D 300 s (`light`) | **0 %** (PASS) | 1 powtórzenie; opóźnienie slotu maks. 2,15 ms; kolejka ≤ 1; nachylenie pamięci workera −0,67 MiB/min |
| 1080p60 GDI 3 × 30 s | 20,5–21,0 % (raportowane, niesądzone; po dostarczeniu 0 %) | L-216 |
| 720p30, 1080p30 przed → po | 0 → 0 % | |
| 720p60 D3D przed → po | 0 → 0 % | |
| 720p60 GDI przed → po (3 pary) | 1,00 → 4,50 %, 2,28 → 4,17 %, 1,17 → 2,39 % (**3 × FAIL**) | po dostarczeniu 0 %; zmienność źródła GDI (L-216, L-221) |

Para zasobowa 1080p60 D3D (`full`, 30 s): CPU potoku 7,9 → 10,1 % jednego rdzenia, pamięć prywatna workera 87,5 → 127,3 MiB (bufor śladu ≈ 43 MiB), zestaw roboczy ≈ 100 MiB, enkoder GPU `videoencode` ≈ 31 % (średnio), VRAM workera 34 MiB i enkodera 146 MiB (bez zmian), dysk ≈ 2,0 MiB/s. Opóźnienie malowanie → wejście kodera mediana 40–42 ms (CZĘŚCIOWE; kodowanie, trwałość i szkło → plik NOT MEASURED).

## Task 028 runda 3 — przechwytywanie 1080p60 po L-220 (informacja; zamrożona generacja `cap-g5`, jedna maszyna, nie izolowana)

Źródło: własne okna testowe, NVENC. Szczegóły: [CAPTURE_FINAL_VERIFICATION](phases/CAPTURE_FINAL_VERIFICATION.md) §3–§6. Nie porównywać wprost z `cap-g4` (stan źródła inny w przebiegu 300 s).

| Przebieg | Utrata od źródła do pliku | Uwagi |
|---|---|---|
| 1080p60 D3D 3 × 30 s | 0 / 0 / 0 % | 1 powtórzenie; opóźnienie slotu p99 1,73–1,87 ms, maks. 2,4–3,3 ms |
| 1080p60 D3D 300 s | **0,439 %** (limit 0,5 %) | 80 powtórzeń, 77 przerzedzonych, opóźnienie slotu mediana 1,54 / p99 4,52 / maks. 12,3 ms (L-224) |
| 1080p60 D3D, wzorzec lokalny 3 × 30 s (CAP-28-I) | 0 % | 1799 różnych z 1800 klatek, 1805 kolizji skrótu |
| 720p60 GDI ×6 pary, D3D ×1 | 0 → 0 % | stan „ciepły” (L-221) |
| 720p30 przed → po | 0 → 0,78 % | limit +1,0 pp |
| 1080p30 przed → po | 0 → 0 % | |

Koszt L-220: CAP-28-G CPU potoku 7,2 → 9,6 % jednego rdzenia (limit +5 pp), worker prywatny 87,3 → 135,2 MiB (w tym bufor śladu i jeden bufor obrazu 8,29 MB); porównanie równych obrazów 1080p w potoku ≈ 1,7 ms, w izolacji 0,4–0,6 ms. 300 s: CPU potoku 14 % (worker 6 %, koder 8 %), nachylenie pamięci workera −0,47 MiB/min; opóźnienie malowanie → wejście kodera mediana 36,7 ms, p99 53,3 ms (CZĘŚCIOWE).

## Task 028 runda 4 — przechwytywanie 1080p60 po L-225/L-223 (informacja; zamrożona generacja `cap-g6`, jedna maszyna, nie izolowana)

Źródło: własne okna testowe, NVENC. Szczegóły: [CAPTURE_FINAL_FIXES_R4](phases/CAPTURE_FINAL_FIXES_R4.md) §6–§7. Stan maszyny inny niż w `cap-g5` (start kodera często ≈ 1,4 s zamiast ≈ 0,2 s; GDI 720p60 traci 5–10 % także w starej wersji).

| Przebieg | Utrata od źródła do pliku | Uwagi |
|---|---|---|
| 1080p60 D3D 3 × 30 s | 0,056 / 0 / 0 % | powtórzenia 2 / 1 / 1; opóźnienie slotu p99 1,67–2,36 ms, maks. 2,3–5,9 ms |
| 1080p60 D3D 300 s | 0 % | 1 powtórzenie, 0 przerzedzonych, opóźnienie slotu 0,59 / 1,51 / 8,46 ms; potok 9,3 % jednego rdzenia |
| 1080p60 D3D, wzorzec lokalny 3 × 30 s (CAP-28-I) | PASS | 1805 porównań dokładnych w 95–99 ms łącznie, maks. 383 µs |
| 720p60 GDI ×6 par | 8,6 → 7,1; 8,5 → 6,3; 9,95 → 9,3; 8,4 → 5,1; 9,3 → 7,3; **5,17 → 7,6 % (FAIL, L-221)** | po dostarczeniu 0 % w obu wersjach |
| 720p30, 1080p30, 720p60 D3D przed → po | 0 → 0; 0,111 → 0; 0 → 0 % | |

CAP-28-G: CPU potoku 9,7 → 12,2 % jednego rdzenia (limit +5 pp), worker prywatny 87,4 → 143,2 MiB.

## Task 029 — przechwytywanie dźwięku własnych procesów testowych (informacja; zamrożona generacja `aud-g3`, jedna maszyna, nie izolowana)

Długi przebieg A/V 1080p60, 280 s, dwie ścieżki process loopback (próbkowanie ≈ 1 s, `Get-Process`): pracownik nagrywający ≈ 14,8 % jednego rdzenia (z obrazem 1080p60), pamięć prywatna 82,6 → 90,7 MiB (jeden skok, potem płasko; nachylenie 0,31 MiB/min), uchwyty 396–401, wątki ≈ 21; koder ≈ 17,8 % rdzenia; generatory ≤ 0,05 %. Synchronizacja ścieżek −7,5 ms (maks. 10 ms), A/V +9,0 ms (maks. 10,5 ms), dryf ≤ 0,13 ms w 280 s. Aktywacja źródła ≈ 15 ms; opóźnienie odczytu pakietu ≈ 10 ms. Wyniki: `perf-results/task029/official/` (poza Git); raport: [PROCESS_AUDIO_CAPTURE.md](phases/PROCESS_AUDIO_CAPTURE.md).

## Task 031 — koszt wygładzania zdarzeń umieszczenia (informacja; zamrożona generacja `aud-g5`, jedna maszyna, nie izolowana)

- **Bench** (`B-bench-correction`, kompilacja release, 600 s audio, 725 zdarzeń, 2500 ppm): bez wygładzania 0,0255 s CPU (0,0042 % rdzenia), z wygładzaniem 0,0487 s (0,0081 % rdzenia; 348 000 ramek w rampach). Dla porównania korekcja dryfu: 1,53 s (0,25 %).
- **Pamięć:** ≤ 960 ramek kopii na jedno przenikanie plus dziennik zdarzeń ≤ 256 wpisów (stałe ograniczenia w kodzie). Pamięć prywatna pracownika w przebiegach `P-*`: 35,0–35,7 MiB, z wygładzaniem i bez — bez mierzalnej różnicy.
- **Opóźnienie:** 0. Wygładzanie zmienia wyłącznie ramki wstrzymane (HOLD 500 ms), więc nie przesuwa chwili zapisu.
- **Jakość** (zdekodowany plik, AAC 128k; dB poniżej odniesienia w pasmach obcych ról):

| Zdarzenia | Twarde | Wygładzone |
|---|---|---|
| nakładania | 43,0–44,3 dB | 85,5–90,1 dB |
| luki | 38,0–39,6 dB | 50,3–52,5 dB |

  Na poziomie próbek luki osiągają 86–88 dB, co wskazuje na artefakt kodeka (L-242). Szczegóły: [raport Task 031 §9](phases/AUDIO_QUALITY_SOURCE_TRUST.md).
