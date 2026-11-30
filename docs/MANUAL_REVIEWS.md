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

## Przeglądy historyczne — bramka Phase 00 (zakres: stan bazowy Phase 00)

| ID | Data | Wykonawca | Wynik | Dowód |
|---|---|---|---|---|
| G0-09 | 2026-11-30 | Claude Code (sesja Task 002, protokół startu) | PASS | Odczyt `docs/PERFORMANCE.md`: §7 „Wyniki pomiarów” zawiera wyłącznie zdanie „Brak pomiarów” i szablon wpisu; §3 jawnie oznaczony „PROPOZYCJE”; wyszukanie słowa „wynik” (8 trafień) wykazało tylko opisy metodologii/kryteriów, żadnej wartości zmierzonej. Jedyne liczby techniczne Phase 00 (testy możliwości FFmpeg) znajdują się w `docs/ENVIRONMENT.md` §3.1 i są opisane jako testy syntetyczne, nie wydajność. Brak fabrykowanych wyników. |
| G0-10 | 2026-11-30 | Claude Code (sesja Task 002, protokół startu) | PASS | Porównano `docs/PROJECT_STATE.md`, `docs/HANDOFF.md` i raport fazy z rzeczywistością poleceniami: `git branch --show-current` = `main`; `git log` = „no commits yet” (zgodnie z deklaracją 0 commitów); `git remote -v` = pusto; `git status --short` = 8 wpisów niezaśledzonych (`.gitignore`, `AGENTS.md`, `CHANGELOG.md`, `CLAUDE.md`, `README.md`, `assets/`, `docs/`, `scripts/`); brak `*.rs`/`*.toml`; `rustc`/`cargo`/`rustup` brak w PATH i brak `~/.cargo`, `~/.rustup` (zgodnie z deklaracją „brak Rust”); SHA-256 logo = `DCB6871F…DBD9` (zgodny); `scripts/check-docs.ps1` = `PASS=8 FAIL=0 NOT RUN=2`, kod 0; brak procesów `ffmpeg`/`rust`/`cargo`. Rozbieżności: brak. |
