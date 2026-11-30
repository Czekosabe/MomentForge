# QUALITY_GATES — bramki jakości i warunki przechodzenia dalej

Źródło prawdy dla definicji bramek i statusów. Strategia testów: [TESTING.md](TESTING.md). Wydajność: [PERFORMANCE.md](PERFORMANCE.md).

## 1. Statusy (jedyne dozwolone)

| Status | Znaczenie |
|---|---|
| `PASS` | kontrola **wykonana** i zakończona sukcesem |
| `FAIL` | wykonana i zakończona niepowodzeniem |
| `BLOCKED` | niemożliwa do wykonania z określonego powodu (powód obowiązkowy) |
| `NOT RUN` | niewykonana |
| `N/A` | nie dotyczy obecnego zakresu (uzasadnienie obowiązkowe) |

Reguły: brak testu ≠ PASS · niedostępność narzędzia ≠ PASS (= `BLOCKED`) · nie wyłączamy testów, nie osłabiamy asercji, nie dodajemy pozornych testów · bramka z jakimkolwiek `FAIL` lub nieuzasadnionym `NOT RUN`/`BLOCKED` **nie jest zaliczona** · zaliczenie fazy wymaga zatwierdzenia koordynatora.

## 2. Bramki dokumentacyjne (`scripts/check-docs.ps1`) — dwa jawne zakresy (D-014)

Skrypt rozdziela **kontrole automatyczne** (wykonuje je skrypt) od **kontroli ręcznych** (skrypt sprawdza wyłącznie, czy w [MANUAL_REVIEWS.md](MANUAL_REVIEWS.md) istnieje kompletny zapis: ID, data, wykonawca, wynik, dowód ≥ 80 znaków; nie ocenia jego treści). Wynik jest raportowany osobno, np. „AUTO: executed 8”, „MANUAL: records checked 2” — **nigdy** jako „10/10 automatycznych PASS”. Kod wyjścia: 0 = wszystko wymagane PASS; 1 = FAIL; 2 = BLOCKED/NOT RUN (np. brak wymaganego zapisu ręcznego).

Użycie: `pwsh -File scripts/check-docs.ps1 [-Mode Current|Historical|All] [-Candidate]` (domyślnie `Current`).

### 2.1. Tryb `Historical` — zamrożona bramka Phase 00 (IDs G0-xx)

Sprawdza **stan bazowy Phase 00**, a nie bieżące drzewo robocze: skrypt odczytuje hash baseline commita z `docs/BASELINES.md`, wypakowuje ten commit (`git archive`) do katalogu tymczasowego w `perf-results/` (usuwany w bloku `finally`), a następnie wykonuje kontrole na wypakowanym drzewie. Dzięki temu historyczny wymóg „brak kodu” nie blokuje rozwoju Phase 01 i **nie jest usunięty**. `-Candidate` sprawdza bieżące drzewo jako kandydata na baseline **przed** utworzeniem baseline commita (dozwolone tylko bez commitów i bez zdalnego repo).

| ID | Kontrola | Typ |
|---|---|---|
| G0-01 | Wymagane pliki Phase 00 istnieją (struktura z zadania) | auto |
| G0-02 | Treść merytoryczna (≥ 1200 B; wyjątki: `CHANGELOG.md`, `docs/adr/README.md`), brak markerów pustych szablonów (`TODO`, `TBD`, `FIXME`, `WYPEŁNIJ`, `lorem` — poza blokami kodu) | auto |
| G0-03 | Względne linki Markdown wskazują istniejące pliki **i nagłówki** | auto |
| G0-04 | Logo istnieje, jest PNG, SHA-256 zgodny ze skryptem i [BRANDING.md](BRANDING.md) | auto |
| G0-05 | `.gitignore` chroni nagrania/cache/logi/sekrety i **nie** ignoruje logo ani `docs/` (`git check-ignore`) | auto |
| G0-06 | **Baseline nie zawiera** `*.rs`, `*.toml` ani `Cargo.lock` (historyczny wymóg Phase 00) | auto |
| G0-07 | Baseline jest commitem-korzeniem z uzgodnionym tematem (`docs: establish MomentForge project foundation`); w trybie `-Candidate`: brak commitów i brak zdalnego repo | auto |
| G0-08 | Identyfikatory R-xx / REQ-* / D-xxx użyte w dokumentach są zdefiniowane w rejestrach | auto |
| G0-09 | Brak wymyślonych wyników pomiarów w `PERFORMANCE.md` w stanie bazowym | **ręczna** (zapis w MANUAL_REVIEWS) |
| G0-10 | Zgodność `PROJECT_STATE.md`/`HANDOFF.md`/raportu fazy z rzeczywistością w stanie bazowym | **ręczna** (zapis w MANUAL_REVIEWS) |

