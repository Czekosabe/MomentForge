# Phase 01 — Capture PoC Final Acceptance & Process Isolation (Task 005)

**Status: wykonane, oczekuje na przegląd koordynatora; bez commita. Wynik: izolacja procesowa, A07R2, A11R2, A03F, cykl życia i manifest spełnione; FAIL zachowane: A04R2 i H10@1000 ms ×3; NOT RUN: A10F.** Task 005 domyka obecny etap Phase 01 (P01-0R, P01-A, P01-AR) bez dodawania funkcji produktu: izolacja procesowa przechwytywania (D-022, [ADR 0008](../adr/0008-capture-process-isolation.md)), nowe kryteria A04R2/A07R2/A11R2 zapisane **przed** pomiarami, identyfikowalność pomiarów (manifest) i rewalidacja H01–H10 oraz pomiarów capture na zamrożonym buildzie. Raporty [P01-0R](PHASE_01_P01_0R_HARNESS_HARDENING.md) i [P01-AR](PHASE_01_P01_AR_CAPTURE_RELIABILITY.md) mają dopiski z odwołaniem do tego dokumentu. Historyczne FAIL (A04R, A07R `same-item`, A11R) pozostają bez zmian.

## A. Stan początkowy i zgody

Stan zweryfikowany lokalnie (2026-12-01, początek zadania): gałąź `main`; 3 commity lokalne (`4c61ca5`, `af45b21`, `9bc7493`); czyste drzewo robocze; brak zdalnego repozytorium; rustc 1.100.1; logo `DCB6871F…` bez zmian; brak procesów `mf-*`. Dowody początkowe zabezpieczone: `perf-results/task005/baseline-manifest.json` (SHA-256 90 plików śledzonych, liczba i rozmiar plików pomiarowych) — pomiary historyczne (`perf-results/p010`, `p01a`, `p01ar`, `task004`) **nie są modyfikowane**. Początkowa bramka `quality.ps1 -Mode full -Strict`: exit 0, 16 PASS, 119 testów (`perf-results/task005/quality-initial.log`).

Zgody właściciela udzielone w dialogu na początku zadania (2026-12-01): (1) ponowne przechwytywanie **wyłącznie własnych** syntetycznych okien testowych przez WGC; (2) maks. 90 min aktywnych pomiarów (do 45 min rewalidacji harnessu + do 45 min rewalidacji capture; pojedynczy scenariusz ≤ 20 min); (3) uruchamianie własnych kontrolowanych procesów pomocniczych oraz testów ich zakończenia i awarii. W trakcie zadania: (4) **jednorazowe powtórzenie A12** (monitor `\\.\DISPLAY1`, własne okno testowe) — odpowiedź właściciela na pytanie o utraconą ważność A12. **Brak zgody** na: commit (w Task 005 zabroniony), push, gry, GG, mikrofon/audio, aktualizacje, publikację, enkodery.

## B. Korekty procesu jakości

- **Status `9bc7493`:** commit z Task 004 powstał mimo niezaliczonych obowiązkowych kryteriów; zgoda dotyczyła commita po zaliczeniu bramek. Jest **lokalnym checkpointem nieukończonej pracy, nie zweryfikowanym baseline'em**. Nie wykonano `reset`, `revert`, `commit --amend` ani innej zmiany historii. Reguła „commit = zgoda **i** spełnione warunki zgody” zapisana w [CLAUDE.md](../../CLAUDE.md), [AGENTS.md §4](../../AGENTS.md), [QUALITY_GATES §6](../QUALITY_GATES.md#6-task-005--manifest-pomiarowy-i-zasada-commita), [D-026](../DECISIONS.md).
- **Bezpieczeństwo PowerShell** (po incydencie `Rd` = `Remove-Item`): konkretne reguły w [AGENTS.md §4a](../../AGENTS.md) (nazwy z przedrostkiem projektu, `Get-Command`, brak aliasów, `-LiteralPath`, usuwanie wyłącznie w katalogu zadania po sprawdzeniu ścieżki, kopia ≠ zgoda). Zastosowanie: wszystkie nowe skrypty używają funkcji `Verb-Mf…`; `scripts/test-gates.ps1` ma `Assert-GateScratch` przed każdym usunięciem; w tym zadaniu **nie usunięto** żadnego pliku poza własnym katalogiem tymczasowym.
- **Identyfikowalność pomiarów:** [AGENTS.md §4b](../../AGENTS.md), `scripts/measure-manifest.ps1` (Create/Verify), kontrola Q-18, testy negatywne N39–N52 (część J).

## C. Architektura workera i supervisora

Pełny opis i uzasadnienie: [ADR 0008](../adr/0008-capture-process-isolation.md). Skrót: **Supervisor** (`mf-supervisor`; `capture_poc::supervisor`) weryfikuje autoryzowane źródło (proces, HWND, PID, wymagana generacja) tuż przed startem, uruchamia **jednego** workera w Job Object `KILL_ON_JOB_CLOSE` (start wstrzymany → przypisanie → wznowienie), monitoruje heartbeat i postęp pętli, żąda `STOP`, po czasie łaski (3 s) kończy wyłącznie job workera, potwierdza wyjście procesu i pusty job, zachowuje powód, nie restartuje. **Capture Worker** (`mf-worker`) utrzymuje kotwicę MTA, tworzy D3D11/WinRT, **jeden** `GraphicsCaptureItem` na zweryfikowane źródło, WGC, Frame Scheduler z pulą tekstur (≤ 4), wykrywa utratę źródła (co 50 ms), zwalnia własne zasoby i kończy się; odmawia startu bez znanej generacji; po utracie źródła nie przechwytuje innego okna. IPC: tekstowe linie ≤ 512 B przez stdin/stdout (`STOP`; `HELLO`, `HB`, `ERROR`, `ENDED`), **bez klatek wideo**. Ograniczenia PoC spełnione: jeden aktywny worker (guard procesowy + test), brak automatycznych restartów, brak RPC/sieci/usług, brak uprawnień administratora.

## D. Testy cyklu życia procesów — mapowanie na wymagane przypadki

| Wymagany test | Dowód deterministyczny (bez GPU, `cargo test`) | Dowód rzeczywisty (WGC, `scripts/run-task005.ps1`) |
|---|---|---|
| Normalne zakończenie | `supervisor_fake::normal_end` | A09F `plain-3s-normal-end`, A03F, A04R2 |
| Anulowanie | `cancel_is_controlled_and_fast` | A09F `cancel-after-4s-frames-flowing`, `cancel-after-0.5s` |
| Timeout | `timeout_is_a_controlled_stop_with_its_own_reason` | A09F `supervisor-timeout-3s` |
| Awaria własnego workera | `worker_crash_is_reported_with_its_exit_code` | A09F `worker-crash-at-3s` |
| Awaria supervisora | — (wymaga procesu nadrzędnego) | A09F `supervisor-crash-with-job`, `…-without-job-worker-ends-itself` |
| Zmiana źródła | — | A06F (d), A07R2-B (2 × 20 zmian) |
| Zamknięcie źródła | `lost_source_ends_the_session_and_is_not_restarted` | A06F (a)–(c) |
| Błąd inicjalizacji | `initialisation_error_is_reported` | A13F (`--inject device`, `session-start`, nieznany `--fault`, niezapisywalny raport) |
| Zakończenie w trakcie odbierania klatki | `abrupt_kill_without_asking_is_reported_as_a_test_kill`, `descendants_of_the_worker_die_with_its_job…` | A09F `abrupt-kill-while-receiving-frames` + `next-session-after-kill-works`, cancel w trakcie klatek |
| Brak odpowiedzi workera | `hung_worker_is_stopped_then_terminated_after_the_grace_period`, `worker_that_ignores_stop_…` | A09F `hung-worker-terminated-after-grace` |

