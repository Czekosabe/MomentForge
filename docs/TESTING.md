# TESTING — strategia, procedury i scenariusze testowe

Źródło prawdy dla strategii testów. Bramki i statusy: [QUALITY_GATES.md](QUALITY_GATES.md). Wydajność: [PERFORMANCE.md](PERFORMANCE.md). Stan na Phase 00: **brak kodu, brak testów aplikacji**; istnieje wyłącznie bramka dokumentacyjna (`scripts/check-docs.ps1`).

## 1. Piramida testów (docelowa)

| Warstwa | Cel | Narzędzia (kandydaci) | Od fazy |
|---|---|---|---|
| Jednostkowe | logika czysta: czas/PTS, EDL, planer eksportu, estymator rozmiaru, jednostki (MB/MiB/Mb/s), polityki buforów | `cargo test`/`cargo nextest` | 01 |
| Property-based | niezmienniki: konwersje czasu bez dryfu, EDL (cięcia nie zmieniają źródła), estymator monotoniczny, bufory ograniczone nigdy nie przekraczają limitu | `proptest` | 01–02 |
| Integracyjne | potoki z prawdziwymi plikami (probe, demux, mux, export), baza, watcher | `cargo test --test`, fixture'y w `tests/fixtures/` | 02 |
| Poprawność plików multimedialnych | pliki wynikowe odtwarzalne i spójne | `ffprobe`/`ffmpeg -xerror -f null` jako **wyrocznia zewnętrzna** | 01 |
| Regresyjne | każdy naprawiony błąd ma test | zestaw w repo | od pierwszego błędu |
| Fuzzing | parsery wejść niezaufanych, planer eksportu, deserializacja projektów | `cargo fuzz` (Windows/MSVC — do potwierdzenia), alternatywa: `proptest` z generatorami bajtów | 02+ |
| Obsługa błędów | utrata źródła, pełny dysk, uszkodzone pliki | testy z wstrzykiwaniem błędów | 01+ |
| Wydajnościowe | budżety z PERFORMANCE | benchmarki, harness trendów | 01+ |
| Długotrwałe/odpornościowe | wycieki, dryf, stabilność | harness nocny | 01 (PoC) → 08 |
| UI | zachowanie krytyczne UI (responsywność, brak blokad) | testy logiki UI + ręczne scenariusze; automatyzacja UI do oceny | 01+ |
| Dokumentacja | aktualność | `check-docs.ps1` | 00+ |

## 2. Zasady

1. Testy sprawdzają **zachowanie**, nie implementację; asercje nie są osłabiane dla „zielonego” wyniku.
2. Wyrocznie zewnętrzne dla mediów: `ffprobe`/`ffmpeg` (lokalnie GPL build dev — narzędzie testowe, nie część dystrybucji).
3. Fixture'y: małe, **syntetyczne**, generowane skryptem (`lavfi` — jak w audycie), wersjonowane przez skrypt, nie przez pliki binarne; pliki binarne tylko wyjątkowo (`git add -f`) i opisane tutaj. Brak prawdziwych nagrań użytkownika w repo.
4. Testy nie zależą od dostępności konkretnego GPU: testy wymagające sprzętu mają jawny status `BLOCKED` gdy brak urządzenia (nie PASS, nie ciche pominięcie).
5. Testy wymagające przechwytywania ekranu/audio są oznaczone i uruchamiane tylko świadomie (zgoda właściciela, profil `capture` — nie w `quick`).
6. Każdy test długotrwały ma harness z metrykami zasobów i test kontrolny „celowy wyciek”.

## 3. Korpus plików multimedialnych (plan; Phase 02)

Pliki poprawne: H.264/HEVC/AV1 × MP4/MKV/fMP4 × CFR/VFR × 1…N ścieżek audio × Opus/AAC × różne rozdzielczości/FPS/proporcje; pliki graniczne: zero ścieżek audio, ścieżki o różnych częstotliwościach, bardzo długie, duże, z metadanymi Unicode w ścieżce. Pliki uszkodzone: obcięte w losowym punkcie, zerowy rozmiar, zepsuty nagłówek/indeks, losowe bajty, niekompletne (brak `moov`), nagłe zakończenie zapisu. Oczekiwanie: **brak crashu/panic i brak nieograniczonego użycia zasobów**; czytelny błąd; aplikacja żyje.

