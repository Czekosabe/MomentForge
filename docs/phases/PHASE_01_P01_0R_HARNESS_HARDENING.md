# PHASE 01 / P01-0R — Hardening harnessu pomiarowego (raport)

Zadanie: Task 003, część A. Data: 2026-11-30. Poprzedni etap: [P01-0](PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md) (wyniki historyczne **zachowane bez zmian**, opis skorygowany — zob. tam „Korekta interpretacji”).
Decyzje: [ADR 0005](../adr/0005-process-control-and-thread-metric.md), D-016, D-017. Dokumentacja pierwotna: [RESEARCH.md](../RESEARCH.md).

Statusy wyłącznie: `PASS` / `FAIL` / `BLOCKED` / `NOT RUN` / `N/A`. Wartości liczbowe poniżej pochodzą z plików wyników (`perf-results/`, ignorowane przez Git) i z uruchomień poleceń w tej sesji; **żadna nie została wymyślona ani zaokrąglona na korzyść**.

## 1. Zgody właściciela (stan wyjściowy)

| Zgoda | Zakres | Wykorzystana |
|---|---|---|
| Instalacja `cargo-audit` / `cargo-deny` | lokalnie w `tools/cargo-tools` (ignorowane przez Git), bez zmiany PATH | tak: cargo-audit 0.23.0, cargo-deny 0.22.2 |
| +45 min pomiarów P01-0R | aktywny pomiar rewalidacyjny | tak: **40,1 min** (limit 45 min) |
| Lokalny commit P01-0 | bez `push`, bez binariów/benchmarków/cache/nagrań/sekretów | patrz §10 |
| Przechwytywanie **własnego** okna testowego | tylko część P01-A | patrz [raport P01-A](PHASE_01_P01_A_VIDEO_CAPTURE.md) |

## 2. Poprawki (co i dlaczego)

| # | Zmiana | Plik(i) |
|---|---|---|
| 1 | Wyścig Job Object: dziecko tworzone **wstrzymane** (`CREATE_SUSPENDED`) → `AssignProcessToJobObject` → `ResumeThread`; każda ścieżka błędu kończy i odbiera proces bez uruchomienia | `win.rs` (`spawn_in_job`, `resume_process_threads`, `kill_and_reap`), `sampler.rs` |
| 2 | Metryka wątków na **własnym interwale** (domyślnie 5 s, `0` = wyłączona); `NtQuerySystemInformation` ładowane dynamicznie i **walidowane** względem Toolhelp; zapasowo udokumentowane API Toolhelp; kolumna `threads_t_ms` = czas rzeczywistego odczytu, brak przenoszenia wartości (`NA`) | `win.rs`, `csvio.rs` (`NMETRICS` 21→23), `sampler.rs`, `cli.rs` |
| 3 | Analiza trendów **ograniczona**: strumieniowo, `BoundedSeries` (≤ 20 000 punktów, deterministyczne scalanie parami), ≤ 2000 punktów do O(m²) (Theil–Sen / Mann–Kendall); wejście niekompletne → `INSUFFICIENT_DATA`; `STABLE` ≠ dowód braku wycieku | `analysis.rs` (nowy), `stats.rs`, `sampler.rs::analyze_file`, `csvio.rs` |
| 4 | Poprawki dokumentacji (5,1% interwału; margines 0,11 ms; „Ryzen 5 5600H”; rozróżnienie czas ścienny / CPU / % jednego CPU / % całości / margines / p95) | [P01-0 — Korekta](PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md) |
| 5 | `deny.toml` (polityka: licencje MIT/Apache-2.0/Unicode-3.0 [tylko `unicode-ident`], zakaz podatności/yanked/wildcard/źródeł spoza crates.io, `ignore = []`); `scripts/install-cargo-tools.ps1`; Q-13/Q-14 **wymagane** | `deny.toml`, `scripts/` |
| 6 | Bramka: Q-16 wymaga **rzeczywistych** wyników (plik wyników musi istnieć i zawierać wykonane scenariusze), niepoprawny argument = `FAIL`, zero wykonanych kontroli = exit 2, wyniki pomiarów mają unikalną nazwę z datą (nie nadpisują dowodów) | `scripts/quality.ps1`, `scripts/run-p010-measurements.ps1` |

