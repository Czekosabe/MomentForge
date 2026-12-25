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

## 6e. Stan implementacji (Task 006, część B — P01-D)

- Testy jednostkowe (bez GPU): `mfenc::tests` (parsowanie rate control: poprawne i 11 niepoprawnych wejść; okno bitrate; pakowanie LUID; nazwy), `scene::tests` (nazwy scen, oś czasu zamrożenia), `probe::tests`. Ścieżki GPU/enkodera **nie mają testów jednostkowych** — są ćwiczone scenariuszami D01–D15 (`scripts/run-p01d.ps1`, z kryteriami w nagłówku) i walidacją strumieni (`ffmpeg`/`ffprobe`, PSNR/SSIM).
- Przypadki negatywne: D15 (11 niepoprawnych konfiguracji, exit 2/64, brak strumienia), D13 (brak sprzętowego enkodera → `worker_init_error`, brak ścieżki programowej), D14 (limit rozmiaru), testy ręczne `measure-manifest-ext.ps1` (zmieniony fakt → exit 1; puste klucze → exit 2; brak pliku → exit 2). **Luka:** brak automatycznych negatywnych testów bramek dla manifestu rozszerzonego i dla skryptów P01-D w `scripts/test-gates.ps1` (58 przypadków bez zmian).
- Bramka kodu po dodaniu P01-D: **169 testów** (Q-07 debug i Q-10 release, workspace; w tej sumie nowe testy `mfenc`/`scene`/`probe`).

## 6e2. Stan implementacji (Task 007, część B — domknięcie P01-D)

- Nowe testy jednostkowe: `mfenc::tests::size_gate_*` (twardy limit: równo z limitem, limit±1, zamknięta bramka nie otwiera się, brak dziury po większym pakiecie, zero, przepełnienie), `low_latency_default_is_off_only_for_amd`. Bramka kodu: **172 testy** (debug i release).
- Scenariusze: `run-p01d.ps1` generacji 2 — D16 (diagnostyka AMD: etapy pętli i enkodera), D17 (twardy limit: feed i worker), D18 (oś czasu z lukami: sidecar, MP4 w stałych 60 fps vs `setts`), D14 (twardy limit), D04 po poprawce.
- Testy procesów i skryptów: `scripts/test-p01d-parallel.ps1` (dwa przebiegi jednocześnie, jeden kończy się w trakcie drugiego); `scripts/check-ps-scripts.ps1` + bramka Q-19; `scripts/test-gates.ps1` **74 przypadki** (nowe N53–N68: manifest rozszerzony i checker skryptów).

## 6e3. Stan implementacji (Task 007, część C — P01-G)

- Testy jednostkowe bez GPU: `clock::tests` (pauza/wznowienie/seek, `wall_for`), `mixer::tests` (Goertzel, suma z gain/mute, 8 tonów bez clippingu, over-gain liczony, ring ograniczony, niezależne sterowanie) — razem 7; bramka kodu: **179 testów** (debug i release).
- Scenariusze: `scripts/run-p01g.ps1` (G01–G12, kryteria w nagłówku, manifest przed i po, hashe plików wejściowych); narzędzie `mf-play` (inventory, info, tones, play, seek-bench, first-frame, resume-bench, switch, cycle, mix, bad, leak-probe); materiały: `scripts/make-p01g-media.ps1` (deterministyczne, numer klatki w pasku, ścieżki audio = osobne tony).
- Luki: brak testów automatycznych ścieżek GPU/MF poza scenariuszami; brak testu „tony po seeku” w G09; brak testów okna, audio sprzętowego i zegara audio.

## 6e4. Stan implementacji (Task 008)

- **P01-G domknięcie:** `scripts/run-p01g-r.ps1` (L-38 cykl życia: `mf-life`; L-39: `mf-play tracks|streams`, `container.rs`; G09R: `mf-play mixr`; regresja G02/G03/G06/G08/G09/G11), `scripts/run-hevc-spike.ps1` (FFmpeg LGPL jako narzędzie), `scripts/make-p01g-r-media.ps1`. Testy jednostkowe: `container` (MP4: id/język/nazwa/offsety/CFR-VFR; `quick_check`; powiązanie ścieżek), `live`, `mixer` (okno Hanna), `data`, `thumbs`, `video::fit`.
- **P01-H:** `mf-ui` ze skryptem benchmarków (lib/video/idle/stab) + `scripts/run-p01h.ps1` (HUI-01…12, harness `Gpu`, manifest przed/po). Wariant wolnego I/O: `--thumb-delay-ms`.
- Bramka: `quality.ps1 -Mode full -Strict` PASS=17 (192 testy); luki: brak automatycznego testu GPU/okna poza skryptami pomiarowymi; brak testów dostępności; brak testu z rzeczywistym dyskiem dla anulowania miniaturek.

## 6e5. Stan implementacji (Task 009, część C — Phase 02-A)

Testy w `crates/`: **`media-core`** — testy jednostkowe + 16 testów wrogich wejść (`tests/hostile.rs`: obcięte i puste pliki, 64-bitowy `largesize`, zagnieżdżenia, bomby tabel, przepełnienia); **`library`** — `tests/storage.rs` (7: migracje, `SchemaTooNew`, `Busy`, WAL, integralność, nakładanie folderów), `tests/scanner.rs` (10: metadane rzeczywistych plików, skan przyrostowy, niedostępny folder, anulowanie, nakładające się foldery, junctions niepodążane, długie ścieżki, pliki zmieniane przed chwilą, brak dostępu), `tests/query.rs` (3: sortowanie/filtry, generacje żądań), `tests/thumbs.rs` (6: limity bajtowe, uszkodzony wpis, atomowość, kolejki, priorytet widocznych, anulowanie, migawka startowa); **`library-app`** — 5 testów jednostkowych. Pomiary LIB-01…15: `mf-libtool bench-core/bench-scale` + `mf-library --bench full` sterowane `scripts/run-library-bench.ps1`, ocena `scripts/eval-library-bench.ps1`. Łącznie **239 testów** w `quality.ps1`, testy negatywne bramek **82/82**. Wyniki i ograniczenia: [raport](phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md).