Każdy przypadek ma własne limity czasu i sprzątanie (job; skrypt kończy tylko procesy `mf-*` należące do PoC). Awarie nie są symulowane przez destabilizację Windows ani reset sterownika GPU: `abort()` własnego procesu, nieskończona pętla z ignorowaniem `STOP`, `TerminateJobObject` własnego jobu.

## Kryteria zapisane PRZED pomiarami (niezmieniane po wynikach)

- **A04R2** — reguły w nagłówku `poc/capture-poc/src/phases.rs` i `scripts/run-task005.ps1`: fazy z logu źródła (nie z nominalnych czasów), przypisanie slotu do fazy po jego **początku**, okno przejściowe 1 s (raportowane, nieoceniane), statyczne `id == S` we wszystkich ocenianych slotach, monotoniczne id i ≥ 98% slotów `New` w fazach animowanych, 0 pominiętych slotów, dokładna liczba slotów na fazę, PTS dokładne i rosnące, powrót do animacji, każdy licznik ≤ liczebność własnej populacji.
- **A07R2** — stałe w `poc/capture-poc/src/criteria.rs` (test pilnuje wartości): rozgrzewka 5 cykli, baseline po niej, odchylenie ≤ baseline + 4, po 2 s stabilizacji ≤ baseline + 2, ≤ 2 „nowe maksima”, ALPC: Theil–Sen ≤ 0,01/cykl i końcowa liczba ≤ baseline. **Korekta przed pomiarem:** pierwszy projekt oceniał trend uchwytów estymatorem Theil–Sena; własny test jednostkowy wykazał, że pojedynczy skok +2 w środku serii daje niezerowe nachylenie (0,055), więc estymator nie odróżnia skoku od trendu — kryterium zmieniono na „nowe maksima” **przed jakimkolwiek pomiarem A07R2** (Theil–Sen i nachylenie MNK pozostają raportowane; L-27).
- **A11R2** — nagłówek `scripts/run-task005.ps1`: interwał 1000 ms, GPU co 5000 ms, wątki wyłączone; 3 × 180 s; p95 całkowitego kosztu ticku (z odczytem GPU) < 5 ms, CPU harnessu < 1% jednego procesora logicznego, p95 |błąd interwału| < 20 ms, poprawne dane GPU (PID, LUID, odstępy 5000 ± 200 ms, jeden znacznik czasu na odczyt), 0 spóźnionych ticków, brak narastania kosztu (druga połowa p95 ≤ 1,5 × pierwsza + 0,5 ms).

## E. Wyniki A07R2-A i A07R2-B (uchwyty i porty ALPC)

**A07R2-A** — ten sam aktywny element/źródło, `mf-capture lifecycle --scenario reuse-r2 --cycles 45 --cycle-s 1.0` (5 cykli rozgrzewki + 40 ocenianych), **dwa niezależne przebiegi**, oba **PASS** (`perf-results/task005/a07r2a-*/run{1,2}.json`):

| Przebieg | uchwyty: baseline (po cyklu 5) → max po rozgrzewce → po 2 s stabilizacji | ALPC: baseline → koniec | spis typów (po rozgrzewce → koniec) | nowe maksima |
|---|---|---|---|---|
| 1 | 194 → 195 → **195** (+1) | 10 → **9** | `ALPC Port −1`, `Event +1`, `Thread +1` | 1 (limit 2) |
| 2 | 194 → 196 → **196** (+2) | 10 → **10** | `Event +1`, `Thread +1` | 1 (limit 2) |

Seria uchwytów jest płaska (194) do cyklu 25, potem **jednorazowy skok** (+1 / +2: `Event` i wątek puli systemowej — ten sam wzorzec co w Task 004, L-23) i znów płaska do końca; porty ALPC **nie rosną** (10, w przebiegu 1 spadek do 9). Nachylenie MNK 0,0375 i 0,0750/cykl oraz Theil–Sen 0,027 / 0,055 są **tylko raportowane** (L-27: skok w środku serii wygląda jak trend); osądzają je: odchylenie ≤ +4 (1 / 2), końcowy ≤ +2 (+1 / +2), ≤ 2 nowe maksima (1 / 1), ALPC (końcowy ≤ baseline), brak żywych klatek i dzierżaw tekstur po zamknięciu sesji (0 / 0). Dla porównania zarejestrowany FAIL A07R `same-item` (Task 004: nachylenie 0,103 > 0,1 przy takim samym skoku) **pozostaje** w historii.

**A07R2-B** — zmiana autoryzowanego syntetycznego źródła z izolacją procesową, `mf-supervisor switch --cycles 20 --cycle-s 1.5`, **dwa niezależne przebiegi**, oba **PASS**; każda zmiana = nowe okno (nowy HWND, nowa generacja), zakończony poprzedni worker, nowy worker:

| Wielkość (proces **supervisora**) | przebieg 1 | przebieg 2 |
|---|---|---|
| uchwyty po każdej zmianie (20 pomiarów) | **118** stałe | **118** stałe |
| baseline (po cyklu 5) → koniec po 2 s | 118 → 118 (+0) | 118 → 118 (+0) |
| porty `ALPC Port` | **1** stały (baseline 1, koniec 1) | **1** stały |
| uchwyty typu `Job` / `Process` / `File` (potoki) | 0 / 1 / 16 stałe | 0 / 1 / 16 stałe |
| workery uruchomione / zakończone normalnie z potwierdzonym wyjściem | 20 / 20 | 20 / 20 |
| procesy w jobie po zakończeniu, żywe klatki, dzierżawy tekstur | 0 / 0 / 0 | 0 / 0 / 0 |
| pozostałe `mf-worker`/`mf-source` po przebiegu | 0 | 0 |
| autoryzacja: żądanie z błędną generacją | odmowa **bez uruchomienia workera** | odmowa bez uruchomienia workera |
| rozłączne generacje okien | 20 / 20 | 20 / 20 |

Wniosek: przy modelu Supervisor + Worker proces długotrwały (supervisor) nie akumuluje ani uchwytów, ani portów ALPC przy zmianie źródeł; w tym samym zadaniu odniesieniem historycznym jest `new-item-direct` z Task 004 (+2,10 uchwytu i +~2 porty ALPC na cykl w jednym procesie). **Nie twierdzimy**, że izolacja usuwa pierwotną przyczynę (L-18): port ALPC nadal powstaje w procesie workera i znika wraz z nim. **Zakres niewiedzy (L-26):** niemierzone — pamięć GPU całego adaptera przed/po zamknięciu workera i wewnętrzne obiekty sterownika; mierzono własne uchwyty supervisora, istnienie procesów workera/źródła, żywe klatki i dzierżawy zgłoszone przez workera, pamięć GPU per PID (A03F/A15F). AR-03 rozliczone w punkcie L.

## F. Wyniki A04R2 (statyczny obraz i oś czasu)

Przebieg 10-minutowy wspólny z A15F (źródło 720p60: animacja 180 s → statyk 240 s → animacja 180 s; scheduler CFR 60; identyfikacja id włączona jako diagnostyka), `perf-results/task005/a04r2-*/a04r2.json`. Fazy wyznaczone z logu źródła: `S` = id **10801**, statyk **239,99 s**, jedna przerwa ≥ 250 ms. Liczniki (każdy z własną populacją):

| Faza | sloty oczekiwane | dostarczone | pominięte | `New` (wybrane klatki API) | `Repeated` (ostatnia tekstura) | slot z tym samym id co poprzedni | złe id | dostawy API w fazie | z nich powtórzone id źródła |
|---|---|---|---|---|---|---|---|---|---|
| A1 animacja | 10 769 | 10 768 | **1** | 10 768 | 0 | 3 125 | 0 | 41 453 | 30 686 |
| TR1 (1 s po zmianie) | 60 | 60 | 0 | 60 | 0 | 58 | 0 | 237 | 236 |
| **ST statyk** | 14 339 | **14 339** | 0 | 14 339 | 0 | **14 339** | **0** | 55 457 | 55 457 |
| TR2 (1 s po zmianie) | 60 | 60 | 0 | 60 | 0 | 1 | 0 | 223 | 163 |
| A2 animacja | 10 772 | 10 772 | 0 | 10 772 | 0 | 75 | 0 | 39 646 | 28 874 |
| **Razem** | 35 999+1 | 35 999 | 1 | 35 999 | 0 | 17 598 | 0 | 137 016 | 115 416 |

