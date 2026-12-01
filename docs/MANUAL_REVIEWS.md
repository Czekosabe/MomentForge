# MANUAL_REVIEWS — zapisy ręcznych kontroli jakości

Źródło prawdy dla kontroli, których nie da się w pełni zautomatyzować. Ręczna kontrola jest zaliczona **tylko** jeśli istnieje wpis z: identyfikatorem, datą, wykonawcą, dowodem (polecenie/plik/numer linii), wynikiem i uwagami. `scripts/check-docs.ps1` weryfikuje obecność i kompletność wpisu (nie ocenia jego treści) i raportuje ręczne kontrole **osobno** od automatycznych. Statusy: [QUALITY_GATES.md](QUALITY_GATES.md#1-statusy-jedyne-dozwolone).

Format wiersza: `| ID | data | wykonawca | wynik | dowód |` — wynik: `PASS` / `FAIL` / `BLOCKED`. Nowy przegląd = nowy wiersz (stare zostają jako historia; obowiązuje najnowszy wiersz danego ID w danym zakresie).

## Przeglądy bieżące — reguły aktualne przez cały projekt (tryb `Current`)

| ID | Data | Wykonawca | Wynik | Dowód |
|---|---|---|---|---|
| DOC-M1 | 2026-11-30 | Claude Code (Task 002, koniec P01-0) | PASS | Przegląd `docs/PERFORMANCE.md` §7.1 i raportu P01-0 §5–§7: każda zapisana wartość ma ślad dowodowy (ID scenariusza, data, katalog przebiegu `perf-results/p010/<id>-*`, plik `results-run1.json` / `results-run2-h10.json` / `results-run2-h01.json`). Skryptem porównano 9 kluczowych liczb z dokumentu z plikami JSON z pomiarów (1,004 MiB/min; 20,00/min; 32,2 MiB; 0,154%; 10,6 ms; 0,126%; 4,89 ms; 0,383%; 64,7 MiB) — wszystkie zgodne; katalogi dowodowe istnieją (h01×2, h02, h03, h04, h05, h10o1000×2, h10o100×2, h10i×4). Niepowodzenie H10 (przebieg 1) i BLOCKED scenariusza GPU są jawnie opisane (nie ukryte). Wyniki harnessu opisane wyłącznie jako dotyczące procesów testowych; brak wartości dla aplikacji MomentForge. Brak fabrykowanych wyników. |
| DOC-M2 | 2026-11-30 | Claude Code (Task 002, koniec P01-0) | PASS | Porównano `PROJECT_STATE.md`, `HANDOFF.md` i raport P01-0 z rzeczywistością: `git branch` = `main`; `git rev-list --count HEAD` = 1 (deklaracja 1); `git remote` = brak; `git status --short` = 13 zmodyfikowanych i 11 nowych wpisów (kod `poc/`, skrypty, dokumentacja P01-0 — zgodnie z deklaracją „niezacommitowane”); `rustc -V` = 1.100.1 (20ddd0171) zgodnie z `rust-toolchain.toml`; `cargo test --workspace --locked` = 59 testów (deklaracja 59); SHA-256 logo `DCB6871F…` zgodny; brak procesów `mf-target`/`mf-harness`; PATH użytkownika bez wpisu `.cargo`; `rustup default` = „no default toolchain is configured” (zgodnie z deklaracją). Rozbieżności: brak. |

Aktualizacja DOC-M2 po ostatnich edycjach dokumentacji (nowszy wiersz tej samej daty obowiązuje):

| ID | Data | Wykonawca | Wynik | Dowód |
|---|---|---|---|---|
| DOC-M2 | 2026-11-30 | Claude Code (Task 002, kontrola końcowa po ostatnich edycjach) | PASS | Ponownie porównano stan z dokumentami po zakończeniu wszystkich edycji: `git branch` = `main`; commitów 1 (deklaracja 1); brak zdalnych; `git status --short` = 27 wpisów (16 zmodyfikowanych plików dokumentacji/skryptów + 11 nowych: `Cargo.lock`, `Cargo.toml`, `clippy.toml`, `docs/BASELINES.md`, raport P01-0, `poc/`, `rust-toolchain.toml`, `scripts/{env,quality,run-p010-measurements,test-gates}.ps1`); `scripts/quality.ps1 -Mode full` = exit 0 (14 PASS, 2 advisory BLOCKED) i `-Strict` = exit 2; 59 testów; brak procesów testowych; `target/gatetest`, `perf-results/bench` i pliki sesji (instalator rustup, pliki wideo testów FFmpeg) usunięte; logo `DCB6871F…` zgodne. Rozbieżności względem PROJECT_STATE/HANDOFF/raportu: brak. |

Aktualizacja po Task 003 (P01-0R) — nowsze wiersze obowiązują:

| ID | Data | Wykonawca | Wynik | Dowód |
|---|---|---|---|---|
| DOC-M1 | 2026-11-30 | Claude Code (Task 003, koniec P01-0R) | PASS | Przegląd `docs/PERFORMANCE.md` §7.2 i raportu P01-0R §4–§7: każda wartość ma ślad dowodowy (plik `perf-results/p010/results-measure-full-run-1422.json`, `results-measure-20261130-150312.json`, wynik `cargo test` dla PC/analysis/threads); wyniki P01-0 niezmienione, korekty opisu oznaczone; brak wymyślonych liczb (liczby przepisane z plików wyników i wyjść poleceń). |
| DOC-M2 | 2026-11-30 | Claude Code (Task 003, koniec P01-0R) | PASS | Porównano `PROJECT_STATE.md`, `HANDOFF.md` i raport P01-0R z rzeczywistością po commicie 2: `git branch` = `main`; `git rev-list --count HEAD` = 2 (deklaracja 2); `git remote` = brak; niezacommitowane zostały wyłącznie prace P01-A (`poc/capture-poc`, `scripts/run-p01a.ps1`, wpis w `Cargo.toml`/`Cargo.lock`) — zgodnie z deklaracją. |

Aktualizacja po P01-A (koniec Task 003) — najnowsze wiersze obowiązują:

| ID | Data | Wykonawca | Wynik | Dowód |
|---|---|---|---|---|
| DOC-M1 | 2026-11-30 | Claude Code (Task 003, koniec P01-A) | PASS | Przegląd `docs/PERFORMANCE.md` §7.3 i raportu P01-A §5–§8: każda wartość przepisana z plików `perf-results/p01a/results-final-*.json`, `results-p01a-a05-third.json`, wyjść `leakprobe` i `inventory`; wartości z pierwszych przebiegów (FAIL) wskazane jako historia; pominięte/niezmierzone elementy oznaczone `NIEZWERYFIKOWANE`/`UNVERIFIED`; liczby WS/pamięci sprawdzone z danymi źródłowymi i poprawione (WS 20,9–25,5 MiB). |
| DOC-M2 | 2026-11-30 | Claude Code (Task 003, koniec P01-A) | PASS | Porównano `PROJECT_STATE.md`, `HANDOFF.md` i raporty z rzeczywistością: `git branch` = `main`; `git rev-list --count HEAD` = 2 (deklaracja 2); brak zdalnych; niezacommitowane: `poc/capture-poc`, `scripts/run-p01a.ps1`, `Cargo.toml`/`Cargo.lock`, dokumentacja P01-A — zgodnie z deklaracją; brak procesów `mf-*`; logo bez zmian (Q-03). |

## Przeglądy historyczne — bramka Phase 00 (zakres: stan bazowy Phase 00)

| ID | Data | Wykonawca | Wynik | Dowód |
|---|---|---|---|---|
| G0-09 | 2026-11-30 | Claude Code (sesja Task 002, protokół startu) | PASS | Odczyt `docs/PERFORMANCE.md`: §7 „Wyniki pomiarów” zawiera wyłącznie zdanie „Brak pomiarów” i szablon wpisu; §3 jawnie oznaczony „PROPOZYCJE”; wyszukanie słowa „wynik” (8 trafień) wykazało tylko opisy metodologii/kryteriów, żadnej wartości zmierzonej. Jedyne liczby techniczne Phase 00 (testy możliwości FFmpeg) znajdują się w `docs/ENVIRONMENT.md` §3.1 i są opisane jako testy syntetyczne, nie wydajność. Brak fabrykowanych wyników. |
| G0-10 | 2026-11-30 | Claude Code (sesja Task 002, protokół startu) | PASS | Porównano `docs/PROJECT_STATE.md`, `docs/HANDOFF.md` i raport fazy z rzeczywistością poleceniami: `git branch --show-current` = `main`; `git log` = „no commits yet” (zgodnie z deklaracją 0 commitów); `git remote -v` = pusto; `git status --short` = 8 wpisów niezaśledzonych (`.gitignore`, `AGENTS.md`, `CHANGELOG.md`, `CLAUDE.md`, `README.md`, `assets/`, `docs/`, `scripts/`); brak `*.rs`/`*.toml`; `rustc`/`cargo`/`rustup` brak w PATH i brak `~/.cargo`, `~/.rustup` (zgodnie z deklaracją „brak Rust”); SHA-256 logo = `DCB6871F…DBD9` (zgodny); `scripts/check-docs.ps1` = `PASS=8 FAIL=0 NOT RUN=2`, kod 0; brak procesów `ffmpeg`/`rust`/`cargo`. Rozbieżności: brak. |

## Zapisy przeglądu — Task 004 (koniec P01-AR)

| ID | Data | Recenzent | Wynik | Zakres i dowody |
|---|---|---|---|---|
| DOC-M1 | 2026-11-30 | Claude Code (Task 004, koniec P01-AR) | PASS | Przegląd `docs/PERFORMANCE.md` §7.4 i raportu P01-AR §4–§13: każda liczba pochodzi z `perf-results/p01ar/results-p01ar-final-1.json` / `results-p01ar-final-confirm.json` / `perf-results/task004/leak/*.json` / `ws-anomaly-*.json` / `same-item-supp/*.json` albo z wyjścia testów; wartości historyczne (P01-A/P01-0R) niezmienione, korekty oznaczone dopiskami datowanymi; FAIL (A04R, A07R same-item, A11R) i ograniczenia (binaria sprzed formatowania, brak odtworzenia recyklingu HWND, mechanizmy niezweryfikowane) opisane wprost. Przegląd ręczny, nie niezależny. |
| DOC-M2 | 2026-11-30 | Claude Code (Task 004, koniec P01-AR) | PASS | Porównano `PROJECT_STATE.md`, `HANDOFF.md` i raport P01-AR z rzeczywistością: gałąź `main`, brak zdalnych, logo `DCB6871F…` bez zmian, brak procesów `mf-*`, `quality.ps1 -Mode full -Strict` exit 0 (119 testów), `test-gates.ps1` 44/0, `check-docs.ps1` exit 0; stan Git opisany zgodnie z commitem P01-AR. Incydent usunięcia 3 plików aliasem `rd` opisany w raporcie §16 (pliki odtworzone, hash zgodny z manifestem). |

## Zapisy przeglądu — Task 005 (koniec zadania)

| ID | Data | Recenzent | Wynik | Zakres i dowody |
|---|---|---|---|---|
| DOC-M1 | 2026-12-01 | Claude Code (Task 005, koniec zadania) | PASS | Przegląd `docs/PERFORMANCE.md` §7.5 i raportu końcowego `docs/phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md` §E–§J: każda liczba przepisana z `perf-results/task005/results-task005-final.json`, `perf-results/task005/a12/results-a12.json`, `perf-results/p010/results-measure-20261201-091714.json`, `perf-results/task005/ab-harness/*/summary.json` (kontrola A/B), `a04r2-*/a04r2.json` i `a07r2a-*/run{1,2}.json`; dla liczby „3645” sprawdzono `perf-results/p01ar/a04r-201812/cap.json` (delivered 10801, unique 7156, duplicates 3645; new 7209, repeated 3592). Brak wartości wymyślonych; wyniki FAIL (A04R2, H10@1000 ms ×3) i NOT RUN (A10F) wpisane bez zmiany kryteriów. |
| DOC-M2 | 2026-12-01 | Claude Code (Task 005, koniec zadania) | PASS | Porównano `PROJECT_STATE.md`, `HANDOFF.md` i raport końcowy z rzeczywistością: gałąź `main`, 3 commity (`git rev-list --count HEAD` = 3), brak zdalnych, `git status` = 44 wpisy niezacommitowane (brak commita w Task 005), logo `DCB6871F…` bez zmian, brak procesów `mf-*`, manifest `task005-final-1` zweryfikowany przed i po pomiarach (exit 0/0), `quality.ps1 -Mode full -Strict` i `test-gates.ps1` — wyniki w raporcie §K. |