## 3. Kryteria ustalone PRZED pomiarami (niezmienione)

Zapisane w nagłówkach plików testów (`tests/process_control.rs`, `tests/analysis_limits.rs`, `tests/threads_cadence.rs`) i w orchestratorze `scripts/run-p010-measurements.ps1` **przed** uruchomieniem rewalidacji. Kryteria H10 pozostały takie jak w P01-0: 1000 ms — CPU < 1% jednego logicznego procesora, WS < 20 MiB, koszt p95 < 5 ms, błąd interwału p95 < 20 ms; 100 ms — CPU < 5%. Cel dodatkowy (nieblokujący): koszt p95 < 3 ms. **Żadne kryterium nie zostało zmienione po obejrzeniu wyników.**

## 4. Zarządzanie procesami (P010R-01)

Uruchomienie `cargo test --release -p measurement-harness --test process_control` (7 testów, 79 s):

| Test | Wynik |
|---|---|
| PC1 tryb domyślny, 20 powtórzeń | PASS — żaden proces poza jobem |
| PC2 tryb `legacy` (zachowanie P01-0), 20 powtórzeń | PASS jako eksperyment: **0/20** ucieczek — wyścig **nie jest odtwarzalny naturalnie** (nie twierdzimy, że nigdy nie wystąpił) |
| PC2b `legacy` + sztuczne opóźnienie przypisania 300 ms | **5/5** powtórzeń z procesami poza jobem w tym uruchomieniu (wcześniejsze uruchomienie tego samego testu w trakcie pracy: 2/5; liczba zależy od warunków — wniosek: wstrzykiwanie opóźnienia wykrywa wyścig, tryb domyślny: 0 ucieczek) |
| PC3/PC4 wstrzyknięte błędy (przypisanie, wznowienie) | PASS — dziecko **nigdy nie zostało uruchomione**, nic nie zostało |
| PC5 nieistniejący program | PASS — błąd startu |
| PC6 anulowanie | PASS — całe drzewo zatrzymane |
| PC7/PC8 zabicie samego harnessu / oszczędzenie niezwiązanych procesów | PASS |

Wniosek: w trybie domyślnym brak potomka poza jobem (0 ucieczek w PC1 i w testach z opóźnieniem); mechanizm wykrywania został **sprawdzony na wstrzykniętym wyścigu**, więc test ma moc wykrywczą.

## 5. Metryka wątków (P010R-02)