Wynik: **FAIL** na jednym warunku zarejestrowanym przed pomiarem — „brak pominiętych slotów w nieprzeciążonym scenariuszu”: **1 pominięty slot (nr 2498, ok. 41,6 s sesji) w fazie A1**; scheduler zgłosił `skipped_intervals = 1`, a opóźnienie ticku (max 16,35 ms > okres slotu 16,67 ms) wskazuje jednorazowe przerwanie wątku konsumenta (OS), nie błąd logiki statyku. **Wszystkie pozostałe kontrole PASS:** w fazie statycznej **14 339 z 14 339** slotów zawiera dokładnie id `S` (0 złych), fazy animowane mają monotoniczne id (0 błędów) i 100% slotów z nowo dostarczoną klatką, PTS dokładne i ściśle rosnące, każdy slot dokładnie raz, liczba slotów na fazę zgodna z dokładną osią czasu, powrót do animacji widoczny w TR2, brak fałszywej detekcji utraty źródła (`stop_reason = duration_elapsed`, `source_loss = null`), CPU workera w fazie statycznej 1,04% jednego rdzenia. Kryterium nie jest zmieniane po wyniku; decyzja o tolerancji pominięć (np. ≤ 0,1% jak w A03) należy do koordynatora (L-29). Przebieg nie był powtarzany (budżet).

**Wyjaśnienie wcześniejszego „3645 powtórzonych id przy ok. 3600 slotów” (A04R, Task 004).** To były **różne populacje**: 3645 = duplikaty id wśród **wszystkich 10 801 wybranych slotów** trzech faz (`delivered 10801`, `unique 7156`, `duplicates 3645`, `perf-results/p01ar/a04r-201812/cap.json`), a „ok. 3600” to nominalna liczba slotów samej fazy statycznej (60 s × 60). Rozkład: 3645 = **3592** sloty `Repeated` (ponownie użyta ostatnia tekstura) + **53** sloty `New`, których id wcześniej już wybrano (re-dostawy WGC tej samej zawartości); 10 801 = 7209 `New` + 3592 `Repeated`. Żaden licznik nie przekraczał własnej populacji; w A04R2 każdy licznik jest sprawdzany względem swojej populacji (kontrola „counters within their populations” PASS w 5 fazach). **Nowa obserwacja:** w tym przebiegu WGC dostarczał klatki także w fazie statycznej (55 457 dostaw w 240 s ≈ 231/s, wszystkie z powtórzonym id) — inaczej niż w Task 004 (przerwa 45,8 s w dostawach); dlatego tym razem 100% slotów to `New` (nowa dostawa API), a **powtórzenie zawartości** mierzy dopiero „ten sam id co poprzedni slot” (17 598). Potwierdza to decyzję D-020: `Kind::New` nie znaczy „zmieniona zawartość”, a scheduler nie deduplikuje.

## G. Wyniki A11R2 (profil benchmarków GPU)

Trzy niezależne przebiegi po 180 s na własnym procesie z kontekstem GPU (`mf-source` 1080p60), profil: tick co 1000 ms, GPU co 5000 ms, liczenie wątków **wyłączone**; wszystkie **PASS** (`perf-results/task005/a11r2-*/h-{1,2,3}`):

| Metryka | przebieg 1 | przebieg 2 | przebieg 3 | kryterium |
|---|---|---|---|---|
| całkowity koszt próbki (z odczytem GPU): p50 / **p95** / p99 / max [ms] | 0,33 / **2,24** / 5,26 / 9,98 | 0,27 / **1,70** / 4,00 / 6,22 | 0,27 / **1,63** / 2,03 / 3,48 | p95 < 5 ms |
| koszt ticków **bez** odczytu GPU: średnia / p95 [ms] (n = 144) | 0,40 / 0,53 | 0,31 / 0,38 | 0,27 / 0,37 | raport |
| koszt ticków **z** odczytem GPU: średnia / p95 [ms] (n = 36) | 2,01 / 2,46 | 1,56 / 2,43 | 1,50 / 2,06 | raport |
| sam odczyt GPU: średnia / p95 / max [ms] | 1,67 / 2,06 / 9,66 | 1,15 / 1,67 / 2,25 | 1,21 / 1,66 / 2,98 | raport |
| CPU harnessu (GetProcessTimes) | 0,052% | 0,043% | 0% (kwantowanie) | < 1% jednego proc. log. |
| błąd interwału |.|: p95 / p99 / max [ms] | 0,41 / 0,46 / 0,62 | 0,36 / 0,45 / 0,46 | 0,41 / 0,60 / 1,22 | p95 < 20 ms |
| pominięte (spóźnione) ticki | 0 | 0 | 0 | 0 |
| koszt ticku: p95 1. połowy → 2. połowy [ms] | 2,08 → 2,27 | 1,74 → 1,45 | 1,71 → 1,40 | 2. ≤ 1,5 × 1. + 0,5 |
| odczyty GPU / odstępy między odczytami [ms] | 36 / 4999,6…5000,4 | 36 / 4999,0…5001,0 | 36 / 4998,7…5001,4 | ≥ 30, 5000 ± 200 |
| dane GPU | `OK`, wiersze tylko dla PID i LUID źródła, 1 znacznik czasu na odczyt | jak obok | jak obok | poprawne PID/LUID |
| szczytowy working set harnessu | 12,2 MiB | 11,1 MiB | 10,7 MiB | raport |
| rozmiar danych: `samples.csv` / `gpu.csv` / `gpu_reads.csv` | 31,1 / 30,3 / 1,4 KB | 31,1 / 30,3 / 1,4 KB | 31,1 / 30,3 / 1,4 KB | raport |

CPU harnessu jest mierzone przez `GetProcessTimes` (kwantowanie rzędu 15,6 ms; przebieg 3 = 0%); niezależne oszacowanie z sumy kosztów ticków (0,52–0,72 ms × 180 ticków ≈ 0,05–0,07% jednego rdzenia) daje ten sam rząd wielkości, a kryterium (< 1%) jest spełnione z ponad 10-krotnym zapasem. Metryki wątków są wyłączone (`availability.threads = DISABLED…`, kolumna `threads` = `NA` w każdym wierszu). Historyczny A11R (FAIL) pozostaje; profil A11R2 jest **jedynym** profilem, do którego odnosi się to kryterium (nie przenosi się na pozostałe tryby harnessu, w tym H10).

## H. Komplet H01–H10 (rewalidacja na zamrożonym buildzie, `quality.ps1 -Mode measure`)

Polecenie: `pwsh -File scripts/quality.ps1 -Mode measure -ManifestPath perf-results/task005/manifest-final.json` (exit 1; 40,1 min aktywnego pomiaru; plik wyników `perf-results/p010/results-measure-20261201-091714.json`, log `perf-results/task005/quality-measure-final.log`). Wynik związany z hashami binariów (kontrola Q-16 PASS „bound”, Q-18 PASS).