## 4. Testy dryfu i synchronizacji A/V (Phase 01+)

Syntetyczne źródło impulsów: sygnał audio „klaps” + błysk obrazu o znanym czasie → pomiar różnicy PTS w pliku wynikowym w czasie (1 h i 2 h) → limit dryfu z [PERFORMANCE.md](PERFORMANCE.md). Test z celowym dryfem zegara (resampling ±100 ppm) — korekcja ma go ograniczyć.

## 5. Scenariusze odpornościowe

Pełna lista S-01…S-18: [PERFORMANCE.md §6](PERFORMANCE.md#6-scenariusze). Dla każdego scenariusza w fazie wykonania definiujemy: **warunek początkowy, wstrzyknięcie błędu, oczekiwane zachowanie, metrykę sukcesu, sposób sprzątania**. Zasada: każdy scenariusz kończy się albo odzyskaniem danych, albo jawnym, poprawnym komunikatem — nigdy cichą utratą.

## 6. Macierz wymagań i testów

W Phase 00 puste (nie ma testów); wypełniana od Phase 01. Format:

| Wymaganie | Typ testu | ID testu | Faza | Status ([QUALITY_GATES.md](QUALITY_GATES.md#1-statusy-jedyne-dozwolone)) |
|---|---|---|---|---|
| REQ-NFR-10 (dokumentacja aktualna) | `check-docs.ps1` | G0-01…G0-08 | 00 | zob. [raport fazy](phases/PHASE_00_FOUNDATION.md#wyniki-bramek) |
| pozostałe REQ-* | *do zdefiniowania w fazie realizacji* | — | 01+ | NOT RUN |

## 6a. Stan implementacji (P01-0 + P01-0R, 2026-11-30)

Testy kodu istnieją wyłącznie dla kodu eksperymentalnego w `poc/` (nie dla przyszłej aplikacji). Uruchamia je `cargo test --workspace --locked` (bramka Q-07).

| Zestaw | Plik | Zakres | Typ |
|---|---|---|---|
| Toolchain smoke | `poc/toolchain-smoke/src/lib.rs`, `tests/smoke.rs` | parser nagłówka PE, architektura x64/MSVC binarium, propagacja kodów wyjścia, błędne argumenty | jednostkowe + integracyjne (prawdziwe binarium) |
| Statystyki i trendy (**H09**) | `poc/measurement-harness/src/stats.rs` | mediana/percentyl, Theil–Sen, Mann–Kendall, decymacja; płaski+szum, wzrost 1 MiB/min, rampa→plateau, outliery, braki próbek i nieregularne odstępy, zbyt krótkie dane (`INSUFFICIENT_DATA`), liczniki schodkowe, cykl piłokształtny, wzrost poniżej progu | jednostkowe, deterministyczne dane syntetyczne (LCG, bez losowości) |
| CSV/JSON | `csvio.rs`, `json.rs` | `NA` ≠ 0, wiersze uszkodzone, ograniczenie liczby wierszy, escape'owanie | jednostkowe |
| Windows API | `win.rs`, `gpu.rs` | próbkowanie własnego procesu, wzrost pamięci po dotknięciu, nieistniejący PID, snapshot, wolne miejsce, job object (zabicie drzewa), brakujący licznik GPU, parsowanie nazw instancji | jednostkowe (prawdziwe wywołania systemowe) |
| CLI / konfiguracja | `cli.rs`, `sampler.rs`, `scenarios.rs` | walidacja wejścia, kody wyjścia, twarde limity procesu testowego (256 MiB / 256 uchwytów / 1300 s) | jednostkowe |
| End-to-end (**H06, H07, H08** i pomocnicze) | `poc/measurement-harness/tests/e2e.rs` | normalne i nieoczekiwane zakończenie celu, błędne wejścia (PID, interwał, czas, etykieta, nieistniejący/niedostępny proces, niezapisywalne wyjście, niedostępne dane GPU), anulowanie plikiem, tryb PID (bez zabijania celu), monitorowanie drzewa i jego sprzątanie, limity próbek/bajtów, `clean` tylko własnych plików, `analyze` | integracyjne na prawdziwych binariach, każdy ≤ kilka sekund |
| Długie pomiary (**H01–H05, H10, GPU**) | `scripts/run-p010-measurements.ps1` | scenariusze z kryteriami zarejestrowanymi przed pomiarem | pomiarowe, jawnie wywoływane (`quality.ps1 -Mode measure`, ok. 40 min) |
| Kontrola procesów (**PC1–PC8**, P01-0R) | `poc/measurement-harness/tests/process_control.rs` | start wstrzymany → job → wznowienie; wstrzyknięte błędy; tryb `legacy` jako eksperyment; anulowanie; zabicie harnessu; oszczędzenie niezwiązanych procesów | integracyjne (prawdziwe procesy) |
| Ograniczona analiza trendów (P01-0R) | `tests/analysis_limits.rs` | czas i pamięć dla 600…20 000 punktów i 200 000 wierszy, wolny wzrost 8 h, uszkodzone pliki, remisy, nieregularne znaczniki czasu | integracyjne |
| Kadencja wątków (P01-0R) | `tests/threads_cadence.rs` | rzadki odczyt, świeżość, zapas Toolhelp, walidacja NtQuery, wyłączenie | integracyjne |
| Przechwytywanie obrazu (**A01–A13**, P01-A) | `scripts/run-p01a.ps1`, `poc/capture-poc` (testy jednostkowe: `ids`, `compare`) | własne okno testowe (WGC), DXGI DD za zgodą, macierz adapterów, liczniki GPU, wstrzykiwanie błędów; kryteria zapisane w nagłówku skryptu przed uruchomieniem | pomiarowe, jawnie wywoływane (ok. 23 min aktywnego pomiaru) |
| Testy negatywne bramek | `scripts/test-gates.ps1` | wstrzyknięte defekty w kopiach repozytorium (P0, N1–N26, D1–D5: 32 przypadki) | meta-testy bramek |

Zasady zachowane: testy nie są wyłączane (`#[ignore]` brak), asercje nie były osłabiane (test `peak_working_set >= working_set` bywa niestabilny — [L-13](KNOWN_ISSUES.md), nie zmieniony); testy zależne od sprzętu/maszyny (np. `csrss.exe` dla scenariusza uprawnień) jawnie zgłaszają ograniczenie zamiast cicho przechodzić.

## 6b. Stan implementacji (Task 004, P01-AR, 2026-11-30)

- `cargo test --workspace`: **119 testów** (w tym 36 w `capture-poc`: scheduler 18 deterministycznych symulacji, `stream_stats` 6, `lifecycle` 2, `handles` 3, `identity` 3, `source` 1, `compare`, `ids`; harness 44 + testy integracyjne). Scheduler: 30/60/120 → 60 FPS, nieregularne, statyczne, przerwy, przeciążenie, duplikaty, spóźnione, zmiana rozmiaru, koniec, anulowanie, brak pierwszej klatki, `60000/1001`, **24 h**.
- Testy negatywne bramek: **44 przypadki** (`scripts/test-gates.ps1`), nowe N27–N38 dla Q-16 (dopasowanie nazw testów, pokrycie scenariuszy, wiązanie z binariami, propagacja kodów wyjścia, brak fałszywego PASS).
- Scenariusze rzeczywiste: `scripts/run-p01ar.ps1` (A03R–A15; kryteria zarejestrowane w nagłówku); cykle życia: `mf-capture lifecycle --scenario …`; diagnostyka uchwytów: `mf-capture leakprobe` + spis typów.
- Test niestabilny L-13 zastąpiony deterministycznym „spójne albo oznaczone”; 40/40 powtórzeń `win::tests` bez błędu.

## 6c. Stan implementacji (Task 005, 2026-12-01)

- **Nowe testy jednostkowe/integracyjne w `capture-poc`** (łącznie `cargo test --workspace`: 160 testów w pre-freeze): `ipc` (protokół workera: format/parsowanie, odrzucanie śmieci i zbyt długich linii), `supervisor` (klasyfikacja każdego zakończenia, ograniczony czytnik linii, limit jednego workera, śledzenie postępu), `criteria` (A07R2: progi zarejestrowane przed pomiarem, „nowe maksima”, Theil–Sen, przypadki skoku/trendu/ALPC), `phases` (A04R2: syntetyczny łańcuch idealny, błędne id, pominięty slot, błąd PTS, brak wiersza slotu, brak fazy statycznej, populacje liczników, dokładna oś czasu), `identity` (**deterministyczna symulacja ponownego użycia HWND**: inny PID, inna generacja, brak znacznika, okno zniknęło, pierwszeństwo reguł, ograniczenie okien obcych).
- **`tests/supervisor_fake.rs` (13 testów, bez GPU i okna)** z `mf-fake-worker` (test double protokołu): normalny koniec, anulowanie (kontrolowane, bez terminacji), timeout, utrata źródła (bez restartu), awaria workera (kod wyjścia), błąd inicjalizacji, zawieszony worker (STOP → grace → terminacja jobu), worker ignorujący STOP, nagłe zabicie, **potomek workera ginie z jobem**, śmieci i zbyt długie linie w protokole, **limit jednego aktywnego workera**, domyślna specyfikacja weryfikuje źródło. Każdy test ma własne limity czasu; job gwarantuje brak pozostałości.
- **Harness:** `a11r2_total_tick_cost_split_and_gpu_read_time_stamps_are_reported` (pełny koszt ticku, podział z/bez odczytu GPU, błąd interwału, `gpu_reads.csv` z jawnymi znacznikami).
- **Testy negatywne bramek:** N39–N52 (manifest pomiarowy i Q-18; zob. [QUALITY_GATES §6](QUALITY_GATES.md#6-task-005--manifest-pomiarowy-i-zasada-commita)); `scripts/test-gates.ps1` ma teraz ścisłą kontrolę katalogu tymczasowego przed każdym usunięciem (`Assert-GateScratch`).
- **Scenariusze rzeczywiste:** `scripts/run-task005.ps1` (A03F, A04R2+A15F, A05F, A06F, A07R2-A/B, A08F, A09F, A10F, A11R2, A13F, A14F; kryteria w nagłówku, tryb `-Mini` tylko do sprawdzania samego skryptu) oraz `quality.ps1 -Mode measure` (H01–H10). Mapowanie 10 wymaganych testów cyklu życia: [raport końcowy](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md).

## 6d. Stan implementacji (Task 006, część A)

- `phases`: `SkipPolicy::{STRICT, A04R3}`; testy `a04r3_tolerates_isolated_skips_but_not_runs_or_too_many` (jeden pominięty slot dopuszczony przez A04R3 i odrzucony przez A04R2; seria 3 odrzucona; > 0,1% odrzucone), `a04r3_reports_age_drift_but_judges_the_output_timeline_drift` (wiek klatki raportowany, dryf osi wyjściowej oceniany). `mf-capture a04r2 --policy a04r3`.
- `scripts/run-task005.ps1`: scenariusze `A04R3`, `H10R` (profil Standard z `scripts/harness-profiles.ps1`).

## 7. Środowiska testowe

Laptop referencyjny: [ENVIRONMENT.md](ENVIRONMENT.md) (AMD Ryzen 5 5600H + RTX 3060 Laptop, Windows 11). Ograniczenia: jedna konfiguracja sprzętowa (brak Intel QSV, brak AMD dGPU, brak Windows 10) — zakres wsparcia w dokumentacji musi to odzwierciedlać (R-12). CI zdalne: nie ustalono (brak zdalnego repo; wymaga zgody właściciela).