### 2.2. Tryb `Current` — reguły obowiązujące przez cały cykl projektu (IDs DOC-xx)

Sprawdza bieżące drzewo robocze. Wymagania aktywne dla całego projektu; ich lista rośnie wraz z projektem (np. po pojawieniu się kodu Rust dochodzą pliki toolchaina, `Cargo.lock`, `quality.ps1`, raport P01-0; po pierwszym commicie — `BASELINES.md`).

| ID | Kontrola | Typ |
|---|---|---|
| DOC-01 | Wymagane pliki (lista Phase 00 + aktywne: `MANUAL_REVIEWS`, `DEPENDENCIES`, `UNSAFE_INVENTORY`; po pojawieniu się kodu: `rust-toolchain.toml`, `Cargo.toml`, `Cargo.lock`, `scripts/quality.ps1`, raport P01-0; po commicie: `BASELINES.md`) | auto |
| DOC-02 | Treść merytoryczna, brak markerów szablonów | auto |
| DOC-03 | Linki i kotwice | auto |
| DOC-04 | Integralność logo (SHA-256) | auto |
| DOC-05 | `.gitignore`: ignoruje nagrania/cache/logi/sekrety i surowe pomiary (`perf-results/`), nie ignoruje logo, docs, `Cargo.lock`, `rust-toolchain.toml`, kodu PoC | auto |
| DOC-06 | **Polityka lokalizacji kodu:** `*.rs` i konfiguracje `.toml` tylko pod `poc/`; w katalogu głównym wyłącznie `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `rustfmt.toml`, `clippy.toml`, `deny.toml`, `.cargo/config.toml` (kod produkcyjny jeszcze niedozwolony) | auto |
| DOC-07 | Brak zdalnego repozytorium; liczba commitów zgodna z linią „Liczba commitów” w `PROJECT_STATE.md` | auto |
| DOC-08 | Identyfikatory R-xx / REQ-* / D-xxx zdefiniowane | auto |
| DOC-M1 | Wyniki w `PERFORMANCE.md` mają ślad dowodowy (ID, data, polecenie, ścieżka danych) i nie zawierają fabrykowanych wartości | **ręczna** |
| DOC-M2 | `PROJECT_STATE.md`/`HANDOFF.md`/raport fazy zgodne z rzeczywistością | **ręczna** |

### 2.3. Kontrole stanu Git: baseline a stan bieżący

Historyczny baseline (G0-07) i bieżący stan repozytorium (DOC-07) to **różne kontrole**. Baseline jest niezmienny (identyfikowany hashem w `docs/BASELINES.md` — plik tworzony po baseline commicie, dlatego nie jest linkowany z dokumentów należących do baseline); bieżący stan musi zgadzać się z `PROJECT_STATE.md`. Nowy commit wymaga aktualizacji linii „Liczba commitów”.

Wyniki wykonania: Phase 00 — [phases/PHASE_00_FOUNDATION.md §Wyniki bramek](phases/PHASE_00_FOUNDATION.md#wyniki-bramek).

## 3. Bramki kodu (docelowe, od Phase 01) — koncepcja `scripts/quality.ps1`

Skrypt **nie jest implementowany w Phase 00** (brak Rust toolchain i kodu — samo napisanie skryptu bez możliwości jego uruchomienia byłoby pozorem weryfikacji). Poniżej specyfikacja do implementacji na początku Phase 01.

```text
scripts/quality.ps1 [-Scope <phase|crate>] [-Profile quick|full|nightly] [-Json <path>]
Kontrakt:
  • każda kontrola wypisuje jedną linię: "<ID> <STATUS> <czas> <polecenie/powód>"
  • na końcu tabela zbiorcza i JSON (opcjonalnie) — bez ukrywania FAIL
  • kod wyjścia: 0 = brak FAIL i brak nieuzasadnionych NOT RUN/BLOCKED w profilu;
                 1 = co najmniej jeden FAIL;  2 = BLOCKED/NOT RUN w kontroli wymaganej
  • brak narzędzia => BLOCKED (nigdy PASS); kontrola poza zakresem => N/A z powodem
  • skrypt nie modyfikuje kodu (poza formatowaniem tylko w trybie -Fix, domyślnie wyłączonym)