| Scenariusz | Wynik | Kluczowe liczby |
|---|---|---|
| H01 (stabilny cel) | PASS | prywatna pamięć STABLE, uchwyty STABLE, wątki STABLE, mediana 64,6 MiB, 240 próbek |
| H02 (wzrost pamięci ~1 MiB/min) | PASS | wykryty `GROWING`, nachylenie 1,006 MiB/min (z = 24,5) |
| H03 (cykliczne alokacje) | PASS | `WARMUP_THEN_STABLE` / `STABLE` po rozgrzewce 60 s |
| H04 (oscylacja) | PASS | `STABLE`, amplituda 32,2 MiB |
| H05 (wzrost uchwytów +20/min) | PASS | uchwyty `GROWING` (20/min), pamięć STABLE, uchwyty zwolnione po zakończeniu |
| **H10 @1000 ms ×3 (180 s)** | **FAIL ×3** | **p95 kosztu ticku 11,52 / 11,08 / 11,79 ms (wymagane < 5 ms)**; średnia 2,5–2,8 ms; CPU 0,009–0,036% rdzenia, WS max 6 MiB, błąd interwału p95 0,48–1,73 ms (OK) |
| H10 @100 ms (60 s) | PASS | CPU 0,03%, p95 1,04 ms |
| H10 @1000 ms, wątki wyłączone (60 s, informacyjny) | PASS | p95 0,84 ms, CPU 0% |
| GPUPROBE | PASS | 46 linii silników, 4 linie pamięci, 2 adaptery |
| TESTS (H06–H09) | PASS | 76 testów, `missing=[]` |

**Przyczyna FAIL H10@1000 ms (zmierzona, nie hipoteza):** p95 jest wyznaczany przez ticki z odczytem liczby wątków (co 5 s = 20% ticków): jej koszt p95 to 12,2–15,5 ms, a ticki bez niej mają p95 0,84 ms. Koszt `NtQuerySystemInformation` zależy od liczby procesów/wątków w systemie (obecnie 325 procesów, ok. 5177 wątków) i **zmieniał się między sesjami tej samej maszyny**: Task 003 (po południu) 4,8 ms → Task 004 (wieczór, H10S) 11,7 ms → dziś 12–15 ms. **Kontrola A/B w tym samym stanie systemu** (`perf-results/task005/ab-harness`, 2 × 40 s każdy wariant): harness z `9bc7493` (przed zmianami Task 005) — koszt odczytu wątków średnio 12,7 / 14,0 ms, p95 ticku 10,4 / 11,5 ms; harness Task 005 — 14,8 / 14,8 ms, p95 ticku 11,5 / 11,6 ms. **Zmiany Task 005 nie spowodowały regresji; stary harness też nie spełniłby dziś kryterium.** Kryteria H10 nie zostały zmienione. Cel dodatkowy p95 < 3 ms: niespełniony w H10@1000 ms ×3, spełniony w pozostałych (nieblokujący). Rekomendacja dla koordynatora (decyzja, nie zmiana wstecz): ocena H10 w trybie, w którym odczyt wątków nie dominuje p95 (jak profil A11R2), albo kryterium zależne od liczby wątków systemu (L-30).

## I. Komplet finalnych pomiarów capture

Polecenie: `pwsh -File scripts/run-task005.ps1 -SkipBuild -ManifestPath perf-results/task005/manifest-final.json -Scenarios A03F,A04R2,A05F,A06F,A07R2A,A07R2B,A08F,A09F,A11R2,A13F,A14F` (exit 1 z powodu A04R2; 39,3 min; `perf-results/task005/results-task005-final.json`, log `run-task005-final.log`), oraz A12 osobno (`scripts/run-p01a.ps1 -Scenarios A12 …`). Manifest zweryfikowany przed i po (exit 0 / 0).

| Test | Wynik | Kluczowe liczby |
|---|---|---|
| **A03F** WGC + worker + scheduler, 1080p60, 10 min | **PASS** | **99,994%** unikalnych klatek (35 999 z 36 001; 2 brakujące id; kryterium ≥ 99,5%); sloty `New`/`Repeated`/pominięte = 35 995 / 1 / **4** (0,011%); dostaw API 99 670; PTS bez naruszeń; opóźnienie ticku p50 0,59 / p95 1,22 / max 14,1 ms; wiek klatki p50 4,7 ms; koszt kopii GPU 0,49 ms (p95 0,66), koszt CPU zlecenia kopii p95 0,03 ms; pula: 2 tekstury, max 2 dzierżawy, 0 na końcu |
| A03F — zasoby | PASS | worker: prywatna pamięć **STABLE** 24,72 → 24,64 MiB (−0,10 MiB po rozgrzewce), WS max 20,5 MiB, uchwyty 275 → 271 `STABLE`, CPU 0,68% rdzenia; **VRAM** (liczniki per PID): dedykowana 51,1 MiB stała, współdzielona 1,2 MiB stała, silnik 3D średnio 9,5%; supervisor: uchwyty **99 → 99**, WS max 5,7 MiB, prywatna +0,004 MiB, CPU 0,003% rdzenia |
| A03F — koszt izolacji i monitorowania | zmierzony | start workera do pierwszego postępu **388 ms**; worker→ENDED→wyjście potwierdzone, 0 procesów w jobie; heartbeat 2398 odebranych, 0 porzuconych; monitor harnessu (profil A11R2) na workerze: CPU 0,032% rdzenia, tick p95 1,9 ms z odczytem GPU (0,43 ms bez) |
| **A04R2** statyk i oś czasu | **FAIL** | część F (1 pominięty slot w A1; reszta PASS) |
| **A15F** zasoby w animacji i statyku (10 min) | **PASS** | worker: prywatna pamięć STABLE 15,21 → 15,25 MiB (−0,12 MiB po rozgrzewce), uchwyty 276 → 272 STABLE, WS max 20,7 MiB; sloty 35 999 `New` / 1 pominięty (0,003% ≤ 0,5%); dzierżawy 0, żywe klatki 0, PTS 0 naruszeń; supervisor uchwyty 99 → 99 |
| A05F zmiana rozmiaru i własność tekstur | PASS | rozmiary 1280×720, 853×480, 640×360; 6 zmian; pula: utworzone 14, zniszczone 12, żywe 2; dzierżawy 0 |
| A06F utrata źródła i kontrolowane zakończenie workera | PASS | 14 powtórzeń (a×3, b×3, c×2, d×3, e×2, f×1): wykrycie **54–79 ms** (≤ 2000 ms); powody `source_lost:window_gone` / `process_exited`, worker exit 0, 0 procesów po; (d) drugi worker dopiero po zakończeniu pierwszego, nowe źródło widziane od id < 100; (e) odmowa bez startu workera 2/2; (f) statyk 25 s nie uznany za utratę |
| A07R2-A / A07R2-B | PASS / PASS | części E |
| A08F przeciążony odbiornik (40 ms/wyjście) | PASS | pominięte sloty **901** w 598 przedziałach (raportowane, nie nadrabiane), 3 467 klatek odrzuconych w ograniczonej kolejce, max 3 klatki naraz, pula max 2 dzierżawy, 0 na końcu; **nie deklarujemy ścisłego CFR** w tym scenariuszu |
| A09F anulowanie, timeout, awarie | PASS | cancel 4 s: `cancelled`, stop→exit 31 ms, shutdown workera 1,9 ms; cancel 0,5 s: 25 ms; timeout 3 s: `timeout` 32 ms; 3 s normalnie; awaria workera `0xC0000409`; nagłe zabicie w trakcie klatek → `killed_by_test`, **następna sesja działa**; zawieszony worker: STOP → po 1,52 s terminacja jobu (całość 7,05 s), job pusty; awaria supervisora z jobem: worker znika po 0,13 s; bez joba: worker kończy sam (raport `cancelled`) w 0,14 s |
| A10F macierz adapterów | **NOT RUN** | pominięty ze względu na budżet (A10R historyczny PASS 4/4 dla poprzedniego `wgc.rs`; zależność zmieniona — L-25) |
| A11R2 | PASS | część G |
| A12 DXGI (monitor `\\.\DISPLAY1`, za zgodą) | **PASS** | 2 210 aktualizacji obrazu pulpitu, 0 tylko-kursor, 2 210 wywołań, 0 timeoutów, 1 800 unikalnych id; symulowana utrata dostępu → odzysk 1/1; zgodność ze źródłem **99,944%**; adapter wyjścia AMD; ważne dla bieżącego builda (L-25), L-24 pozostaje otwarte |
| A13F wstrzykiwanie błędów | PASS | `--inject device`, `--inject session-start`, nieznany `--fault`, niezapisywalny raport → `worker_init_error`, brak procesów po; zła generacja, martwe źródło, plik gotowości bez generacji → odmowa supervisora (exit 2, **bez uruchamiania workera**) |
| A14F wspólna podstawa czasu | PASS | 5 083 wierszy, 0 niezgodności konwersji `system_relative_qpc = floor(raw·f/10⁷)`, 0 naruszeń `arrival ≤ pre ≤ post`, QPF worker = źródło = Stopwatch = 10 000 000 Hz |

