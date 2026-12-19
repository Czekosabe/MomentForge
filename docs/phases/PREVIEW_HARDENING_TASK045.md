# Task 045 — izolacja testów i utwardzenie podglądu okna (raport fazy)

Data: 2026-12-19. Polecenie koordynatora „Tasks 045–048”, D-302/D-303. Budżet `work` 5 000 s, `final` 5 500 s, księga `task045`. Decyzja: D-307. ADR 0073 (PROPONOWANY, uzupełniony o tożsamość źródła).

## 1. Dostarczono

| Element | Co | Dowód |
|---|---|---|
| L-313 `TestDir` | `alloc_new_dir`: atomowe `create_dir`, istniejący katalog nigdy nie jest przejmowany ani dotykany, co najwyżej 64 prób, błąd inny niż „istnieje” kończy próbę; nazwa zawiera PID, licznik i składnik czasowy | `crates/library/tests/testdir.rs` (6 testów), `organize` 20/20 |
| Tożsamość źródła podglądu (REQ-PRV-04, L-252) | `PreviewTarget { hwnd, pid, created, facts }`; czysta funkcja `judge` → `Confirmed`/`Mismatch`/`Unconfirmed`; kontroler sprawdza tożsamość przed rejestracją, **tuż po** rejestracji (wyścig) i przy każdej klatce; `Mismatch` → „źródło zamknięte”, `Unconfirmed` → nowy powód `Unconfirmed` (`rec.preview.unconfirmed`) | 9 testów `identity`, 8 testów kontrolera, 1 test na prawdziwym DWM |
| Koszt (L-310) | skrypt `scripts/measure-preview-cost.ps1` z walidacją przyrządu i planem zamrożonym przed serią (`perf-results/task045/cost/PLAN.md`, SHA-256 `79296b3d…2261`) | sekcja 2 |
| Geometria | czysta funkcja `preview_hidden(...)` i 6 testów: widoczny, przewinięty/przycięty, popup, zakrycie w 5 punktach, zmiana rozmiaru, symulowane DPI 1,0/1,25/1,5/2,0 | `library-app` 114 + 5 testów |
| Hover (REQ-PRV-03) | **niewdrożony** (decyzja w D-307) | L-311 |

## 2. Wyniki pomiaru kosztu (3 powtórzenia, 18 okien bazowych B; okno 15 s)

Przyrząd: liczniki `\Process V2(...)`, `\GPU Engine(...)` przez `Get-Counter`. Walidacja: V1 (palnik CPU) licznik 95,9–98,2 % vs bezpośrednio 96,7–98,3 % — PASS; V2 (silniki GPU `dwm.exe`) — PASS. Układ ABA (B, A, B, S, B, W, B, M, B, C, B), różnice względem sąsiednich B.

| Warunek | CPU aplikacji Δ (pp rdzenia) | CPU `dwm.exe` Δ (pp) | opóźnienie UI mediana / p95 maks. (ms) |
|---|---|---|---|
| B (bez podglądu), poziom bazowy | 0,154 % | 0,594 % (sd 0,412) | 3,85 |
| A okno animowane | −0,171 | +0,051 (w szumie) | 3,85 / 4,3 |
| S okno statyczne | +0,017 | −0,102 | — |
| W częste zmiany wyboru | +0,343 | −0,308 | 4,15 / 5,6 |
| M minimalizacja/przywrócenie | +0,138 | +0,945 | — |
| C panel zamknięty | −0,086 | +0,310 | — |

Zasoby: obiekty USER aplikacji 45 → 46 na przebieg (≤ 2), GDI bez zmian (25), uchwyty 1370/1377 → 1363, pamięć prywatna +4 MiB od pierwszego do ostatniego B. GPU (informacyjnie): `dwm.exe` 3D ≈ 1,57 % (B), 1,66 % (A), 2,10 % (M); aplikacja bliska zeru.

Interpretacja: koszt jednej miniatury mieści się w szumie pomiaru (przedział różnic obejmuje zero). Wzrost `dwm.exe` w M przypisano animacji minimalizacji/przywracania okna systemu — **nie wykonano** kontroli „minimalizacja bez wybranego okna”, więc ta atrybucja jest hipotezą, nie wynikiem.

Kryteria planu: K-C1…K-C4 PASS; K-C5 PASS dla A i M, **NOT RUN dla C** (brak obserwowalnego zdarzenia dla zamkniętego panelu). **NOT RUN z założenia planu:** wpływ aktywnego nagrywania, czas klatki UI (jest tylko pośrednik: opóźnienie UIA), wygląd miniatury (odczyt ekranu = przechwycenie pulpitu, brak autoryzacji), rzeczywista zmiana skali systemu.

## 3. Wyniki testów