## 6e6. Stan implementacji (Task 010, Phase 02-B)

Nowe testy w `crates/`: `library/tests/userdata.rs` (13: usunięcie i ponowne dodanie folderu, niedostępny folder, nakładające się foldery, jawne czyszczenie, zmiana nazwy/zastąpienie/kopia, tożsamość tymczasowa, migracja v1→v2, plik zmieniony po v1, przerwana migracja, kopia spójna z WAL, otwarcie po nagłym zakończeniu), `identity.rs` (5), `corrupt.rs` (4: 14 plików wrogich i zdrowych, naprawa i ponowne sondowanie, plik zablokowany, plik 3 GiB), `thumbs.rs` (11, +3: czyszczenie, nieudany zapis, zmniejszony limit); `library-app`: `data_dirs.rs` (4), `winshell.rs` (2: ścieżki Unicode, automatycznie zamknięte okno = anulowanie; używają rzeczywistej powłoki Windows). Pomiary: `scripts/run-task010-measurements.ps1` + `scripts/profile-library-memory.ps1` (próbnik drzewa procesów) + `scripts/eval-task010.ps1`; kryteria zapisane przed pomiarem w [raporcie Phase 02-B §1](phases/PHASE_02_B_LIBRARY_RELIABILITY.md). **Nie przetestowano:** interakcji człowieka z oknem wyboru folderu, wyglądu UI, wykorzystania silników GPU.

## 6e7. Stan implementacji (Task 011, Phase 03-A)

Nowe testy: `crates/player` (unit + `tests/engine.rs`: wtrącanie usterek, seek, ograniczone zamknięcie), `crates/audio-win/tests/device.rs` (5; cisza na rzeczywistym punkcie końcowym), `crates/library/tests/identity_safety.rs` (10) + test mutacyjny (ręczny, wynik w raporcie), `png_out` (2). Scenariusze zmierzone: `mf-playtool` PLY-01…13 (kryteria drukowane przed pomiarem), UI-R01, IO-01, HND-01, LIB-14R2; ocena mechaniczna `scripts/eval-task011.ps1` (brak rekordu lub za mało kontroli = FAIL). Ostrzeżenie: `cargo test --workspace` bez `--no-fail-fast` zatrzymuje się na pierwszym błędnym pliku testów (niestabilny czasowo `pc2b…`, L-62) i pomija kolejne crate'y — do logów oceny używać `--no-fail-fast`.

## 6f. Planowane testy i benchmarki wynikające z wymagań (Task 007)