`tests/threads_cadence.rs` (5 testów, 12,3 s) — PASS: odczyt rzadki (własny interwał), świeży (`threads_t_ms` = czas odczytu), bez przenoszenia wartości; polityka `auto` używa NtQuery dopiero po walidacji; zapasowy Toolhelp przy braku eksportu; wyłączalna.
Koszt odczytu wątków (H10 #1): **p95 4,78 ms** na odczyt, 36 odczytów w 180 s — to ten koszt, nie normalny tick, wyznacza p95 całkowity (zob. §7).

## 6. Złożoność analizy trendów (P010R-03)

Budżet: ≤ 64 MiB dodatkowej pamięci, ≤ 10 s. `tests/analysis_limits.rs` (7 testów, 1,5 s) — PASS; wyniki:

| Wejście | Wynik | Czas | Dodatkowy szczyt WS |
|---|---|---|---|
| serie 600 / 3600 / 10 000 / 20 000 punktów | GROWING, nachylenie ogona 0,997–1,000 MiB/min (zadane: 1,0) | 6,2 / 8,0 / 9,5 / 11,0 ms | ≤ 2,4 MiB |
| 8 h przy 0,3 MiB/min (symulacja) | GROWING, nachylenie 0,300 | 13,2 ms | 1,0 MiB |
| plik 200 000 wierszy (poza limitem wierszy testu) | strumieniowo, werdykt wstrzymany | 297 ms | 0,0 MiB |
| plik uszkodzony (ucięty wiersz, zła liczba kolumn) | `data_integrity: INCOMPLETE`, werdykt `INSUFFICIENT_DATA`, **nigdy `STABLE`** | — | — |

Ograniczenie: `STABLE` oznacza brak wykrytego trendu w oknie i przy czułości metody — **nie jest dowodem braku wycieku**.

## 7. Rewalidacja H01–H10 na finalnym buildzie release (P010R-04/05)

Uruchomienie: `quality.ps1 -Mode measure` (14:22–15:02, aktywny pomiar **40,1 min**). Binaria: `mf-harness.exe` SHA-256 `BB0F199B…`, `mf-target.exe` `7447885B…` — **identyczne z obecnymi w `target/release`** (sprawdzone po przebudowie workspace). System: Windows 11 Pro, plan zasilania Ultimate Performance, procesy SteelSeries (GG, Sonar, Engine, Moments, Prism) działały w tle jak w P01-0. Dowód: `perf-results/p010/results-measure-full-run-1422.json` (kopia pełnego przebiegu).

| ID | Status | Wynik |
|---|---|---|
| H01 stabilny proces | PASS | private/handles/threads STABLE, mediana 64,7 MiB, 240 próbek, nachylenie ogona 0 |
| H02 liniowy wzrost (kontrola wykrywania) | PASS | GROWING 1,004 MiB/min (zadane 1,0), z = 24,5 |
| H03 plateau po rampie | PASS | warm-up 0: WARMUP_THEN_STABLE; warm-up 60 s: STABLE |
| H04 piła alloc/free | PASS | STABLE, amplituda 32,1 MiB |
| H05 wyciek uchwytów | PASS | handles GROWING 20/min (z = 17), po zakończeniu brak pozostałości |
| H10 #1 (1000 ms/180 s, wątki 5 s) | PASS | CPU 0,036% jednego CPU; WS max 6 MiB; **koszt p95 4,306 ms** (margines 0,69 ms); błąd interwału p95 0,38 ms; 168 B/próbkę |
| H10 #2 | PASS | CPU 0,036%; WS 6 MiB; koszt p95 **4,25 ms** (margines 0,75 ms); interwał 0,39 ms |
| H10 #3 | PASS | CPU 0,054%; WS 6 MiB; koszt p95 **4,529 ms** (margines **0,47 ms**); interwał 0,35 ms |
| H10 100 ms (krótki przebieg, wątki wył.) | PASS | CPU 0%; koszt p95 0,262 ms; interwał 0,37 ms — *informacyjnie: wątki wyłączone* |
| H10 1000 ms, wątki wył. (informacyjnie) | PASS | koszt p95 0,243 ms |
| GPUPROBE | PASS | 82 wierszy silników, 6 pamięci, 3 adaptery; typy silników: 3D, Compute, Copy, Cuda, Video Codec 0, Video Decode 1, VideoDecode, VideoEncode, Video JPEG, OFA_0 i inne |
| TESTS | **FAIL w pełnym przebiegu → PASS po poprawce** | patrz niżej |

**Uwagi rzetelnościowe:**
1. **Cel dodatkowy p95 < 3 ms nie został osiągnięty** (4,25–4,53 ms przy wątkach co 5 s; spełniony tylko przy wyłączonych wątkach: 0,24–0,26 ms). Średni koszt próbki to 1,08 ms; p95 wyznaczają odczyty wątków (co piąty tick, ~4,8 ms każdy). Kryterium blokujące (< 5 ms) spełnione, **ale margines jest mały (0,47–0,75 ms)** i zależy od liczby procesów w systemie. Nie jest to „zero ryzyka”.
2. **Nowa wartość CPU (0,036–0,054% jednego CPU)** nie jest porównywalna 1:1 z P01-0 (0,126%): zmienił się build i sposób próbkowania wątków; wyniki P01-0 nie są przenoszone na obecny build.
3. **TESTS:** w pełnym przebiegu Q-16 = FAIL, bo orchestrator szukał nazw testów jako `test <nazwa> ... ok`, a trzy testy modułu `h09_*` mają w wyjściu prefiks modułu (`test stats::tests::h09_… ok`). Testy **przeszły** (73), ale kontrola „brak brakujących testów” słusznie zgłosiła niezgodność. Poprawiono dopasowanie (dopuszcza prefiks modułu — nie osłabia: nadal wymaga **każdej** nazwy i wyniku `ok`) i uruchomiono ponownie **tylko** scenariusz TESTS przez `quality.ps1 -Mode measure -Scenarios TESTS`: PASS, 73 testy, `missing=[]` (`results-measure-20261130-150312.json`). Pełny przebieg nie był powtarzany (budżet czasu), więc w dokumentacji figuruje jako: **pełny przebieg Q-16 FAIL (z przyczyny narzędziowej), po poprawce TESTS PASS; H01–H10 PASS w pełnym przebiegu**.
4. H02 i H05 mają `GROWING` w kolumnie wyniku, bo test sprawdza, że **wykrycie wzrostu działa** (PASS = wzrost poprawnie wykryty).

## 8. Narzędzia łańcucha dostaw (P010R-06)

`cargo-audit` 0.23.0 i `cargo-deny` 0.22.2 w `tools/cargo-tools` (`scripts/install-cargo-tools.ps1`, `cargo install --locked`). Bazy advisory lokalnie w `tools/` (1591 advisory przy ostatnim uruchomieniu). `quality.ps1 -Mode full -Strict`: wyniki w §9. Wymagana poprawka polityki: `unicode-ident` ma licencję `(MIT OR Apache-2.0) AND Unicode-3.0` — dopuszczono `Unicode-3.0` w `deny.toml` **wyłącznie z tego powodu** (ADR 0006); zależność ścieżkowa `capture-poc → measurement-harness` dostała jawną wersję zamiast osłabiać regułę `wildcards = "deny"`.

## 9. Bramki końcowe

`pwsh -File scripts/quality.ps1 -Mode full -Strict` (2026-11-30, kod wyjścia **0**): **PASS=16 FAIL=0 BLOCKED=0 NOT RUN=0 N/A=1** (N/A = Q-16, którego w trybie `full` nie ma z założenia; rzeczywisty wynik pomiarów: §7). Q-00…Q-14 i Q-17 PASS, w tym Q-07/Q-10: **85 testów** (debug i release) w drzewie roboczym — **81 w zacommitowanym stanie** (bez 4 testów niezacommitowanego `capture-poc`), Q-11: 28 plików, 7 z `unsafe`/FFI (111 miejsc) w drzewie roboczym — w zacommitowanym 19 plików, 2 z `unsafe`/FFI (49 miejsc), wszystkie z `SAFETY:` i w inwentarzu, Q-12: 16 pakietów zewnętrznych zarejestrowanych (w zacommitowanym 2: `windows-sys`, `windows-link`), Q-13: cargo audit (1591 advisory) bez podatności, Q-14: cargo deny — advisories/bans/licenses/sources ok.

Dokładnie ten zacommitowany stan (eksport bez kodu P01-A, zacommitowany w kopii weryfikacyjnej) przeszedł `quality.ps1 -Mode full -Strict`: PASS=16 FAIL=0, oraz `check-docs.ps1 -Mode All`: FAIL=0 — zanim został przeniesiony do właściwego repozytorium.

`pwsh -File scripts/test-gates.ps1` (kod wyjścia **0**): **32 przypadki** (P0, N1–N26, D1–D5), **0 odstępstw** — plik `perf-results/gate-negative-tests.json`. Nowe w P01-0R: N14–N26 (zob. [QUALITY_GATES §3.1](../QUALITY_GATES.md)).

Po drodze bramka wykryła realne problemy, naprawione bez osłabiania reguł: (1) clippy `ptr_arg` (`&mut Vec` → `&mut [f64]`); (2) pliki `unsafe` crate'a `capture-poc` niewpisane w inwentarz i brak `SAFETY:` przy `extern "system" fn`; (3) brak `deny(unsafe_code)` w plikach bez `unsafe` — każdy moduł z FFI ma jawne `#![allow(unsafe_code)]`, crate `deny`; (4) `wildcards = "deny"` odrzuciło zależność ścieżkową bez wersji — dodano `version = "0.0.0"`; (5) początkowo brak raportu (Q-01/DOC-01, DOC-03) — pokazał, że bramka dokumentacji wymaga raportu fazy.

## 10. Rozliczenie kryteriów P010R-01…12

Uwaga: numeracja P010R-xx odwzorowuje listę wymagań części A zadania według ich treści (identyfikatory z zadania koordynatora nie były w sesji dostępne jako osobna tabela).

| ID | Kryterium | Status | Dowód |
|---|---|---|---|
| P010R-01 | Brak wyścigu Job Object (start wstrzymany → przypisanie → wznowienie), testy z wstrzykiwaniem błędów | PASS | §4, `tests/process_control.rs` |
| P010R-02 | Metryka wątków na własnym interwale + udokumentowany zapas | PASS | §5, `tests/threads_cadence.rs`, ADR 0005 |
| P010R-03 | Korekty błędów dokumentacji | PASS | P01-0 „Korekta interpretacji”; `grep` — brak „Ryzyko 5 5600H” i „zerowy margines” poza cytatem korekty |
| P010R-04 | Analiza trendów ograniczona (≤ 64 MiB, ≤ 10 s), STABLE ≠ dowód | PASS | §6 |
| P010R-05 | cargo-audit / cargo-deny lokalnie + `deny.toml` | PASS | §8 |
| P010R-06 | Pełna rewalidacja H01–H10 na finalnym buildzie release przez `quality.ps1 -Mode measure` | PASS (z zastrzeżeniem p. 3 §7: TESTS potwierdzone osobnym przebiegiem) | §7 |
| P010R-07 | 3 niezależne przebiegi H10 (1000 ms/180 s) + krótki 100 ms | PASS | §7 |
| P010R-08 | Cel dodatkowy p95 < 3 ms (nieblokujący) | **FAIL (cel nieblokujący niespełniony)** | §7 uwaga 1 |
| P010R-09 | Rozszerzone testy regresji bramek (brak audytora, nieudany wymagany check, niezarejestrowana zależność, złe limity, uszkodzone dane, zły argument pomiaru, exit 0 bez kontroli, brak rzeczywistego wyniku) | PASS | §9: 32 przypadki, 0 odstępstw; pozostawiony proces potomny: PC1–PC8 |
| P010R-10 | `quality.ps1 -Mode full -Strict` kończy się sukcesem | PASS | §9: 16 PASS / 0 FAIL, exit 0 |
| P010R-11 | Budżet aktywnego pomiaru ≤ 45 min | PASS | 40,1 min |
| P010R-12 | Raport + aktualizacja dokumentacji + lokalny commit P01-0/P01-0R za zgodą (bez push, bez binariów/benchmarków/cache/nagrań/sekretów) | PASS | commit 2 `feat(poc): establish validated measurement harness and quality gates` (hash: `git log`); lista plików w raporcie końcowym zadania; prace P01-A pozostały niezacommitowane |

## 11. Ograniczenia i ryzyka P01-0R

- **Mały margines p95 (0,47–0,75 ms)** — wynik zależny od środowiska (liczba procesów, antywirus, SteelSeries). Zalecenie: w pomiarach P01-A używać interwału ≥ 1000 ms z wątkami co 5 s lub wyłączyć wątki (`--threads-interval-ms 0`) tam, gdzie liczba wątków nie jest potrzebna; harness mierzy własny koszt i go raportuje.
- **Test `peak_working_set >= working_set` w `win::tests` bywa niestabilny** (zależność od momentu próbkowania): nie został osłabiony; decyzja o jego zmianie należy do właściciela/koordynatora — zob. [KNOWN_ISSUES](../KNOWN_ISSUES.md).
- Wyścig Job Object nie został odtworzony naturalnie (0/20 w trybie `legacy`); poprawka jest weryfikowana wyłącznie przez wstrzyknięcie opóźnienia.
- `STABLE` nie dowodzi braku wycieku; analiza ma ograniczoną czułość dla bardzo wolnych trendów.
- Konfiguracja środowiska testowego (R-19) — bez zmian.

## 11. Korekta rozliczenia i zamknięcie Q-16 (dopisek datowany 2026-11-30, Task 004)

Decyzja koordynatora po przeglądzie Task 003: implementacja P01-0R zaakceptowana, kontrola P010R-08 wymagała formalnego domknięcia. **Historyczne wyniki powyżej nie zostały zmienione.**

- **Numeracja kryteriów P010R** w §10 była niezgodna z tabelą zadania Task 003; poprawna numeracja i rozliczenie P010R-01…12 są w [raporcie P01-AR §4.1](PHASE_01_P01_AR_CAPTURE_RELIABILITY.md). Cel dodatkowy p95 < 3 ms **nie jest kryterium** P010R-08 i pozostaje niespełniony (informacyjnie).
- **Q-16:** pełny przebieg `measure` z P01-0R zakończył się FAIL z powodu niepoprawnego dopasowania nazw testów (naprawione). Zgodności źródeł z commitem `af45b21` nie można udowodnić (skróty źródeł i `Cargo.lock` z pomiaru różnią się od commita), więc **nie twierdzimy, że wyniki H01–H10 dotyczą finalnych binariów**; orkiestrator zweryfikowano end-to-end na krótkim, jawnie ograniczonym przebiegu `H10S` + `TESTS` (nie jest to ponowny zestaw H01–H10): [raport P01-AR §4.2](PHASE_01_P01_AR_CAPTURE_RELIABILITY.md). Q-16 odrzuca teraz wynik niezwiązany z bieżącymi binariami.
- **L-13:** przyczyna niestabilnej asercji ustalona eksperymentem (współbieżna zmiana working set innego wątku procesu); opis „dwa odczyty” w tym raporcie i w KNOWN_ISSUES był nieścisły (jedno wywołanie API); zob. [P01-AR §4.3](PHASE_01_P01_AR_CAPTURE_RELIABILITY.md).

## 12. Dopisek Task 005 (2026-12-01): rewalidacja H01–H10 na zamrożonym buildzie i status P010R-06/07

Szczegóły i dowody: [raport końcowy §H i §J](PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md). Historyczne wyniki wyżej **nie zostały zmienione**.

- **Powiązanie z kodem i binariami:** pomiar wykonano na zamrożonym buildzie z manifestem (`perf-results/task005/manifest-final.json`: 48 źródeł, `Cargo.lock`, konfiguracja, 6 skryptów, 8 binariów; weryfikacja przed i po: exit 0 / 0; Q-18 PASS), więc brak potwierdzonej zgodności źródeł/binariów z Task 004 został usunięty.
- **P010R-06 (H01–H10 na finalnym buildzie):** **PASS co do wykonania i pochodzenia wyniku** — H01–H05, H10@100 ms, H10 z wyłączonymi wątkami, GPUPROBE i TESTS (76 testów) mają status PASS; wynik związany z hashami (Q-16 „bound”, Q-18).
- **P010R-07 (trzy przebiegi H10 @1000 ms spełniają kryteria):** **FAIL** — p95 kosztu ticku 11,52 / 11,08 / 11,79 ms (wymagane < 5 ms); CPU, working set i błąd interwału mieszczą się w kryteriach. Przyczyna zmierzona: odczyt liczby wątków (p95 12,2–15,5 ms) zależny od stanu systemu (Task 003: 4,8 ms; Task 004: 11,7 ms; Task 005: 12–15 ms); kontrola A/B ze starym harnessem `9bc7493` w tym samym stanie systemu daje ten sam koszt, więc zmiany Task 005 nie spowodowały regresji. Progów nie zmieniono (L-30).
- **P010R-08 (orkiestracja pomiarów):** zaakceptowane przez koordynatora (Task 004); pełny przebieg `-Mode measure` zakończył się rzeczywistym wynikiem z wiązaniem do binariów i kontrolą manifestu (Q-16/Q-18) — bez dodatkowego H10S.
- **P010R-09…12:** bramki końcowe Task 005 — [raport końcowy §K](PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md#k-wyniki-bramek-jakości).
- Cel dodatkowy p95 < 3 ms: nieblokujący; niespełniony w H10@1000 ms ×3, spełniony w H10@100 ms i w przebiegu z wyłączonymi wątkami.