Podstawa czasu: akceptujemy QPC chwili przybycia i dokładne sloty; surowy `SystemRelativeTime` jest zapisywany jako osobna metryka (log klatek), **nie** jest miarą opóźnienia, a QPC chwili przybycia **nie** jest rzeczywistym czasem prezentacji (ograniczenie do przyszłych testów synchronizacji A/V; L-19). Identyfikacja generacji przez tytuł okna to mechanizm syntetycznego PoC, nie rozwiązanie dla dowolnej gry; deterministyczny test symulowanego ponownego użycia HWND: `identity::tests::simulated_hwnd_reuse_is_always_detected` (+ `precedence_and_unverified_foreign_windows`).

**Budżet aktywnych pomiarów:** razem **ok. 89,6 min z 90** (`perf-results/task005/budget-ledger.csv`, `perf-results/task005/mini/budget-ledger.csv`): H01–H10 40,1 min + kontrola A/B 2,7 min + próba profilu A11R2 `-Mini` 1,3 min (= 44,1 min po stronie harnessu); capture: pomiar końcowy 39,3 min + A12 0,9 min + rozruchowe sprawdzenia skryptów i workera ok. 5,3 min (= 45,5 min). Podział części jest przypisaniem pozycji (A11R2 testuje harness, ale tabela zadania zalicza go do capture) — łączny limit 90 min **nie został przekroczony**; podział 45 + 45 min nie jest dokładnie zachowany (capture ≈ 45,5 min; L-28). Żaden scenariusz nie przekroczył 20 min.

## J. Manifesty i niezmienność źródeł oraz binariów

- Manifest `perf-results/task005/manifest-final.json` (run `task005-final-1`, utworzony po zamrożeniu i `cargo build --workspace --release --locked`): Git HEAD `9bc74939…`, **36 niezacommitowanych wpisów**, 48 plików źródłowych (zbiór SHA-256 `A2AF3E89…`), `Cargo.toml`, `Cargo.lock` (`5256F9AD…`), `rust-toolchain.toml`, `clippy.toml`, `deny.toml`, rustc 1.100.1 / cargo 1.100.1, profil `release`, target `x86_64-pc-windows-msvc`, features domyślne, **8 binariów** (`mf-harness ABADC7BA…`, `mf-target 12B50005…`, `mf-source 55D6F47F…`, `mf-capture 5BC9A829…`, `mf-worker 074C2F35…`, `mf-supervisor CF1212CE…`, `mf-fake-worker 7A4935D9…`, `toolchain-smoke 5E50E75E…`) i 6 skryptów (zawierających kryteria): `run-task005`, `run-p010-measurements`, `measure-lib`, `measure-manifest`, `quality`, `run-p01a`.
- Weryfikacja: **przed** pomiarami harnessu (Q-16 start) i **po** (Q-18 PASS), przed i po pomiarach capture (exit 0 / 0), po A12 (exit 0). Brak przebudowy i formatowania po starcie benchmarków (jedna generacja builda: ta sama dla H01–H10, A03F…A14F i A12).
- Testy negatywne manifestu i Q-18: N39–N52 — 14/14 zgodnych z oczekiwaniem (zmiana binarium, źródła, nowy plik, `Cargo.lock`, skrypt kryteriów, konfiguracja toolchaina, usunięte binarium → exit 1; brak wymaganego binarium przy `Create`, niepełny i nieczytelny manifest → exit 2; zmiana wyłącznie Markdowna → PASS; Q-18 bez manifestu → `BLOCKED`; po zmianie źródła → `FAIL`). Dowód: `perf-results/task005/gate-negative-tests-pre-freeze-3.json`.

## K. Wyniki bramek jakości

Wszystkie bramki uruchomione na końcowym stanie drzewa (po zakończeniu edycji dokumentacji); logi w `perf-results/task005/final-*`; podsumowanie: `final-gates-summary.txt`.

