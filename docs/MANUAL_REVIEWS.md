# MANUAL_REVIEWS — zapisy ręcznych kontroli jakości

Źródło prawdy dla kontroli, których nie da się w pełni zautomatyzować. Ręczna kontrola jest zaliczona **tylko** jeśli istnieje wpis z: identyfikatorem, datą, wykonawcą, dowodem (polecenie/plik/numer linii), wynikiem i uwagami. `scripts/check-docs.ps1` weryfikuje obecność i kompletność wpisu (nie ocenia jego treści) i raportuje ręczne kontrole **osobno** od automatycznych. Statusy: [QUALITY_GATES.md](QUALITY_GATES.md#1-statusy-jedyne-dozwolone).

Format wiersza: `| ID | data | wykonawca | wynik | dowód |` — wynik: `PASS` / `FAIL` / `BLOCKED`. Nowy przegląd = nowy wiersz (stare zostają jako historia; obowiązuje najnowszy wiersz danego ID w danym zakresie).

## Przeglądy historyczne — bramka Phase 00 (zakres: stan bazowy Phase 00)

| ID | Data | Wykonawca | Wynik | Dowód |
|---|---|---|---|---|
| G0-09 | 2026-11-30 | Claude Code (sesja Task 002, protokół startu) | PASS | Odczyt `docs/PERFORMANCE.md`: §7 „Wyniki pomiarów” zawiera wyłącznie zdanie „Brak pomiarów” i szablon wpisu; §3 jawnie oznaczony „PROPOZYCJE”; wyszukanie słowa „wynik” (8 trafień) wykazało tylko opisy metodologii/kryteriów, żadnej wartości zmierzonej. Jedyne liczby techniczne Phase 00 (testy możliwości FFmpeg) znajdują się w `docs/ENVIRONMENT.md` §3.1 i są opisane jako testy syntetyczne, nie wydajność. Brak fabrykowanych wyników. |
| G0-10 | 2026-11-30 | Claude Code (sesja Task 002, protokół startu) | PASS | Porównano `docs/PROJECT_STATE.md`, `docs/HANDOFF.md` i raport fazy z rzeczywistością poleceniami: `git branch --show-current` = `main`; `git log` = „no commits yet” (zgodnie z deklaracją 0 commitów); `git remote -v` = pusto; `git status --short` = 8 wpisów niezaśledzonych (`.gitignore`, `AGENTS.md`, `CHANGELOG.md`, `CLAUDE.md`, `README.md`, `assets/`, `docs/`, `scripts/`); brak `*.rs`/`*.toml`; `rustc`/`cargo`/`rustup` brak w PATH i brak `~/.cargo`, `~/.rustup` (zgodnie z deklaracją „brak Rust”); SHA-256 logo = `DCB6871F…DBD9` (zgodny); `scripts/check-docs.ps1` = `PASS=8 FAIL=0 NOT RUN=2`, kod 0; brak procesów `ffmpeg`/`rust`/`cargo`. Rozbieżności: brak. |