Plan (nie implementacja). Wymagania: [REQUIREMENTS K–T](REQUIREMENTS.md#dodatek-task-007-2026-12-01-wymagania-produktowe-właściciela).

| Obszar | Planowany test | Wymagania | Faza |
|---|---|---|---|
| Moduł nagrywania wyłączony | po starcie z wyłączonym nagrywaniem: brak procesów `capture/worker/supervisor`, brak uchwytów audio/capture, brak zasobów GPU enkodera; włącz → wyłącz → zasoby zwolnione | REQ-MOD-01…03 | 06 |
| Biblioteka: foldery | wiele folderów/dysków, nakładające się foldery (jeden plik = jeden wpis), niedostępny dysk, usunięty/zmieniony/nowy plik, podfoldery on/off, oryginały niezmienione (hash przed/po) | REQ-LIB-10…14 | 02 |
| Biblioteka: sortowanie/filtry | gra, data (3 rodzaje dat), rozmiar, pola dodatkowe, tagi, wyszukiwanie, filtry łączone, zbiorcze przypisanie | REQ-LIB-17…23 | 02 |
| Skalowalność | 100/1000/5000/10 000/50 000 wpisów: czas otwarcia, przewijanie, wyszukiwanie, filtrowanie, czas klatki UI, pamięć, długie przeglądanie, anulowanie zadań po przewinięciu | REQ-SCL-01…08 | 01 (P01-H), 02, 08 |
| Edytor wielofragmentowy | 1, 2, N przedziałów; nakładające się, puste, anulowanie, błąd zapisu; połączenie vs osobne pliki; A/V po połączeniu (dryf ≤ progu) | REQ-EDT-08…13 | 04 |
| Tryb A | stream copy na granicach keyframe; zachowanie ścieżek audio i parametrów; nazwa bezkolizyjna; oryginał niezmieniony (hash); nowy klip widoczny w bibliotece | REQ-SAV-01, 02, SAF | 05 |
| Tryb B | wybór parametrów; **limit rozmiaru weryfikowany na pliku** (wideo + wszystkie audio + narzut kontenera) | REQ-SAV-04…06, EXP-06 | 05 |
| Bezpieczeństwo | przerwanie i brak miejsca w trakcie zapisu: brak plików częściowych, oryginał nietknięty; usunięcie oryginału tylko po weryfikacji i zgodzie | REQ-SAF-01…04 | 05 |
| Kompresja | porównanie enkoderów przy **porównywalnej jakości** (PSNR/SSIM/VMAF), nie przy identycznym bitrate; brak dopełniania | REQ-STO-02, 05, 06 | 01 → 06 |
| Audio | niezależne ścieżki przy przycinaniu; głośność/mute po nagraniu; eksport miksu/ścieżek | REQ-AUD-09…11 | 03–05 |
| Wydajność | budżety stanów ([PERFORMANCE §3a](PERFORMANCE.md#3a-budżety-stanów-aplikacji-task-007--propozycje)); testy 8–24 h; MomentForge vs GG ([PERFORMANCE §8](PERFORMANCE.md#8-przyszłe-benchmarki-task-007)) | REQ-PERF-01…05 | 08 |

## 7. Środowiska testowe

Laptop referencyjny: [ENVIRONMENT.md](ENVIRONMENT.md) (AMD Ryzen 5 5600H + RTX 3060 Laptop, Windows 11). Ograniczenia: jedna konfiguracja sprzętowa (brak Intel QSV, brak AMD dGPU, brak Windows 10) — zakres wsparcia w dokumentacji musi to odzwierciedlać (R-12). CI zdalne: nie ustalono (brak zdalnego repo; wymaga zgody właściciela).

## 6e8. Stan implementacji (Task 012, Phase 03-A2/B)

Nowe testy: `crates/player` — 9 testów jednostkowych selektora seeku; `crates/player-ffmpeg/tests/ffprobe_crosscheck.rs` — 2 testy negatywne zawsze (zły/pusty folder bibliotek, nieudane ładowanie nie jest buforowane) i 2 testy `#[ignore]` z powodem (potrzebują lokalnej kompilacji FFmpeg LGPL i mediów syntetycznych: zgodność pól i offsetów FFI z niezależnym `ffprobe`, kontrola ABI/licencji) uruchamiane jawnie `cargo test -p player-ffmpeg -- --include-ignored` (ignorowane = NOT RUN, nie PASS). Scenariusze `mf-playtool`: PLY-03R, PLY-13R-V/A (tylko na wyraźne żądanie), HEVC-01…05, EDIT-PRE-01, narzędzia deweloperskie `skprobe`/`startup`/`leak`. Runner `scripts/run-task012-measurements.ps1` (weryfikuje manifest przed i po, kryteria, media, metadane rzeczywistych klipów, budżety, procesy). Testy wykrywają brak wykonania zamierzonego scenariusza (brak backendu = BLOCKED).

## 6e9. Stan implementacji (Task 013, Phase 04-A)

* **Testy jednostkowe:** `edit-core` 73 (czas, indeks, zakresy, historia, planer zapisu szybkiego, `preview_step`, protokół `savesafe`); `editor` (opisy, weryfikacja, dysk); `player-ffmpeg` (SHA-256 z wektorami NIST, skan/remux w `scan_remux.rs`, `ffprobe_crosscheck.rs` — `#[ignore]`); `library-app` (`parse_time`, `format_time`, `output_names`, `plan_step`). Test `editor/tests/library_index.rs` (EDIT-13) jest `#[ignore]` (wymaga skompilowanego narzędzia i materiału).
* **Scenariusze (materiał syntetyczny w `perf-results/task013/media`, generator `make-task013-media.ps1`):** `run-task013-scenarios.ps1` (EDIT-07…12 przez `mf-edittool`, niezależna weryfikacja `ffprobe` CRC pakietów i dekodowanie obrazów z licznikiem klatek w pikselach), `run-task013-window.ps1` (samotest w prawdziwym oknie: TIME-HEVC-UI, EDIT-01…06, 14, zapis w oknie), `run-task013-measurements.ps1` (oficjalny przebieg na zamrożonych binariach z manifestem; kryteria zapisane przed pomiarem).
* **Mapowanie na identyfikatory zadania:** TIME-01…03 → testy `edit-core::{time,index}` i EDIT-09 (CFR/VFR/B-ramki/niezerowe starty/offsety audio); HEVC-UI-01 → okno z `film_hevc.mp4` i `film_hevc10.mkv`; EDIT-01…06 → testy `edit-core` + kroki samotestu okna; EDIT-07…12 → `run-task013-scenarios.ps1`; EDIT-13 → `library_index.rs`; EDIT-14 → samotest okna (zamknięcie bez zapisu, cykle otwarcia/zamknięcia).
* **Nie zautomatyzowane (jawnie):** klikanie myszą i skróty klawiszowe w oknie (L-84).

## 6e10. Stan implementacji (Task 014, Phase 04-B)

Zasada Task 014: **kryteria zarejestrowane przed pomiarem** (w nagłówku skryptu), niezależna wyrocznia (znaczniki czasu pakietów źródła; numer klatki odczytany z obrazu; audio z sygnału), kontrole negatywne dla każdej kontroli, przebieg bez wykonania scenariusza nie przechodzi, oficjalne przebiegi wyłącznie z zamrożonych binariów (`scripts/freeze-measurement.ps1`). Materiał wyłącznie syntetyczny.

| Scenariusz | Skrypt | Wynik (Task 014) |
|---|---|---|
| ENC-01 wybór enkodera | `run-task014-enc01.ps1` | nvenc użyteczny, sprzęt wykazany; MF użyteczny, sprzęt niewykazany (ADR 0030) |
| EDIT-15…20 zapis dokładny + EDIT-NEG1/NEG2 | `run-task014-exact.ps1 [-Encoder nvenc\|mf]` | 24/24 PASS (nvenc), 24/24 PASS (MF) |
| EDIT-21…24, 26 bezpieczeństwo pliku, awaria, anulowanie | `run-task014-safety.ps1` | 9/9 PASS; **NOT RUN:** rzeczywisty pełny dysk |
| EDIT-14R cykle (H.264, HEVC), zapis dokładny w oknie | `run-task014-window.ps1 -Clip … -Cycles 30` | PASS / PASS (H.264 +17,9 MiB — blisko limitu 20) |
| EDIT-25 duże źródło 4,76 GiB | `make-task014-large.ps1`, `run-task014-large.ps1` | 25a–d PASS, 25e FAIL (błąd kryterium, L-90) |
| GATE-R01 stabilność Q-10 | `run-task014-gate.ps1` | A 5/5, B 2/2 PASS (po 2 powtórzonych przebiegach B z błędem oceny, L-90) |
| FFI-R01 ABI/ładowanie | `check-ffmpeg-native.ps1` (+ `check-ffmpeg-offsets.ps1`) | PASS, WARN ACL folderu DLL |
| PUB-R01 kontrola publikacji | `test-publication.ps1` (101 przypadków, w tym PUB-83…101: audytowany wyjątek P11, D-267; w tym delegowana autoryzacja D-109 i wiązanie dowodu z drzewem, Task 024), `check-publication.ps1` | PASS |
| Zamrożone generacje | `test-freeze.ps1`, `freeze-measurement.ps1 -Action Check` | PASS |
| Testy jednostkowe | `cargo test` | `edit-core` 90, `proc-job` 4 + 7, `editor` 11 + testy ignorowane z prawdziwym FFmpeg (`exact_verify`: odrzucenie obciętego/pustego/zepsutego/innego pliku — EDIT-23b) |

**Nie jest zautomatyzowane (NOT RUN, ocena ręczna):** mysz (przeciąganie granic, klik, kółko), skróty klawiszowe, wygląd; lista kontrolna w raporcie Phase 04-B §P. **Znane wady własnych skryptów oceniających** i ich historia: KNOWN_ISSUES L-90.

## Task 015 — testy i scenariusze eksportu

* `export-core`: 53 testy jednostkowe (jednostki i zaokrąglenia, tabela możliwości, geometria, budżet, kontroler z modelem kodera — w tym zatrzymanie `EncoderFloor`).
* `crates/editor/tests/helper_isolation.rs` (FFI-ISO-01; `#[ignore]` — wymaga lokalnego FFmpeg i korpusu Task 013; uruchamiany `--include-ignored`) i `crates/edit-core/tests/cleanup_scope.rs` (EDIT-25e-R).
* Scenariusze pomiarowe: `scripts/measure-task015-export.ps1 -Group Export|Size|Resources|Isolation -BinDir <zamrożony katalog>`; materiał: `scripts/make-task015-media.ps1` (syntetyczny, poza Git). Każdy plik wynikowy sprawdzany niezależnym `ffprobe`/dekodowaniem.
* Strażnik zasobów: `scripts/test-resource-guard.ps1` (12 przypadków).

## Task 016 — testy i scenariusze

* Testy jednostkowe/integracyjne: `export-core` (65, w tym kolejka 7 i `resolve` 3), `editor::helperguard` (6), `helper_isolation` (zweryfikowane uruchomienie, podmiana/brak wpisu/junction), kontrola `strict_constant_rate` w `editor::exact`.
* Scenariusze oficjalne (zamrożone binaria, niezależny `ffprobe`/`ffmpeg`, dane syntetyczne w `perf-results/task016/media`): Caps, Preset, Formats (+TIME-04), Mix, Size, Safety (+FFI-R02), Resources, UI. Kryteria: PHASE_05_B §3; wyniki: §12.
* UI: UI Automation + kliknięcia we współrzędnych tylko własnego okna (`scripts/ui-automation-lib.ps1`); krok „ponowne otwarcie wyniku” NOT RUN (L-98).

## Task 017-R — regresja liczby obrazów i scenariusze okna
- **EXP-L105-01…06** (`scripts/l105-run-regression.ps1`, oceniający `l105-evaluate.ps1`): materiał syntetyczny z numerowanymi obrazami (Y/Cb kodują numer) i sygnałami dźwiękowymi w pełnych sekundach; wynik DEKODOWANY; przypadki A–N (MKV/HEVC, H.264/MP4, CFR/VFR, konwersje 24/20/15 FPS, zapis dokładny, 209 obrazów) + 3 kontrole negatywne (brak ostatniego obrazu, audio +100 ms, brak środkowego obrazu). Oficjalna generacja `task017r-g4`: 14/14 + 3/3. Odtworzenie L-108: `-Only` z przypadkami L|M|N i starym plikiem binarnym `task017r-g2` (FAIL 208/209).
- **Okno:** `scripts/measure-task017-editor-ui.ps1` (pełny scenariusz, kolejka, anulowanie, komunikat źródła HEVC; ślad żądań przez `MF_EXPORT_TRACE_DIR`), `scripts/measure-task017r-reopen.ps1` (otwarcie i odtworzenie wyniku), `scripts/l105-compare-ui-cli.ps1` (żądanie okna ↔ CLI). Nigdy nie uruchamiać na nagraniach prywatnych; tylko okno własne i dane syntetyczne.
- **Bramki:** `quality quick` PASS po poprawie Q-19; `test-gates` 87/87 PASS; Strict bieżącego drzewa (Task 017-R): PASS; wyniki: LIBRARY_EDITOR_UX §11.5–§11.6.

## Task 017-S — integralność pliku wynikowego (OUT-*), nawigacja (NAV-01), EXP-UI-R4
Kryteria zarejestrowane przed pomiarami: [LIBRARY_EDITOR_UX §12.1](phases/LIBRARY_EDITOR_UX.md); wyniki §12.2. Skrypty (zamrożone w generacji `task017s-g5`): `scripts/task017s-verify-controls.ps1` (10 kontroli walidatora produkcyjnego `mf-edittool export-verify`: dobry plik, historyczny 278/277, obcięty, krótszy, bez audio, audio +300 ms, nie-medium, limit rozmiaru, anulowanie), `task017s-fast-diag.ps1` (pakiety = obrazy zdekodowane w zapisie szybkim na korpusie), `task017s-mp4-variants.ps1` (warianty muxera L-108), `measure-task017s-ui.ps1` (EXP-UI-R4 + NAV-01 w jednej sesji okna, UIA własnego okna), `measure-task017s-resources.ps1` i `measure-task017s-decode-memory.ps1` (OUT-RES-01), regresja EXP-L105 (`l105-run-regression.ps1 -Only …`). Testy jednostkowe: `exact::tests::the_decode_check_counts_pictures_without_changing_them`, `savesafe` (anulowanie w walidacji = `Cancelled`). Zasada: krok scenariusza, który zawiódł, pozostaje FAIL; ponowny przebieg obejmuje cały scenariusz w nowej generacji.

## Task 017-T — miniatury i przebiegi fali osi czasu (EDT-THUMB-01/02, EDT-WAVE-01/02, UX-UI-R-T, UX-RES-01/02/03)
Kryteria zarejestrowane przed pomiarami: [LIBRARY_EDITOR_UX §13.3–13.5](phases/LIBRARY_EDITOR_UX.md); wyniki §13.6. Skrypty (zamrożone w `task017t-g3`/`g4`): `scripts/task017t-thumbs-checks.ps1` (kafelki widoczne, zoom+przewijanie z małym cache, anulowanie, pierwszeństwo odtwarzacza, zamknięcie), `scripts/task017t-wave-checks.ps1` (wzorzec zbudowany ze znanych parametrów: cisza, późna ścieżka, impulsy; zasoby), `scripts/measure-task017t-ui.ps1` (prawdziwe okno: miniatury i fale widoczne na zrzucie, kółko myszy, odtwarzanie, pamięć w trzech cyklach). Polecenia bez okna: `mf-edittool thumbs|waves --scenario …`. Materiał syntetyczny: `tl_color300.mp4` (kolor zakodowany czasem, GOP 1 s), `tl_waves300.mp4` (3 ścieżki). Testy jednostkowe: `cargo test -p editor --lib timeline_thumbs timeline_wave` (11).

## Task 017-U — odzyskiwanie edycji (EDT-PROJECT-01), watcher (LIB-WATCH-01), UX-FINAL-01, diagnostyka, ewaluator C9

Wszystko na materiale syntetycznym, w izolowanych bazach, własnych procesach i własnym oknie; oficjalne przebiegi na zamrożonych generacjach (`task017u-g2`, `g4`, `g5`, `g6`; `freeze-measurement.ps1`). Wyniki: [LIBRARY_EDITOR_UX §14](phases/LIBRARY_EDITOR_UX.md).
- **EDT-PROJECT-01:** `scripts/task017u-recovery-checks.ps1` (okno z `--recovery-selftest make|check|discard`; R1–R7 + R6b; własny proces kończony przez `abort()`; oryginał haszowany niezależnie). **Ograniczenie metody (L-131):** samokontrola buduje odwołanie do klipu z tożsamości w bazie, a nie ścieżką kliknięcia w oknie — dlatego uzupełnia ją UX-FINAL-01.
- **LIB-WATCH-01:** test `crates/library-app/src/watch_e2e.rs` (`#[ignore]`; uruchamiać pod strażnikiem z `MF_TEST_MEDIA=<syntetyczny film MP4>`: `cargo test -p library-app -- --ignored lib_watch_01 --nocapture --test-threads=1`; dowód funkcji, nie pomiar przypisywalny) oraz `scripts/task017u-watch-window.ps1` (prawdziwe okno: nowy klip bez skanowania, przełącznik, zapis etapowy, koszt jałowy).
- **UX-FINAL-01:** `scripts/task017u-ux-final.ps1 -BinDir <zamrożony katalog> -Clip <syntetyczny film> -Out <nowy plik>` (17 kroków, mysz i drzewo dostępności własnego okna; wynik nigdy nie nadpisywany).
- **Odczyty i cykle:** `scripts/task017u-io-attrib.ps1` (szereg czasowy odczytów procesu: bezczynność → wybór klipu → otwarcie edytora), `scripts/task017u-cycles.ps1` (N cykli otwarcia/zamknięcia; diagnostyka, poza manifestem `g6`), `scripts/measure-task017t-ui.ps1` (UX-RES-01/02/03).
- **Ewaluator C9 (L-124):** `scripts/task017u-c9-evaluator.ps1 -BinDir … -ArgsFile … -OutDir <nowy> [-SelfTestOnly]`: najpierw 10 kontroli własnych (3 pozytywne, 7 negatywnych), potem rzeczywiste anulowania.
- **Strażnik zasobów:** `scripts/test-resource-guard.ps1` — przypadki izolowane od środowiska strażnika nadrzędnego (12/12 bezpośrednio i zagnieżdżony).
- **Testy jednostkowe nowych modułów:** `cargo test -p edit-core project`, `cargo test -p library -- projects:: watch::`, `cargo test -p library --test identity_safety` (w tym regresja tożsamości w wierszu), `cargo test -p library-app -- autosave:: fswatch::`, `cargo test -p editor --lib exact::` (`SharedTools`).

## Task 017-V — watcher (WATCH-R00…R06, diagnostyka OS), regresje końcowe

Materiał syntetyczny, izolowane bazy, własne procesy; wyniki: [LIBRARY_EDITOR_UX §15](phases/LIBRARY_EDITOR_UX.md).
- **Diagnostyka OS i uzbrojenie:** testy w `crates/library-app/src/fswatch.rs` (`cargo test -p library-app fswatch`; 7 testów: D1/D2/D3, kolejka pełna → `Lost`, zatrzymanie z oczekującym wywołaniem — 200 cykli, liczba uchwytów mierzona od 057J w jednym osobnym procesie z tylko tym testem, przyrost < 100, każde zatrzymanie < 2 s — L-133, L-380; zapis przebiegu: `perf-results/task056/it/fswatch-stop-*/report.txt`, parser, rzeczywisty katalog bez opóźnień naprawiających test).
- **WATCH-R00…R06 + LIB-WATCH-01:** `cargo test -p library-app -- --ignored watch_r lib_watch_01` ze zmienną `MF_TEST_MEDIA` (syntetyczny klip; opcjonalnie `MF_WATCHR_ONLY`); kryterium: końcowy indeks równy niezależnemu spisowi katalogu, bez ręcznego skanu; R00 to kontrola negatywna komparatora.
- **SharedTools:** test z prawdziwym zestawem FFmpeg (`#[ignore]`, `cargo test -p editor -- --ignored shared_tools_still_refuse`).
- **Regresje końcowe:** `scripts/task017u-recovery-checks.ps1` (EDT-PROJECT-01), `scripts/task017u-ux-final.ps1` (UX-FINAL-01), `scripts/task017u-watch-window.ps1`, `scripts/task017u-c9-evaluator.ps1`, `scripts/run-task014-safety.ps1`; diagnostyka pamięci: `scripts/task017v-mem-diag.ps1`. Oficjalne przebiegi wyłącznie z zamrożonej generacji (`freeze-measurement.ps1`; Task 017-V: `g1` przerwana, `g2` pamięć, `g3` regresje).
- **`test-gates.ps1`:** 87 przypadków; bieżące drzewo 87/87 PASS (przebieg 1: 86/87 FAIL zachowany, L-133).

## Skrypty pomiarowe Task 019 (diagnostyka i weryfikacja w oknie rzeczywistym; nie są bramkami)
`task019-mem-export.ps1` (szczyt pamięci drzewa procesów eksportu, próbkowanie co 150 ms, wszyscy potomkowie), `task019-mem-ablation.ps1` (ablacja pojedynczego procesu ffmpeg), `task019-encode-profiles.ps1` (rozmiar/PSNR/SSIM profili kodowania; kryteria w nagłówku), `task019-open-seek.ps1` (otwarcie/pierwsza klatka/seek na R01–R05), `task019-real-ux-l136-l137.ps1` (L-136/L-137 w oknie rzeczywistym, kryteria C1–C8 w nagłówku). Wszystkie rejestrują kryteria przed uruchomieniem, nie nadpisują wyników, usuwają wyłącznie własne foldery po sprawdzeniu ścieżki.


## Task 025 — Game Discovery (`crates/game-discovery`)

* **Testy jednostkowe (lib):** `paths`, `json`, `rules` (kolejność nie wpływa na wynik, `block` absolutny, plik uszkodzony = błąd, BOM, zapis atomowy), `builtin` (tabele, Minecraft wymaga klasy i tytułu), `installed` (Steam/Epic nad atrapą systemu plików: wiele bibliotek, wpisy przestarzałe, narzędzia, `installdir` poza `common`), `tracker` na scenariuszowym `World` (start po stabilizacji, ponowne użycie PID, niekompletna migawka — także trwała, histereza fokusu, przypięcie i restart, blokada, zmiana reguł, limit sesji, tożsamość częściowa, zminimalizowana gra, zablokowany/ręczny element grupy, propagacja `block`, zmiana `via` bez zdarzenia), `win` (migawka własnego procesu: pełna tożsamość i ścieżka).
* **Testy kontraktowe klasyfikatora (`tests/classify.rs`, migawki syntetyczne, 18):** launcher ≠ gra ≠ proces pomocniczy, brak fałszywych trafień (pełnoekranowy odtwarzacz, przeglądarka F11, składniki systemu), reguły okna (zasłonięte/narzędziowe/właścicielskie/małe/zminimalizowane z prawdziwym prostokątem), reguła bez okna, reguła katalogu nie awansuje helperów, podścieżki silnika, `Debug` bez tytułów, BOM.
* **Testy na prawdziwym systemie Windows (`tests/e2e_windows.rs`, 5):** okno testowe `mf-fakewin` (bez aktywacji, `WS_EX_NOACTIVATE`, samo się kończy ≤ 120 s) pod nazwą `javaw.exe`/`mygame.exe`: Minecraft Java rozpoznany z prawdziwego okna, a inny program Javy nie; cykl życia Started/Ended; dwie jednoczesne gry i restart z nową tożsamością; trwałość reguł + `block`; brak wycieku uchwytów po 300 migawkach. **Dowód: system rzeczywisty, ale syntetyczne okno — nie prawdziwa gra** (L-185, L-186).
* **Test mutacyjny (lokalny, `perf-results/task025/mutation-test.ps1`, nie bramka):** 20 celowych uszkodzeń kodu produkcyjnego na kopii crate'a; wszystkie 20 wykryte przez co najmniej jeden test (pierwsza wersja skryptu testowała katalog repozytorium zamiast kopii i dawała fałszywe „SURVIVED” — poprawione, wynik z drugiego uruchomienia).
* **Pomiary kosztu (nie testy):** `scripts/measure-task025-discovery.ps1` (generacja `disc-r1`, zamrożone binaria) — wyniki: [PERFORMANCE.md](PERFORMANCE.md).

## Task 026 — fundament silnika nagrywania (`crates/recording-core`)

* **Jednostkowe (66 po weryfikacji końcowej; dodane: rozpoznanie pełnego woluminu, limitowany plik audio, sprzątanie tylko własnych plików, filtr obrazów po utracie, walidacja haka testowego):** czas klatek (brak dryfu przez dobę), kolejka (pojemność, polityki, zamknięcie, 4 wątki), automat sesji (tabela stan × zdarzenie, spóźniony powrót, inne źródło nigdy nie jest przyjmowane), księga segmentów i manifest (przypinanie, wypieranie, ścisły parser, nazwy urządzeń Windows, skrajne `id`), skan odzyskiwania tylko do odczytu, polityki miejsca i rozmiaru, źródła syntetyczne (indeks klatki, kliknięcia), argumenty kodera.
* **Integracyjne (23 po weryfikacji końcowej, `tests/synthetic_recording.rs`; dodane: pełny wolumin (symulacja), helper „bez miejsca”, nieudana finalizacja z odzyskaniem, obrazy w kolejce po utracie źródła, straty ogona po awarii):** każdy scenariusz kończy się **niezależnym ponownym zdekodowaniem** pliku (indeksy klatek, odstępy PTS, kliknięcia audio, tolerancja A/V 12 ms) — czyste nagranie (kodek programowy i NVENC), luki źródła, 6 ścieżek, czas rzeczywisty, utrata i powrót źródła, brak powrotu, spóźniony powrót ×3, inne okno, awaria i twarde zabicie procesu z odzyskaniem, śmierć helpera, zawieszony helper (atrapa `mf-fake-encoder`), niebezpieczne konfiguracje, ochrona istniejących plików, brak ścieżki przy odzyskiwaniu. Brak zestawu `tools/ffmpeg-lgpl` = wynik `NOT RUN` wypisany w teście; brak NVIDIA = test sprzętowy `NOT RUN`.
* **Mutacje lokalne:** `perf-results/task026/mutation-test.ps1` (kopia crate'a, 26 mutacji, 24 wykryte) oraz `mutation-test-r2.ps1` (8 mutacji kodu dodanego po przeglądzie, 8 wykrytych); nie bramka; zob. raport §8, §14.4, L-195. **Pomiary:** `scripts/measure-task026-recording.ps1` ([PERFORMANCE.md](PERFORMANCE.md)). Polecenia: `cargo test -p recording-core -- --test-threads=1`; CLI: `mf-rec-synth record|verify|recover`.

## Task 027 — przechwytywanie okna testowego (`crates/capture-win`, granica `FrameFeed`)

* **Jednostkowe/integracyjne:** `recording-core` 72 jednostkowe + 29 integracyjnych (`live_feed`: źródło testowe ze skryptem zdarzeń; nowy test utraty podczas otwierania kodera); `capture-win`: 5 jednostkowych (`identity`), 6 testów `tests/identity_windows.rs` na **prawdziwych oknach** własnego fixture'a (okno przyjęte; obca klasa, obcy tytuł, cudzy znacznik, okno znikające po sprawdzeniu odrzucone), 4 testy reguły statycznej `tests/source_rule.rs` (skan wszystkich plików `src/` poza oknem testowym).
* **Pomiary:** `scripts/measure-task027-capture.ps1` (kryteria REC-WGC-01…06 w nagłówku, zarejestrowane przed przebiegiem oficjalnym); zamrożona generacja `cap-g1`; wynik oficjalny 78 PASS / 0 FAIL / 6 N/A ([PERFORMANCE](PERFORMANCE.md)). Mutacje lokalne (nie bramka): `perf-results/task027/mutation-*.ps1`, szczegóły w raporcie §5.

## Task 029 — przechwytywanie dźwięku własnych procesów (`crates/audio-capture-win`)

- Testy jednostkowe: `recording-core::audio` (umieszczanie, dryf, pakiety ciche, błędy czasu, nałożenia, przycięcie, wątek ścieżek: długość docelowa, utrata źródła, przed-rozbieg bez początku osi, pełny dysk), `audio-capture-win` (drzewo procesu, odmowy tożsamości, ograniczona kolejka, przekazanie po kontroli tożsamości i odrzucenie niepokrytych pakietów, mapowanie QPC, analiza).
- Statyczna reguła źródeł: `crates/audio-capture-win/tests/source_rule.rs` (jedna aktywacja, wyłącznie process loopback INCLUDE; zakazane API mikrofonu, urządzeń, głośności, EXCLUDE).
- Scenariusze rzeczywiste (wyłącznie własne procesy testowe, autoryzacja Task 029 §3): `target/release/mf-audio-drive.exe <scenariusz> --ffmpeg … --ffprobe … --out <nowy katalog> [--seconds N ≤ 280]`; pomiar oficjalny: `scripts/measure-task029-audio.ps1 -BinDir <zamrożony> -Generation aud-gN -Out <plik> -Part 1|2` przez `budget-ledger.ps1`. Kryteria — nagłówek `mf-audio-drive.rs` i skryptu.

## Task 028 — wydajność przechwytywania i rozliczenie obrazów

* **Jednostkowe (`recording-core::pipeline`):** obraz nigdy nie jest użyty przed wyprodukowaniem; dwa różne obrazy jednego slotu zachowane w kolejności; identyczna dostawa scalona; przerzedzenie liczone, kolejka ograniczona; obraz bez stempla; późne powtórzenie ostatnio wybranego obrazu; skrót `fingerprint` (kolejne numery 0…2999 nie dzielą skrótu); `grid_offset_ns` (ujemne/dodatnie/dokładne/skrajne); faza → siatka; `boundary_phase_ns`.
* **Integracyjne (`synthetic_recording`, `live_feed::StampedFeed`):** źródło o częstotliwości wyjścia z opóźnieniami 0…22 ms i duplikatami (brakujące ≤ przerzedzone ≤ brakujące + 2, tożsamość rozliczenia), źródło szybsze od wyjścia (przerzedzenie liczone), zatrzymanie podczas uzbrajania/wyrównania (0/40/120/400/900 ms), przyczyna zakończenia pomocnika. `capture-win/tests/source_rule.rs`: pełna kontrola tożsamości poprzedza każdą drogę do obrazu.
* **Mutacje lokalne:** 6 mutantów (M1–M6) logiki fazy/wyboru, wszystkie wykryte; plik przywrócony bajt w bajt.
* **Bramki skryptowe:** `test-gates.ps1` N83–N87 (weryfikacja manifestu z HEAD będącym przodkiem; negatywne: zmieniony skrót, HEAD spoza historii, nieznany commit, wyłączony przełącznik).
* **Pomiary:** `scripts/measure-task028-capture.ps1` (kryteria w nagłówku, zarejestrowane przed przebiegiem oficjalnym; `-Part 1|2`); wynik oficjalny `cap-g3`: 136 PASS/3 FAIL oraz 29 PASS/4 FAIL (raport §7).
* **Runda 2 (2026-12-09):** testy jednostkowe `capture-win::trace_report` (`encoder_input_report`: postój w trakcie vs start, przypisanie usunięć do postoju z oknem nadrabiania 1,5 s, opóźnienie slotu względem siatki, pusty ślad); test integracyjny `a_backlog_of_stale_pictures_at_the_start_is_counted_warm_up_and_never_recorded` (`synthetic_recording::live_feed::BacklogFeed`); `source_rule.rs` bez osłabień (nowe pliki w drzewie kontroli). Pomiary: `scripts/measure-task028-capture.ps1` w trzech częściach (`-Part 1|2|3`, tryby próbkowania `off`/`light`/`full`, scenariusze CAP-28-H z `mf-slowpipe`); wynik oficjalny `cap-g4`: 133 + 63 + 32 PASS, 3 FAIL (para 720p60 GDI), 0 BLOCKED; narzędzia diagnostyczne `diag-task028-*.ps1`, `analyze-task028-trace.ps1` (nie są bramkami).
* **Runda 4 (2026-12-09, L-225, L-223):** test porównania dokładnego `the_exact_comparison_tells_every_kind_of_difference_apart` (niezależna referencja bajt po bajcie, obraz 1080p, liczniki `DedupStats`); testy rozgrzewki w `synthetic_recording.rs` (okno statyczne, zmiana podczas uzbrajania i potem bezruch, zmiana niewidoczna dla skrótu, zmiana podczas uzbrajania i późniejsza, źródło w tempie wyjścia, zaległość i bezruch, długa zaległość, koniec źródła przy trzymanym obrazie); mutacje: brak przeniesienia, brak porównania ze slotem 0, ignorowanie gotowości slotu 1 — wykryte. Oficjalnie: `cap-g6` ([raport rundy 4](phases/CAPTURE_FINAL_FIXES_R4.md)).
* **Runda 3 (2026-12-09, L-220):** testy jednostkowe `pipeline::tests` (zmiana poza siatką skrótu, mały obiekt, licznik, kolizja, identyczne dostawy, rozmiar, ponowne użycie bufora, postój, przesłanka skrótu dla 1080p/720p/360p, `same_bytes`), `synthetic::tests` (wzorzec lokalny), 2 testy integracyjne `synthetic_recording` (zdekodowany plik, `video_facts_local`); mutacja (porównanie = długość) łamie 4 + 2 testy. Pomiary: `cap-g5` w czterech częściach (`-Part 1|2|3|4`; CAP-28-I; sześć par GDI): 133 + 108 + 32 + 42 PASS, 0 FAIL; narzędzia rozwojowe `diag-task028-cost.ps1`, `diag-task028-l221.ps1`.
* **Deterministic Test Hardening (2026-12-10, L-225/L-226, D-191/D-192):** `synthetic_recording.rs` — koniec aktywnego nagrywania liczony od sygnału gotowości (`TestFeed::scripted_from_readiness`, plik `.part`), `assert_early_end`, testy: koniec przed gotowością kodera i wolny start (dubler `mf-fake-encoder`, znacznik `helper-slowstart`, 1,2 s), koniec podczas uzbrajania; `StampedFeed` rysuje obraz raz (powtórzenia = kopie), `FeedClock` (gotowość, koniec, przestoje wątku > 16,7 ms, koszt rysowania — tylko diagnostyka). `pipeline::tests` — powtórka harmonogramu na wirtualnym zegarze (`replay_live`): dokładność dla wielu momentów gotowości, kolizje skrótu, większy jitter, stempel na granicy, przestoje (≤ ceil(g/slot)), odtworzenie wzorca 7/7/7. Mutacje 10/10 (`perf-results/task028/l226/mutate-l226.ps1`, kopia drzewa). Diagnostyka obciążeniowa: N równoległych instancji binarium testów (`perf-results/task028/l226/load-check.ps1`).

## Task 031 — wygładzanie zdarzeń umieszczenia (L-240) i czas bramek (L-241)

- **`recording-core` (`smoothing_tests`, 13 testów):** brak zdarzenia = bit w bit (także z korekcją; bezwarunkowo); luki i nakładania 97/150/480/2400 ramek (zmienione tylko rampy, liczniki identyczne, ciągłość, kontrola twardego cięcia); prostokąt pełnoskalowy w przeciwfazie i impuls (brak wzmocnienia, wyłącznie w oknie przenikania); wiele zdarzeń; cisza oznaczona przez źródło; ramki już zapisane (rampa skrócona); utrata z oczekującymi pakietami, utrata przed początkiem osi czasu, utrata odczytana przy opróżnianiu; naturalny koniec źródła; ograniczenia dziennika i rampy. Mutacje S1–S10: `perf-results/task031/diag/smoothing-mutations.txt` (lokalnie).
- **`audio-capture-win/tests/placement_spectrum.rs`:** reprodukcja L-240 (twarde cięcia muszą być widoczne powyżej −60 dB) i kryterium na poziomie próbek dla wygładzania domyślnego (role A i B, wszystkie rozmiary `STEPS`, 4 fazy, ±2500 ppm, ≤ −60 dB). Przeglądy diagnostyczne (`#[ignore]`) są uruchamiane jawnie: długość rampy, rozmiary zdarzeń, źródło symulowane bez kodeka i z kodekiem (`MF_DIAG_FFMPEG`, `MF_DIAG_DIR`).
- **Sterownik (`mf-audio-drive`):** `sim-place-smooth`, `sim-place-hard` (pierwsze formy) oraz `sim-place-smooth-kind`, `sim-place-hard-kind` (nowe scenariusze); kryteria są w nagłówku sterownika i w `scripts/measure-task031-audio.ps1`.
- **Bramki:** `test-gates.ps1` GT-1…GT-9 (moduł czasu `gate-timing.ps1`; mutacje M1–M8), `test-resource-guard.ps1` G9.