| Kontrola | Polecenie | Kod wyjścia | Wynik |
|---|---|---|---|
| Dokumentacja (Current + Historical) | `pwsh -File scripts/check-docs.ps1 -Mode All` | 0 | PASS (AUTO 8/8 + 8/8, MANUAL 2/2; 334 linków i kotwic) |
| Bramka quick | `pwsh -File scripts/quality.ps1 -Mode quick` | 0 | 11 PASS, 0 FAIL, 160 testów (debug) |
| **Bramka full -Strict** | `pwsh -File scripts/quality.ps1 -Mode full -Strict` | **0** | **16 PASS, 0 FAIL, 0 BLOCKED, 0 NOT RUN** (Q-16/Q-18 `N/A` w tym trybie); **160 testów debug + 160 release** (jednostkowe, integracyjne, harness e2e, `supervisor_fake`); Q-11 `unsafe`: 45 plików, 137 miejsc, wszystkie opisane |
| Audyt zależności | Q-13 `cargo audit` (1592 advisories, 19 crate'ów), Q-14 `cargo deny` | 0 | PASS; Q-12: 16 pakietów zewnętrznych, bez nowych |
| Testy negatywne bramek | `pwsh -File scripts/test-gates.ps1` | 0 | **58 przypadków, 0 odstępstw** (P0, N1–N52, D1–D5; w tym N39–N52 dla manifestu i Q-18) |
| Kontrole pomiarowe | `quality.ps1 -Mode measure -ManifestPath …` (Q-16, Q-18, Q-17) | 1 | Q-16 **FAIL** (H10@1000 ms ×3), Q-18 PASS, Q-17 PASS — część H |
| Integralność manifestu | `scripts/measure-manifest.ps1 -Action Verify` (po wszystkich bramkach, w tym po `cargo build --release` i testach release) | 0 | PASS: 48 źródeł, 5 plików konfiguracji, 8 binariów, 6 skryptów identyczne — bramki **nie zmieniły** zmierzonych binariów |
| Brak pozostawionych procesów | `Get-Process mf-*` + Q-17 | — | brak; brak katalogów tymczasowych zadania |
| Logo | Q-03 / DOC-04 | — | `DCB6871FD047B600180B9C8E6C1EB1653DE5053C96BB46BD1A74BBBC99B3DBD9` bez zmian |

W trakcie zadania: pierwszy przebieg testów negatywnych po dodaniu N39–N52 wykazał dwa defekty **narzędzi**, nie bramek — (1) `measure-manifest.ps1` odrzucał źródła w ścieżce zawierającej `	arget\` (fixture pod `target/gatetest`) i kończył błędy kodem 1 zamiast 2 (`Write-Error` przy `ErrorActionPreference=Stop`) — poprawiono; testy N40–N46 przeszły wtedy „na pusto”, dlatego `Test-Manifest` wymaga teraz powodzenia `Create` (kontrola warunku wstępnego); (2) pozostały po przerwanym przebiegu współdzielony katalog docelowy z artefaktem zbudowanym ze **wstrzykniętym defektem** powodował fałszywy FAIL kontroli pozytywnej P0 — na starcie czyszczony pod kontrolą ścieżki. Oba poprawione **przed zamrożeniem**; wynik końcowy powyżej pochodzi z pełnego przebiegu na stanie końcowym. Kryteria bramek nie były osłabiane.

## L. Rozliczenie P010R-01…12, AR-01…15 i AC-01…15

Statusy wyłącznie `PASS` / `FAIL` / `BLOCKED` / `NOT RUN` / `N/A`. Historyczne FAIL nie są zamieniane na PASS.

### P010R-01…12 (numeracja z [P01-AR §4.1](PHASE_01_P01_AR_CAPTURE_RELIABILITY.md))

| ID | Status | Uzasadnienie |
|---|---|---|
| P010R-01 | PASS | wyścig Job Object wyeliminowany; testy PC1–PC8 w `TESTS` (76 testów, `missing=[]`) na zamrożonym buildzie |
| P010R-02 | PASS | jw. (`process_control`, 7/7) |
| P010R-03 | PASS | bezpieczny zapas odczytu wątków (Toolhelp), ADR 0005; testy `threads_cadence` |
| P010R-04 | PASS | korekty interpretacji pomiarów w raportach |
| P010R-05 | PASS | ograniczona analiza trendów (`analysis_limits`) |
| P010R-06 | **PASS (wykonanie i pochodzenie)** | H01–H05, H10@100 ms, H10 bez wątków, GPUPROBE, TESTS wykonane na zamrożonym buildzie, wynik związany z hashami (Q-16 „bound”, Q-18 PASS); **zgodność źródeł i binariów udowodniona manifestem** — przyczyna niezaliczenia z Task 004 usunięta; wynik H10@1000 ms — patrz P010R-07 |
| P010R-07 | **FAIL** | trzy przebiegi H10@1000 ms: p95 kosztu ticku 11,52 / 11,08 / 11,79 ms (> 5 ms); przyczyna zmierzona, brak regresji (A/B), L-30; progi nie zmieniane |
| P010R-08 | PASS | orkiestracja pomiarów zaakceptowana przez koordynatora; pełny `-Mode measure` zakończył się rzeczywistym, związanym z binariami wynikiem (bez dodatkowego H10S) |
| P010R-09 | PASS | `quality.ps1 -Mode quick` i `-Mode full` — część K |
| P010R-10 | PASS | `-Mode full -Strict` + audyt zależności — część K |
| P010R-11 | PASS | testy negatywne bramek 58/58 zgodnych z oczekiwaniem — część K |
| P010R-12 | PASS | dokumentacja, brak procesów, logo — część K |

### AR-01…AR-15 (wynik historyczny → podstawa zmiany → wynik Task 005)

| ID | Historia (Task 004) | Zmiana / podstawa | Status Task 005 | Dowód |
|---|---|---|---|---|
| AR-01 | PASS | rewalidacja H01–H10 | **FAIL** (w pełnym zakresie P01-0R: P010R-07) | część H |
| AR-02 | PASS (mechanizm jądra niezweryfikowany) | bez zmian | PASS | `ws_gt_peak_samples = 0` w pomiarach; test deterministyczny w `TESTS` |
| AR-03 | CZĘŚCIOWO | D-022 + A07R2 | **PASS** jako ograniczenie zasobów w zatwierdzonym modelu procesowym; ryzyko pierwotnej przyczyny (L-18) otwarte | część E |
| AR-04 | PASS z ograniczeniem | A06F (d), A07R2-B | PASS | 20 + 20 zmian źródła, 3 × „utrata → nowe źródło” |
| AR-05 | PASS | A06F | PASS | wykrycie 54–79 ms ≤ 2000 ms, 14/14 |
| AR-06 | PASS z ograniczeniem | A06F (e), A07R2-B, symulacja HWND | PASS z ograniczeniem (realnego recyklingu tej samej wartości HWND nie wymuszono) | odmowa 2/2 + 2 × 1; testy `identity` |
| AR-07 | PASS | A03F, A08F | PASS | pula ≤ 2 dzierżawy, brak serii nadrabiającej |
| AR-08 | CZĘŚCIOWO (A04R FAIL) | A04R2 | **FAIL** (1 pominięty slot; reszta PASS) | część F, L-29 |
| AR-09 | PASS | A14F | PASS | 0 niezgodności w 5 083 wierszach |
| AR-10 | PASS | A03F, A15F | PASS | pamięć STABLE; ograniczone struktury |
| AR-11 | PASS | A03F | PASS | 99,994% ≥ 99,5% |
| AR-12 | PASS | A05F, A08F, A09F | PASS | dzierżawy 0, żywe klatki 0 |
| AR-13 | PASS (A11R FAIL) | A11R2 | PASS | 3 × PASS, część G |
| AR-14 | PASS | `full -Strict` | PASS | część K |
| AR-15 | PASS | dokumentacja/logo/procesy | PASS | część K |

### AC-01…AC-15

| ID | Kryterium | Status | Uzasadnienie |
|---|---|---|---|
| AC-01 | P010R-01…12 rozliczone wg zadania | **FAIL** | rozliczone, ale P010R-07 = FAIL (H10@1000 ms) |
| AC-02 | Finalne H01–H10: wiarygodne dowody i właściwe hashe | PASS | manifest + Q-16 „bound” + Q-18; (wartości H10 → AC-01) |
| AC-03 | D-022 zrealizowane w ograniczonym PoC | PASS | ADR 0008, `mf-supervisor`/`mf-worker`, 13 testów bez GPU + A06F/A07R2-B/A09F/A13F |
| AC-04 | A07R2-A i A07R2-B | PASS | 2 + 2 przebiegi PASS |
| AC-05 | A04R2 | **FAIL** | 1 pominięty slot w fazie animowanej |
| AC-06 | A11R2 | PASS | 3 × PASS |
| AC-07 | A03F | PASS | 99,994% |
| AC-08 | Tekstury i ograniczenia pamięci | PASS | A05F, A03F, A15F, A08F |
| AC-09 | Utrata źródła | PASS | A06F |
| AC-10 | Zakończenie workera i supervisora | PASS | A09F (10 przypadków), `supervisor_fake` (13) |
| AC-11 | Pomiary powiązane ze źródłami i binariami | PASS | manifest przed/po: exit 0/0 dla H, capture i A12 |
| AC-12 | `full -Strict` zakończone sukcesem | PASS | exit 0, 16 PASS / 0 FAIL, 160 testów (część K) |
| AC-13 | Testy negatywne bramek zaliczone | PASS | 58/58 zgodnych z oczekiwaniem |
| AC-14 | Brak pozostawionych procesów i nieautoryzowanych zmian | PASS | brak procesów `mf-*`; brak commita, push, instalacji, aktualizacji; logo bez zmian; zapisy tylko w katalogu projektu |
| AC-15 | Dokumentacja i handoff kompletne, historia FAIL zachowana | PASS | wszystkie wskazane dokumenty zaktualizowane; A04R, A07R `same-item`, A11R oraz A04R2 i H10@1000 ms zachowane jako FAIL |

**Wniosek:** Task 005 **nie** zamyka etapu bez zastrzeżeń: AC-01 i AC-05 = FAIL (H10@1000 ms ×3 i A04R2), A10F = NOT RUN. Pozostałe wymagania (izolacja procesowa, A07R2, A11R2, A03F, cykl życia, manifest) spełnione. Decyzja o akceptacji należy do koordynatora.

## M. Otwarte ryzyka i ograniczenia

- **L-18** pierwotna przyczyna portów ALPC niewyjaśniona (izolacja omija, nie usuwa); **L-26** zasoby GPU/jądra nieprzypisywalne do PoC (niemierzona pamięć GPU adaptera po zamknięciu workera); **L-17** `Closed` nie dociera; **L-24/L-25** DXGI: wektory per klatka (przed produkcyjnym użyciem) i A12 ważny tylko dla tego builda; **R-03/R-04/R-08** brak testów gier, pełnego ekranu wyłącznego, anty-cheatu, wpływu na FPS.
- **L-27** metoda A07R2 nie wykrywa wzrostu wolniejszego niż ok. 2 uchwyty na 35 cykli; **L-29** pominięte sloty (OS); **L-30** koszt odczytu wątków zależny od systemu; **L-28** podział budżetu.
- Ważność: jedno urządzenie, własne okno syntetyczne, n = 1 przebieg 10-minutowy na scenariusz, procesy SteelSeries aktywne (R-16), Windows 11 (R-19); `STABLE` ≠ dowód braku wycieku (L-15). Identyfikacja generacji przez tytuł okna działa tylko dla źródła syntetycznego, nie dla dowolnej gry. QPC chwili przybycia nie jest czasem prezentacji (L-19). `mf-fake-worker` i `SourceCheck::SkippedForFakeWorkerTests` służą wyłącznie testom.
- Obserwacja: WGC dostarczał klatki w statyku (ok. 231/s) — inaczej niż w Task 004 (przerwa w dostawach); zachowanie zależne od stanu systemu/DWM, nie błąd (D-020).

## N. Stan Git i lista zmienionych plików

Gałąź `main`, 3 commity (`4c61ca5`, `af45b21`, `9bc7493`), brak zdalnego repozytorium, **brak commita w Task 005**, brak push; logo `DCB6871F…` bez zmian. Niezacommitowane (`git status --short`, 44 wpisy):

- **Zmodyfikowane (30):** `AGENTS.md`, `CLAUDE.md`, `CHANGELOG.md`; `docs/`: `ARCHITECTURE`, `DECISIONS`, `DEPENDENCIES`, `HANDOFF`, `KNOWN_ISSUES`, `MANUAL_REVIEWS`, `PERFORMANCE`, `PROJECT_STATE`, `QUALITY_GATES`, `RESEARCH`, `ROADMAP`, `TESTING`, `UNSAFE_INVENTORY`, `adr/0007…`, `adr/README`, `phases/…P01_0R…`, `phases/…P01_AR…`; `poc/capture-poc`: `Cargo.toml`, `src/bin/mf-capture.rs`, `src/identity.rs`, `src/lib.rs`, `src/lifecycle.rs`, `src/wgc.rs`; `poc/measurement-harness`: `src/sampler.rs`, `tests/e2e.rs`; `scripts/quality.ps1`, `scripts/test-gates.ps1`.
- **Nowe (14 + katalog):** `docs/adr/0008-capture-process-isolation.md`, `docs/phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md`; `poc/capture-poc/src/{ipc,supervisor,worker,isolation,criteria,phases}.rs`, `src/bin/{mf-worker,mf-supervisor,mf-fake-worker}.rs`, `tests/supervisor_fake.rs`; `scripts/measure-manifest.ps1`, `scripts/run-task005.ps1`.
- Poza Git (lokalnie): `perf-results/task005/` (manifest, wyniki, logi, bramki), `perf-results/p010/results-measure-20261201-091714.json`. W tym zadaniu **nie usunięto** żadnego pliku poza własnym katalogiem tymczasowym (`target/gatetest`, `target/ab-old`, katalog `%TEMP%` z próbą manifestu); żaden plik użytkownika ani śledzony przez Git nie został usunięty.

## O. Handoff i rekomendacja dla P01-D

Punkt wznowienia: [HANDOFF.md](../HANDOFF.md). **Rekomendacja:** nie rozpoczynać P01-D, dopóki koordynator nie rozstrzygnie: (1) tolerancji pominiętych slotów w scenariuszu nieprzeciążonym (propozycja ≤ 0,1% jak w A03F) i zaliczenia A04R2; (2) kryterium H10 wobec kosztu odczytu wątków zależnego od systemu (np. osobna ocena ticków bez odczytu wątków lub wymaganie względem liczby wątków systemu); (3) powtórzenia A10 (adapter matrix) na finalnym buildzie; (4) zgody na commit po spełnieniu warunków (D-026). Zakres P01-D po decyzjach: enkoder sprzętowy w **tym samym workerze** (bez transportu tekstur między procesami), wejście = wyjście schedulera CFR (tekstura `Lease`, PTS slotu, flaga zmiany rozmiaru), obsługa luk w PTS po stronie enkodera, weryfikacja V4 liczników silników Video Encode/Decode (LUID AMD vs NVIDIA), testy na grze/pełnym ekranie dopiero za osobną zgodą i z kontrolą anty-cheat. Nie rozpoczęto P01-B/C/D, enkodowania, audio, UI; nie uruchamiano NVENC/AMF/enkoderów programowych, mikrofonu ani gier.


## P. Formalne domknięcie capture (Task 006, część A; 2026-12-01)

Decyzje koordynatora po przeglądzie Task 005 ([D-031](../DECISIONS.md)): D-022/ADR 0008 zaakceptowane w zakresie PoC; A07R2-A/B, A11R2, A03F, A12 i pozostałe zaliczone scenariusze zaakceptowane; **A04R2 i H10 @1000 ms zachowują historyczne FAIL**, A10F zachowuje NOT RUN; zatwierdzono nowe kryteria **A04R3** i **H10R** (zapisane w nagłówku `scripts/run-task005.ps1` przed pomiarem). Pomiary: nowy zamrożony build (manifest `perf-results/task006/manifest-a.json`, run `task006-a-1`: 48 źródeł, 5 plików konfiguracji, 8 binariów, 7 skryptów; weryfikacja przed i po: exit 0 / 0), polecenie `pwsh -File scripts/run-task005.ps1 -SkipBuild -ManifestPath perf-results/task006/manifest-a.json -OutDir perf-results/task006 -Scenarios A04R3,H10R` (exit 0, 14,4 min; razem z rozruchowym sprawdzeniem skryptów `-Mini` 17,3 min z 25 min zgody). Wyniki: `perf-results/task006/results-task006-a.json`.

**Korekta kryterium przed pomiarem.** Pierwszy projekt A04R3 oceniał także „dryf wieku klatki” (mediana wieku pierwszej i ostatniej piątej części nowych klatek ≤ 3 ms). Rozruchowy przebieg 30 s (`-Mini`, ten sam kod) dał 3,5 ms bez żadnego błędu: źródło i siatka slotów to dwa niezależne zegary 60 Hz, więc wiek najnowszej klatki „dudni” w zakresie jednego okresu (16,7 ms). Wiek jest teraz **tylko raportowany**; „brak narastającego dryfu” oceniane jest na osi **wyjściowej**: rozpiętość QPC slotów = rozpiętość PTS (≤ 1 ms) oraz dokładne wzory osi czasu i PTS. Zmiana nastąpiła przed jakimkolwiek właściwym pomiarem A04R3; test `a04r3_reports_age_drift_but_judges_the_output_timeline_drift` pilnuje obu zachowań.

### A04R3 — PASS (jeden scenariusz animacja 90 s – statyk 120 s – animacja 90 s, 720p60, scheduler CFR 60)

| Faza | sloty oczekiwane | dostarczone | pominięte | `New` | `Repeated` | ten sam id co poprzedni slot | złe id |
|---|---|---|---|---|---|---|---|
| A1 animacja | 5 376 | 5 376 | 0 | 5 376 | 0 | 5 | 0 |
| TR1 (1 s) | 60 | 60 | 0 | 9 | 51 | 58 | 0 |
| **ST statyk** | 7 140 | **7 140** | 0 | 1 088 | 6 052 | **7 140** | **0** |
| TR2 (1 s) | 60 | 60 | 0 | 60 | 0 | 0 | 0 |
| A2 animacja | 5 364 | 5 364 | 0 | 5 364 | 0 | 13 | 0 |
| **Razem** | 18 000 | 18 000 | **0** | 11 897 | 6 103 | 7 216 | 0 |

Kryteria: pominięte sloty **0 z 18 000** (limit 0,1% = 18), najdłuższa seria pominiętych **0** (limit 2), PTS dokładne i ściśle rosnące, oś czasu zgodna z dokładnym wzorem, rozpiętość QPC = rozpiętość PTS, wszystkie 7 140 slotów fazy statycznej po przejściu niesie id `S = 5401`, powrót do animacji widoczny, `stop_reason = duration_elapsed`, brak fałszywej utraty źródła, prywatna pamięć workera −0,14 MiB po rozgrzewce 30 s, uchwyty nie rosną, dzierżawy 0, CPU workera w statyku 0,02% rdzenia, opóźnienie ticku p50 0,84 / p95 1,72 / max 10,7 ms, wiek klatki raportowany (zmiana mediany 3,47 ms — dudnienie zegarów, nie oceniane). **Pominięte sloty schedulera ≠ utracone klatki źródłowe** (kryterium A03F bez zmian, nie mierzone ponownie). W tym przebiegu WGC znów dostarczał w statyku rzadziej (tylko 1 088 slotów `New` z 7 140) — wcześniej (Task 005) w każdym slocie; zachowanie zależne od stanu systemu, bez wpływu na poprawność (D-020).

### H10R — PASS (profil Standard: 1000 ms, bez liczenia wątków, bez GPU; 3 niezależne przebiegi po 180 s, `scripts/harness-profiles.ps1`)

| Metryka | przebieg 1 | przebieg 2 | przebieg 3 | kryterium |
|---|---|---|---|---|
| całkowity koszt próbki: p50 / **p95** / p99 / max [ms] | 0,24 / **0,32** / 1,16 / 6,61 | 0,24 / **0,30** / 0,38 / 6,81 | 0,24 / **0,31** / 0,38 / 3,25 | p95 < 5 ms |
| CPU harnessu (zewnętrzny monitor / własny) | 0% / 0% | 0% / 0% | 0% / 0,009% | < 1% jednego proc. log. |
| working set (zewnętrzny max / szczyt własny) [MiB] | 5,52 / 5,79 | 5,48 / 5,75 | 5,53 / 5,80 | < 20 MiB |
| błąd interwału \|.\|: p95 / max [ms] | 0,375 / 2,82 | 0,374 / 2,41 | 0,378 / 1,37 | p95 < 20 ms |
| spóźnione ticki; p95 kosztu 1. → 2. połowy [ms] | 0; 0,37 → 0,30 | 0; 0,34 → 0,29 | 0; 0,30 → 0,31 | 0; brak narastania |
| dane: próbek / bajtów na próbkę | 180 / 166 | 180 / 176 | 180 / 163 | raport |

Koszt odczytu liczby wątków jest **poza** tym profilem (profil Diagnostic; kod i częstotliwość odczytu bez zmian — L-30 otwarte jako ograniczenie profilu Diagnostic, nie jako defekt Standard). Historyczne H10 @1000 ms ×3 (FAIL, 11,1–11,8 ms) **pozostaje bez zmian**; H01–H05, testy diagnostyczne i A11R2 zachowują ważność: **binaria `mf-harness` i `mf-target` są bitowo identyczne** (SHA-256) z zamrożonym buildem Task 005, a źródła `poc/measurement-harness` nie zmieniły się (porównanie manifestów `task005-final-1` i `task006-a-1`: zmieniły się wyłącznie `capture-poc/src/phases.rs` i `capture-poc/src/bin/mf-capture.rs` oraz `scripts/run-task005.ps1`, nowy `scripts/harness-profiles.ps1`). Binaria capture (`mf-worker`, `mf-supervisor`, `mf-source`, `mf-capture`) mają **inne hashe**, bo linkują bibliotekę `capture_poc` z przebudowanym modułem offline `phases` (analiza logów, nieużywana w czasie przechwytywania); **równoważność binarna nie jest udowodniona hashem** — wyniki Task 005 dla capture pozostają przypisane do buildu `task005-final-1` (zaakceptowane przez koordynatora w raportowanym zakresie), a Task 006 nie deklaruje ich ponownej walidacji.

### Bramka wejściowa P01-D — rozliczenie

| Pozycja | Status | Uzasadnienie |
|---|---|---|
| A04R3 | **PASS** | powyżej |
| H10R | **PASS** | powyżej |
| P010R-01…12 | P010R-07 (H10 @1000 ms) **FAIL historyczny zachowany**; P010R-06 PASS (pochodzenie); pozostałe PASS | zmiana: kryterium H10R zastępuje ocenę H10 dla profilu Standard; historyczny wynik nie jest zamieniany na PASS |
| AR-01…15 | bez zmian względem części L; AR-08: A04R2 FAIL historyczny, **nowe A04R3 PASS** | AR-08 spełnione na kryterium zatwierdzonym przez koordynatora (D-031) |
| AC-01…15 | AC-01 i AC-05: historycznie FAIL; **zastąpione nowymi kryteriami A04R3/H10R — PASS**; AC-12/13 powtórzone w Task 006 (część Q) | AC-01 (P010R-07) rozliczone przez H10R; AC-05 przez A04R3 |
| A10F | **NOT RUN** (historycznie) | weryfikacja adapterów przeniesiona do P01-D (macierz D05) |
| `SystemRelativeTime`, identyfikacja HWND, ALPC, DXGI | otwarte, bez zmian | L-19 (`SystemRelativeTime` nie jest miarą opóźnienia), identyfikacja generacji przez tytuł działa tylko dla źródła syntetycznego (symulowane ponowne użycie HWND testowane deterministycznie), L-18 (pierwotna przyczyna ALPC), L-24 (wektory per klatka w DXGI przed użyciem produkcyjnym) |

## Q. Bramki jakości po domknięciu capture (Task 006, część A)

Logi: `perf-results/task006/a-final-*`, podsumowanie `a-final-gates-summary.txt`; stan drzewa: Task 005 + zmiany części A, bez kodu P01-D.

| Kontrola | Polecenie | Kod wyjścia | Wynik |
|---|---|---|---|
| Dokumentacja | `pwsh -File scripts/check-docs.ps1 -Mode All` | 0 | PASS |
| quick | `pwsh -File scripts/quality.ps1 -Mode quick` | 0 | PASS |
| **full -Strict** | `pwsh -File scripts/quality.ps1 -Mode full -Strict` | **0** | 16 PASS, 0 FAIL, 162 testów debug + release; Q-11 `unsafe` bez zmian; audyt i `cargo deny` PASS |
| Testy negatywne bramek | `pwsh -File scripts/test-gates.ps1` | 0 | 58/58 zgodnych (także przed zamrożeniem) |
| Q-18 (integralność manifestu `task006-a-1`) | `scripts/measure-manifest.ps1 -Action Verify` | 0 | PASS: 48 źródeł, 5 konfiguracji, 8 binariów, 7 skryptów identyczne po pomiarach i po wszystkich bramkach |
| Procesy / logo | `Get-Process mf-*`, Q-03 | — | brak procesów; logo `DCB6871F…` bez zmian |

Uwaga: linia „Liczba commitów” w `PROJECT_STATE.md` zmieniana jest z 3 na 4 dopiero w chwili commita fundamentu (bramki uruchomiono dla stanu przed commitem); `check-docs.ps1 -Mode All` po commicie potwierdza zgodność (zapis niżej w raporcie P01-D)

## R. Dopisek Task 006, część B: rozliczenie A10F (macierz adapterów)

A10F (weryfikacja kombinacji adapterów render/capture na finalnym buildzie) miał w Task 005 status **NOT RUN** (budżet). Decyzja koordynatora (D-031): weryfikację adapterów przenieść do P01-D. Wykonano ją jako **D05** (macierz render → capture+encode: NVIDIA→NVIDIA, AMD→NVIDIA, NVIDIA→AMD, AMD→AMD, 20 s każdy, kodowanie H.264 przez worker; [raport P01-D §6](PHASE_01_P01_D_HARDWARE_ENCODING.md#6-d05--macierz-adapterów-render--captureencode-20-s-vbr-2030-mbs)): wszystkie cztery kombinacje przechwytują i kodują (czyste strumienie); pominięte sloty 0 / 1 / 3 / 88 (88 tylko w układzie AMD→AMD z kodowaniem — D04 FAIL, L-32). **Status A10F pozostaje NOT RUN** (D05 to inny scenariusz, inne kryteria); D05 zastępuje go zgodnie z decyzją koordynatora, bez przepisywania historycznego statusu.