| Kontrola | Wynik |
|---|---|
| `cargo test -p window-preview` | PASS (40 jednostkowych + 2 na prawdziwym DWM) |
| `cargo test -p library --test testdir --test organize` | PASS (6/6, 20/20) |
| `cargo test -p library-app -p localization -p window-preview` | PASS |
| clippy `-D warnings` (4 crate'y) | czysto |
| Mutanty tożsamości M1–M5 (bez porównania czasu utworzenia; tolerowany nieczytelny właściciel; brak ponownego sprawdzenia po rejestracji; Unconfirmed jak Confirmed; niepełny wybór dopuszczony) | 5/5 wykryte (`perf-results/task045/logs/mutants-identity.txt`) |
| Mutant „stary przydział `TestDir`” | wykryty (adoptuje pozostałość) |
| Selektor `measure-ui-picker.ps1 -Part picker -Generation dev`, PL i EN | 260/260 PASS każdy |

## 4. Odstępstwa i uczciwe uwagi

- **Przyczyna historyczna L-313 nie jest rozstrzygnięta.** Potwierdzono mechanizm (stary kod przejmuje istniejący katalog z bazą SQLite; 1 975 pozostałości w `target/tmp`, część z powtórzonymi PID); nie zapisano PID-u nieudanego przebiegu z commita 39, więc nie twierdzimy, że to była przyczyna tamtego FAIL-a.
- Pierwsza seria kosztu (jeden przebieg ≈ 520 s) przerwała się po 400 s: stały limit żywotności `mf-capwin` (400 s), błąd planowania. Log zachowany (`series-1-INVALID-fixture-cap-400s.log`), seria powtórzona jako trzy pojedyncze powtórzenia.
- L-252 pozostaje jako ryzyko szczątkowe: to samo okno (ten sam proces, ta sama klasa, ten sam HWND) odtworzone między dwoma sprawdzeniami nie da się wykluczyć; w praktyce okno z tym samym uchwytem i tym samym czasem utworzenia procesu to to samo źródło w rozumieniu systemu. **Nie twierdzimy** bezwarunkowej gwarancji tożsamości HWND.
- Pierwszy przebieg `test-gates` przerwałem własnym błędem (drugie uruchomienie obok pierwszego, L-315); zatrzymano wyłącznie własne procesy po PID, log zachowano, wykonano jeden czysty przebieg: 167 przypadków, 0 niezgodnych.
- Hover: zaprojektowany (400 ms, wyłączalny, domyślnie wyłączony, jedna miniatura), niewdrożony — priorytetem jest Instant Replay; brak wdrożenia nie blokuje zadań 046–048.

## 4a. Niezależny przegląd kodu (skill `code-review`, poziom medium; 4 uwagi)

| # | Uwaga | Ocena | Działanie |
|---|---|---|---|
| 1 | Sprawdzenie tożsamości przy każdej klatce otwiera proces 2–3 razy (czas utworzenia, ścieżka obrazu) i alokuje 64 KB | zasadna | token obrazu jest pamiętany dla ostatniego procesu (klucz: PID + czas utworzenia; bez czytelnego czasu — bez pamięci podręcznej); dostawca faktów dostaje już odczytany `process_start`. **Seria kosztu została wykonana przed tą zmianą**; poprawka zmniejsza koszt, serii nie powtórzono (zakres „w szumie” nie wymagał tego) |
| 2 | Nieczytelny fakt tuż po rejestracji → cykl rejestracja/zwolnienie na każdej klatce (migotanie) | zasadna (drobna) | po `Unconfirmed` po rejestracji kontroler czeka `RETRY_HOLD_FRAMES` (6) klatek; test `an_intermittently_unreadable_fact_…` |
| 3 | Test „historyczne zachowanie” sprawdza tylko lokalną kopię starego przydziału | częściowo zasadna | to demonstracja objawu, nie straż kodu produkcyjnego; opisane w komentarzu, straż to pozostałe testy wywołujące `alloc_new_dir` |
| 4 | Test twardego błędu zależy od nazwy odrzucanej tylko przez Windows | zasadna | błąd wymuszony brakującym katalogiem pośrednim (`create_dir` nie jest rekurencyjne) — przenośnie |

## 5. Retrospektywa (≤ 10 linii)

1. Plan serii pomiarowej trzeba zestawić z limitami fixtur przed pierwszym uruchomieniem (limit 400 s kosztował jedną nieudaną serię).
2. Wynik „w szumie” jest wynikiem dopiero po policzeniu szumu: osiemnaście okien bazowych dało sd 0,41 pp, co ustaliło próg interpretacji.
3. Atrybucja efektu bez grupy kontrolnej (M) pozostaje hipotezą; zapisano ją tak.
4. Czysta funkcja decyzyjna (`judge`, `preview_hidden`) pozwoliła przetestować przypadki, których nie da się wywołać na prawdziwym systemie bez przechwytywania pulpitu.
5. Testy równoległe na prawdziwym DWM wymagały `Mutex` z powodu wspólnego licznika zasobów; należy to uwzględnić w kolejnych testach integracyjnych.