```

| ID | Kontrola | Polecenie (docelowo) | Profil | Uwagi |
|---|---|---|---|---|
| Q-01 | Format | `cargo fmt --all -- --check` | quick | |
| Q-02 | Kompilacja | `cargo check --workspace --all-targets --locked` | quick | MSVC |
| Q-03 | Clippy | `cargo clippy --workspace --all-targets --locked -- -D warnings` | quick | zero ostrzeżeń |
| Q-04 | Testy jednostkowe | `cargo nextest run --workspace` lub `cargo test --workspace` | quick | |
| Q-05 | Testy integracyjne | `cargo test --workspace --test '*'` (+ pliki multimedialne) | full | wymaga fixture'ów |
| Q-06 | Regresje | zestaw golden/zachowań z wcześniejszych defektów | full | każdy naprawiony błąd = test |
| Q-07 | Property-based | `proptest` w crate'ach parsujących/czasowych/EDL | full | |
| Q-08 | Fuzzing | `cargo fuzz` dla parserów i planera eksportu | nightly | wsparcie Windows do potwierdzenia |
| Q-09 | Audyt zależności | `cargo audit` (RustSec) | full | wymaga dostępu do bazy advisories |
| Q-10 | Licencje/źródła | `cargo deny check` (licenses, bans, sources, advisories) | full | allow-lista licencji (ADR 0003) |
| Q-11 | Inwentarz `unsafe` | `#![forbid(unsafe_code)]` w domenowych + raport bloków `unsafe` w adapterach, każdy z `SAFETY:` | quick | brak nowych `unsafe` bez ADR |
| Q-12 | Poprawność plików wynikowych | `ffprobe` + weryfikacja (czas, strumienie, rozmiar, brak błędów dekodowania `-xerror`) na artefaktach testów nagrywania/eksportu | full | |
| Q-13 | Obsługa błędów | testy uszkodzonych plików / utraty źródeł / pełnego dysku (symulowane) | full | |
| Q-14 | Wydajność | benchmarki + progi z [PERFORMANCE.md](PERFORMANCE.md) | nightly | pomiar na laptopie referencyjnym; wyniki zapisywane |
| Q-15 | Wycieki | test długotrwały z trendem (metodologia w PERFORMANCE §5) | nightly | |
| Q-16 | Dokumentacja | `scripts/check-docs.ps1` + sprawdzenie, że zmiany kodu aktualizują `CHANGELOG`/`PROJECT_STATE` | quick | |

## 4. Warunki przechodzenia między fazami

Faza N → N+1 wymaga **łącznie**: (1) wszystkie kontrole przypisane fazie mają status PASS albo `N/A`/`BLOCKED` z uzasadnieniem zaakceptowanym przez koordynatora; (2) brak otwartych błędów krytycznych w [KNOWN_ISSUES.md](KNOWN_ISSUES.md); (3) raport fazy + `PROJECT_STATE.md` + `HANDOFF.md` zgodne z rzeczywistością; (4) osobne zadanie zatwierdzone przez właściciela/koordynatora.

## 5. Zakazane praktyki

Wyłączanie/pomijanie testów lub kontroli, `#[ignore]` bez uzasadnienia i wpisu w KNOWN_ISSUES, rozluźnianie asercji/progów w celu „zazielenienia”, `allow(...)` Clippy bez uzasadnienia w kodzie, raportowanie wyników bez uruchomienia.
