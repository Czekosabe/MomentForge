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
| DOC-07 | Brak **nieautoryzowanego** zdalnego repozytorium (jedyny dozwolony: `origin` = `https://github.com/Czekosabe/MomentForge.git`, Task 009); liczba commitów zgodna z linią „Liczba commitów” w `PROJECT_STATE.md` | auto |
| DOC-08 | Identyfikatory R-xx / REQ-* / D-xxx zdefiniowane | auto |
| DOC-09 | Spójność `PROJECT_STATE.md`: brak sklejonych akapitów, wiersz „Ostatnie zakończone zadanie” i linia „Ostatnia aktualizacja” wskazują to samo najnowsze zadanie (`scripts/mf-docs-guard.ps1`; DG-1…DG-6) | auto |
| DOC-10 | Integralność struktury wiedzy (D-232, ADR 0064; `scripts/mf-docs-integrity.ps1`): archiwum `docs/archive/` niezmienione (SHA-256 całych plików i każdego wiersza z `manifest.json`; ścieżki wyłącznie w `docs/archive/`), każdy zarchiwizowany ID ma w rejestrze wiersz indeksu z odnośnikiem do właściwego pliku, każdy wiersz indeksu ma wpis w manifeście (A5), pełny zbiór D/L/R sprzed migracji nadal zdefiniowany, bez duplikatów i luk numeracji D/L, obowiązkowe zabezpieczenia instrukcji i procedur obecne (lista w skrypcie; wiersze tabeli `AGENTS.md` §2a sprawdzane pojedynczo). Pliki dosłowne z `manifest.files` nie są źródłem odnośników dla DOC-03 (D-237). Testy negatywne DI-1…DI-16, N6A | auto |
| DOC-M1 | Wyniki w `PERFORMANCE.md` mają ślad dowodowy (ID, data, polecenie, ścieżka danych) i nie zawierają fabrykowanych wartości | **ręczna** |
| DOC-M2 | `PROJECT_STATE.md`/`HANDOFF.md`/raport fazy zgodne z rzeczywistością | **ręczna** |

### 2.3. Kontrole stanu Git: baseline a stan bieżący

Historyczny baseline (G0-07) i bieżący stan repozytorium (DOC-07) to **różne kontrole**. Baseline jest niezmienny (identyfikowany hashem w `docs/BASELINES.md` — plik tworzony po baseline commicie, dlatego nie jest linkowany z dokumentów należących do baseline); bieżący stan musi zgadzać się z `PROJECT_STATE.md`. Nowy commit wymaga aktualizacji linii „Liczba commitów”.

Wyniki wykonania: Phase 00 — [phases/PHASE_00_FOUNDATION.md §Wyniki bramek](phases/PHASE_00_FOUNDATION.md#wyniki-bramek).

## 3. Bramka kodu — `scripts/quality.ps1` (Quality Gate v1, zaimplementowana w P01-0)

```text
pwsh -File scripts/quality.ps1 [-Mode quick|full|measure] [-Strict] [-Skip <ids>] [-Only <ids>] [-Json <path>] [-ToolsDir <dir>] [-Scenarios H01,H02,...]
```

Kontrakt (zaimplementowany i przetestowany testami negatywnymi — [raport P01-0](phases/PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md)):

- każda kontrola wypisuje: `[ID] STATUS czas nazwa - szczegóły`; na końcu `SUMMARY` z liczbą każdego statusu;
- statusy tylko: `PASS`, `FAIL`, `BLOCKED`, `NOT RUN`, `N/A`; brak narzędzia = `BLOCKED` (nigdy `PASS`); `cargo test`, który uruchomił 0 testów = `FAIL`;
- kod wyjścia: **0** = każda *wymagana* kontrola trybu jest `PASS`; **1** = co najmniej jeden `FAIL`; **2** = brak `FAIL`, ale wymagana kontrola jest `BLOCKED`/`NOT RUN`;
- od Task 003 `cargo-audit` i `cargo-deny` (zainstalowane lokalnie w `tools/cargo-tools`, [DEPENDENCIES.md](DEPENDENCIES.md)) są kontrolami **wymaganymi** w trybie `full`; brak narzędzia = `BLOCKED` i kod 2; bramka **niczego nie instaluje**; zero wykonanych kontroli (np. nieznane `-Only`) = kod 2, nie „zielone”;
- `-Skip` oznacza kontrolę jako `NOT RUN` (wymagana → kod 2); `-Only` to wygoda deweloperska (pozostałe `N/A (not selected)`) — **końcowa bramka zadania jest zawsze uruchamiana bez `-Only`**;
- skrypt niczego nie instaluje i nie modyfikuje plików źródłowych.

Tryby: **quick** (domyślny; deterministyczny i szybki) · **full** (quick + bramka historyczna + build/testy release + narzędzia łańcucha dostaw) · **measure** (długie scenariusze pomiarowe `scripts/run-p010-measurements.ps1`, ok. 40 min aktywnego pomiaru — nigdy w quick/full; wyniki zapisywane pod unikalną nazwą z datą, bez nadpisywania wcześniejszych dowodów).

| ID | Kontrola | Polecenie | Tryby | Wymagana |
|---|---|---|---|---|
| Q-00 | Toolchain obecny, **dokładnie** zgodny z `rust-toolchain.toml` (wersja nie może być kanałem typu `stable`) | `rustc -V` | quick, full, measure | tak |
| Q-01 | Bramka dokumentacyjna — reguły aktualne | `scripts/check-docs.ps1 -Mode Current` | quick, full | tak |
| Q-02 | Bramka dokumentacyjna — baseline Phase 00 (historyczna) | `scripts/check-docs.ps1 -Mode Historical` | full | tak |
| Q-03 | Integralność logo | SHA-256 | quick, full, measure | tak |
| Q-04 | Konfiguracja Cargo: `Cargo.lock` istnieje, aktualny i nieignorowany; metadane workspace poprawne | `cargo metadata --locked --no-deps` | quick, full | tak |
| Q-05 | Formatowanie | `cargo fmt --all -- --check` | quick, full | tak |
| Q-06 | Clippy (polityka `-D warnings`, `undocumented_unsafe_blocks`, `unwrap_used`) | `cargo clippy --workspace --all-targets --locked -- -D warnings` | quick, full | tak |
| Q-07 | Testy (jednostkowe H09, integracyjne, end-to-end harnessu H06–H08), debug | `cargo test --workspace --locked` | quick, full | tak |
| Q-08 | Build debug | `cargo build --workspace --locked` | quick, full | tak |
| Q-09 | Build release | `cargo build --workspace --release --locked` | full | tak |
| Q-10 | Testy release | `cargo test --workspace --release --locked` | full | tak |
| Q-11 | Inwentarz `unsafe`/FFI: `SAFETY:` przy każdym bloku, pliki z `unsafe` wymienione w [UNSAFE_INVENTORY.md](UNSAFE_INVENTORY.md), pozostałe pliki wejściowe z `forbid/deny(unsafe_code)` | skan `poc/**/*.rs` | quick, full | tak |
| Q-12 | Rejestr zależności: każdy pakiet zewnętrzny z `Cargo.lock` ma wiersz (wersja + licencja) w [DEPENDENCIES.md](DEPENDENCIES.md) | `Cargo.lock` vs dokument | quick, full | tak |
| Q-13 | Podatności zależności | `cargo audit` (baza `tools/advisory-db`) | full | **tak** (brak narzędzia → `BLOCKED`, kod 2) |
| Q-14 | Licencje/zakazy/źródła/podatności wg `deny.toml` | `cargo deny check` | full | **tak** (brak narzędzia → `BLOCKED`, kod 2) |
| Q-16 | Długie pomiary H01–H05, H10, GPUPROBE, TESTS — wymagane **rzeczywiste** wyniki (plik wyników musi istnieć i zawierać wykonane scenariusze; niepoprawny argument `-Scenarios` = `FAIL`) | `scripts/run-p010-measurements.ps1` | measure | tak |
| Q-20 | **Brak zdalnej automatyzacji w drzewie** (Task 009): żadnych plików `.github/workflows/`, `.github/actions/`, botów aktualizacji (`dependabot`, `renovate`) ani konfiguracji zewnętrznego CI (GitLab CI, CircleCI, Azure Pipelines, Jenkins, Travis, AppVeyor, Drone, Buildkite) w drzewie roboczym ani w indeksie Git | `scripts/check-no-workflows.ps1` | quick, full, measure | tak |
| Q-17 | Brak pozostawionych procesów testowych (`mf-target`, `mf-harness`, `mf-source`, `mf-capture`, `mf-worker`, `mf-supervisor`, `mf-fake-worker`) — poszerzone w Task 005 | `Get-Process` | quick, full, measure | tak |
| Q-18 | **Manifest pomiarowy** (Task 005): źródła `poc/**/*.rs`+`Cargo.toml`, `Cargo.lock`, konfiguracja Cargo/toolchaina/lintów, skrypty pomiarowe (zawierają kryteria) i **wszystkie** uruchamiane binaria (harness, target, source, capture, worker, supervisor) mają po pomiarze te same SHA-256 co w manifeście; brak wymaganego komponentu w manifeście = `BLOCKED`; brak `-ManifestPath` w trybie `measure` = `BLOCKED` | `scripts/measure-manifest.ps1 -Action Verify` (opcja `-ManifestPath` bramki) | measure | tak |

**Kontrole docelowe jeszcze niezaimplementowane** (powstaną wraz z odpowiednim kodem/narzędziami): testy regresyjne i property-based dla kodu produkcyjnego, fuzzing parserów (wsparcie MSVC/Windows do potwierdzenia), weryfikacja poprawności plików multimedialnych `ffprobe` (Phase 01 P01-D/E, Phase 05), testy obsługi błędów dla utraty źródeł/pełnego dysku (Phase 06/07), testy wydajnościowe względem budżetów [PERFORMANCE.md](PERFORMANCE.md) (Phase 08), sprawdzenie, że zmiany kodu aktualizują `CHANGELOG`/`PROJECT_STATE`. Status każdej z nich do tego czasu: `NOT RUN` (nie `PASS`).

### 3.1. Testy negatywne bramek

`scripts/test-gates.ps1` wstrzykuje po jednym defekcie do **kopii** repozytorium (w `target/gatetest`, usuwanej po teście) i sprawdza, że bramka go wykrywa: błąd formatowania, błąd kompilacji, niezaliczona asercja, ostrzeżenie Clippy, `unsafe` bez `SAFETY:`, błąd dokumentacji, zmienione logo, niezarejestrowana zależność, brak obowiązkowego narzędzia (`BLOCKED`), jawne pominięcie obowiązkowej kontroli (`NOT RUN`), pozostawiony proces testowy, a także zachowanie bramki dokumentacyjnej po pojawieniu się kodu Rust. Wyniki: [raport P01-0](phases/PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md#testy-negatywne-bramek).

**Task 021 (D-126):** `test-gates.ps1 -CommitDelta 0|1` przekazuje semantykę DOC-07 do kontroli pozytywnych P0 (`quality.ps1 -Mode quick`) i D1 (`check-docs.ps1 -Mode Current`) na prawdziwym drzewie — przed commitem `-CommitDelta 1`, po commicie bez parametru; wersjonowanych dokumentów nie edytuje się tymczasowo, a DOC-07 pozostaje bez zmian (testy D6–D10). Test **D11** pilnuje, że przekazywanie istnieje (usunięcie go = FAIL).

**Rozszerzenie P01-0R (Task 003):** przypadki N14–N26 (brak audytora/cargo-deny w podanym `-ToolsDir` pod `-Strict` → `BLOCKED`/2; niezarejestrowana zależność; niepoprawny argument pomiaru; zero wykonanych kontroli → exit 2; orchestrator kończący się 0 bez pliku wyników albo z pustym wynikiem → `FAIL`; błędne limity harnessu (interwał, kadencja wątków, czas) → exit 2; uszkodzone/ucięte dane → `INCOMPLETE`/`INSUFFICIENT_DATA`, nigdy `STABLE`; obcy plik → błąd bez awarii). Oczekiwanie N11 zmieniono **zgodnie z zaostrzeniem polityki** (brak audytora w `full` = exit 2, wcześniej exit 0). Wynik: 32 przypadki (P0, N1–N26, D1–D5), 0 odstępstw. Test „pozostawiony proces potomny” po stronie harnessu: `tests/process_control.rs` (PC1–PC8).

### Q-16 po Task 004 (domknięcie P010R-08)

- `scripts/measure-lib.ps1`: dopasowanie nazw testów (`test [moduł::]nazwa ... ok` zakotwiczone na linii; `FAILED`, `ignored`, dłuższa nazwa i inny sufiks nie liczą się), pokrycie zamówionych scenariuszy, **wiązanie wyniku z hashami binariów** (wynik bez zapisu binariów lub dla innych binariów = `FAIL`).
- Orkiestrator: zamówiony scenariusz bez wyniku = `NOT RUN` (kod 2); nowy scenariusz `H10S` = krótka weryfikacja orkiestratora (60 s @1000 ms; **nie** rewalidacja H10).
- Testy negatywne N27–N38 (`scripts/test-gates.ps1`).

## 4. Warunki przechodzenia między fazami

Faza N → N+1 wymaga **łącznie**: (1) wszystkie kontrole przypisane fazie mają status PASS albo `N/A`/`BLOCKED` z uzasadnieniem zaakceptowanym przez koordynatora; (2) brak otwartych błędów krytycznych w [KNOWN_ISSUES.md](KNOWN_ISSUES.md); (3) raport fazy + `PROJECT_STATE.md` + `HANDOFF.md` zgodne z rzeczywistością; (4) osobne zadanie zatwierdzone przez właściciela/koordynatora.

## 4a. Zamrożone artefakty pomiarowe (Task 014)

Reguła: **jedna generacja pomiarowa = jeden niepowtarzalny katalog zamrożonych artefaktów** (`perf-results/<task>/frozen-<generacja>/`) i własny manifest; artefaktów poprzednich oficjalnych przebiegów nie wolno nadpisywać ani używać ponownie. Mechanizm lokalny: `scripts/freeze-measurement.ps1` (`-Action Freeze` tworzy katalog, kopie tylko do odczytu, manifest i wpis w lokalnym rejestrze `perf-results/frozen-registry.json`; odmawia przy istniejącej generacji/katalogu/manifeście; `-Action Check` weryfikuje sumy SHA-256 wszystkich zarejestrowanych generacji — status `PASS`/`FAIL`). `measure-manifest.ps1 -Action Create` odmawia nadpisania istniejącego manifestu. Pochodzenie: [KNOWN_ISSUES L-88](KNOWN_ISSUES.md) (Task 013 r1: oryginalny `mf-library.exe` nieodzyskiwalny). Kontrola jest wpisana do tej bramki jako wymóg procesu; test negatywny: GATE-FREEZE w `scripts/test-freeze.ps1` (Task 014).

## 5. Zakazane praktyki

Wyłączanie/pomijanie testów lub kontroli, `#[ignore]` bez uzasadnienia i wpisu w KNOWN_ISSUES, rozluźnianie asercji/progów w celu „zazielenienia”, `allow(...)` Clippy bez uzasadnienia w kodzie, raportowanie wyników bez uruchomienia.

## 6. Task 005 — manifest pomiarowy i zasada commita

- **Kolejność końcowych pomiarów** (wiążąca od Task 005; [EVIDENCE.md §4b](procedures/EVIDENCE.md), dawniej AGENTS.md §4b): implementacja → `cargo fmt` → `quality.ps1 -Mode full -Strict` + `test-gates.ps1` → **zamrożenie** → build release → `scripts/measure-manifest.ps1 -Action Create` → pomiary (`quality.ps1 -Mode measure -ManifestPath …`, `scripts/run-task005.ps1 -ManifestPath …`) → weryfikacja po pomiarach (Q-18). Przebudowa/formatowanie po starcie benchmarków = nowa generacja builda i nowy manifest; aktualizacja raportów Markdown nie unieważnia pomiarów.
- Testy negatywne manifestu i Q-18: **N39–N52** w `scripts/test-gates.ps1` (zmiana binarium/źródła/dodanie pliku/`Cargo.lock`/skryptu z kryteriami/konfiguracji toolchaina/usunięcie binarium → exit 1; brak wymaganego binarium przy tworzeniu, niepełny lub nieczytelny manifest → exit 2; zmiana wyłącznie Markdowna → PASS; Q-18 bez manifestu → `BLOCKED`; po zmianie źródła → `FAIL`).
- **Zasada commita (korekta Task 005; od D-109 zgodę zastępuje akceptacja zakresu przez koordynatora z rekordem `delegated`, [PUBLICATION](procedures/PUBLICATION.md)):** commit wymaga zgody właściciela **i** spełnienia warunków tej zgody (np. zaliczone bramki). `9bc7493` (Task 004) powstał przy niezaliczonych kryteriach (A04R, A07R `same-item`, A11R, AR-03, AR-08) — jest **lokalnym checkpointem nieukończonej pracy, nie zweryfikowanym baseline'em**; historia nie jest przepisywana.
- **Task 006 (część A):** kryteria **A04R3** i **H10R** (zatwierdzone przez koordynatora, D-031) są zapisane w nagłówku `scripts/run-task005.ps1` i w `poc/capture-poc/src/phases.rs` (`SkipPolicy::A04R3`); profile harnessu: `scripts/harness-profiles.ps1` (D-032). Historyczne A04R2/H10 nie są zmieniane.

## 7. Task 006 — P01-D: orkiestrator, manifest rozszerzony, kontrola procesów

- **Orkiestrator P01-D:** `scripts/run-p01d.ps1` (scenariusze D01–D15). Kryteria są zarejestrowane w **nagłówku skryptu przed pomiarami**; skrypt jest haszowany w manifeście, więc zmiana kryteriów po pomiarze powoduje FAIL kontroli manifestu. Kod wyjścia: 0 = wszystkie wykonane scenariusze PASS, 1 = co najmniej jeden FAIL lub niezgodny manifest po pomiarze, 2 = nic nie wykonano / niezgodny manifest przed pomiarem. Scenariusz niewykonany nie ma statusu PASS.
- **Manifest rozszerzony:** `scripts/measure-manifest-ext.ps1` (`Create`/`Verify`) zapisuje sterowniki GPU (wersja, data), adaptery i LUID-y bieżącego uruchomienia, wersje i hashe bibliotek producentów (`nvEncodeAPI64.dll`, `amfrt64.dll`), hashe modułów enkodera **faktycznie załadowanych** przez procesy kodujące (NVIDIA: `mf-encode-dgpu`, AMD: `mf-encode`), wersje i hashe `ffmpeg`/`ffprobe`, stwierdzenie „brak SDK”. Kody wyjścia: 0 identyczny, 1 różnice, 2 nieczytelny/niepełny. Orkiestrator weryfikuje manifest podstawowy i rozszerzony **przed** i **po** pomiarach. Ustawienia enkodera (odczytane ze sterownika), konfiguracje źródeł, parametry nagrań i hashe plików wynikowych zapisuje plik wyników scenariuszy.
- **Q-17** (brak procesów pozostałych po testach) obejmuje także `mf-worker-dgpu`, `mf-encode`, `mf-encode-dgpu`.
- **Q-11** (unsafe/FFI): wpisy P01-D w [UNSAFE_INVENTORY](UNSAFE_INVENTORY.md); eksportowane statyki GPU-preference mają komentarze `SAFETY`.
- Kontrole manifestu rozszerzonego sprawdzono ręcznie przypadkami negatywnymi (zmieniony fakt → exit 1; puste klucze → exit 2; brak pliku → exit 2) — wynik w [raporcie P01-D](phases/PHASE_01_P01_D_HARDWARE_ENCODING.md).

## 8. Bramki wynikające z wymagań produktowych (Task 007)

- **Cele badawcze ≠ osiągnięcia:** wartości oznaczone w [REQUIREMENTS](REQUIREMENTS.md) jako „cel badawczy”/[K] (np. REQ-PERF-04, REQ-SCL-08) **nie mogą** być wpisane do raportu jako PASS ani „osiągnięte” na podstawie syntetycznych PoC; wymagają pomiaru na właściwej aplikacji z manifestem.
- **Zapis ≠ implementacja:** wymaganie ze statusem `ZAPISANE` w [FEATURE_BACKLOG](FEATURE_BACKLOG.md) nie jest dowodem żadnej funkcji; faza może zamknąć tylko wymagania, dla których istnieje test i wynik.
- **Śledzenie:** każda faza aktualizuje status wymagań w FEATURE_BACKLOG §14 i macierz [TESTING §6/§6f](TESTING.md#6f-planowane-testy-i-benchmarki-wynikające-z-wymagań-task-007); wymaganie [W] nie może zostać usunięte ani osłabione bez zgody właściciela.
- **Przyszłe bramki (Phase 02–08):** wyłączone nagrywanie nie uruchamia procesów/zasobów (REQ-MOD-02); oryginały niezmienione po każdej operacji biblioteki/edycji/eksportu (hash); limit rozmiaru eksportu weryfikowany na pliku (REQ-EXP-06); benchmark biblioteki dla rozmiarów 100…50 000; porównanie z GG tylko za zgodą i z manifestem obejmującym oba produkty.

## 9. Task 007 — bramka Q-19 i kontrola przed kosztownym pomiarem

- **Q-19** (`scripts/quality.ps1`, tryby quick/full): `scripts/check-ps-scripts.ps1` na wszystkich `scripts/*.ps1` — R1 kolizja nazw zmiennych różniących się wielkością liter, R2 niezdefiniowana funkcja projektu (`Verb-MfNoun`), R3 nieistniejący parametr wywołania, R4 sprzątanie po nazwie procesu (`Get-Process -Name … | Stop-Process`, `Stop-Process -Name`). Skrypty historyczne zamrożone manifestami (`run-task005`, `run-p01a`, `run-p01ar`, `run-p010-measurements`) są sprawdzane z `-AllowRules R4` (R4 jako NOTE). Negatywne testy: N61–N68.
- **Kontrola wstępna:** `run-p01d.ps1` uruchamia checker przed jakimkolwiek pomiarem (znalezisko = exit 2, nic nie zmierzono).
- **Manifest rozszerzony:** negatywne testy N53–N60 (brak pliku, nieczytelny, bez faktów, kontrola pozytywna, zmieniony sterownik / LUID / biblioteka / moduł).
- **Niezależność przebiegów równoległych:** `scripts/test-p01d-parallel.ps1` (nie jest częścią `quality.ps1`; uruchamiany przed pomiarami równoległymi i po zmianach orkiestratora).
- **Twardy limit zapisu** jest egzekwowany w kodzie (`SizeGate`) i sprawdzany scenariuszami D14/D17; **bramka kodu** `-Strict`: PASS=17, 172 testy.

## 10. Task 009 — wyłącznie lokalne bramki i zakaz zdalnego CI/CD

- **Bezpośrednie wymaganie właściciela:** GitHub służy wyłącznie do przechowywania i prezentacji kodu. **Zakazane:** GitHub Actions (hosted i self-hosted runnery), workflow w `.github/workflows/`, zewnętrzne CI/CD, przenoszenie benchmarków na zdalne środowiska, boty publikujące bez zgody. Wszystkie kompilacje, testy, benchmarki, kontrole bezpieczeństwa, audyty licencji i bramki jakości wykonuje się **lokalnie** na laptopie właściciela.
- **Kontrola:** bramka **Q-20** (`scripts/check-no-workflows.ps1`, tryby quick/full/measure; nic nie kontaktuje się z siecią i niczego nie tworzy zdalnie). Testy negatywne **N75–N77** w `scripts/test-gates.ps1` (workflow, konfiguracja zewnętrznego CI, bot aktualizacji → `FAIL`/exit 1).
- **Ustawienia repozytorium:** GitHub Actions wyłączone dla `Czekosabe/MomentForge` (2026-12-02, za zgodą właściciela; weryfikacja: `gh api repos/Czekosabe/MomentForge/actions/permissions` → `enabled:false`). Ręcznie: Settings → Actions → General → Disable actions → Save.
- **DOC-07** dopuszcza wyłącznie `origin` o adresie `https://github.com/Czekosabe/MomentForge.git`.
- **Publikacja:** stały cykl i zakazy — [PUBLICATION.md](procedures/PUBLICATION.md#github-tożsamość-git-i-publikacja-stałe-wymagania-właściciela--task-009-obowiązują-w-każdym-zadaniu). Zielone bramki nie są zgodą na push.
## 11. Task 009 — bramki dla `crates/` (Phase 02-A)

Od Phase 02-A kod produktowy leży w `crates/` obok eksperymentalnego `poc/`. Dostosowania: **DOC-06** dopuszcza kod pod `poc/` i `crates/` (reszta poza listą dozwolonych plików root = FAIL); **Q-11** skanuje `poc/**` i `crates/**` (crates mają `forbid(unsafe_code)`; FFI jest wyłącznie wewnątrz `rusqlite`/`libsqlite3-sys`); **Q-12** wymaga wpisu w `docs/DEPENDENCIES.md` (dodane: rusqlite 0.43.0, libsqlite3-sys 0.40.0, fallible-iterator, fallible-streaming-iterator, vcpkg); **Q-18/manifest** obejmuje źródła `crates/**` (`.rs`, `.toml`). Testy negatywne: **N78–N82** (zmiana, nowy plik i zmiana `Cargo.toml` pod `crates/` po pomiarze → manifest FAIL; `unsafe` bez SAFETY pod `crates/` → Q-11 FAIL; brak rusqlite w rejestrze → Q-12 FAIL). Stan: `quality.ps1 -Mode full -Strict` PASS (18), testy negatywne 82/82. Pomiary biblioteki: manifest z `-Scripts` obejmującym `run-library-bench.ps1`, `eval-library-bench.ps1`, `make-library-corpus.ps1`, `measure-manifest.ps1`, `quality.ps1` i `-RequiredBinaries mf-libtool.exe,mf-library.exe` ([raport §9](phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md#9-bramki-jakości-stan-po-zamrożeniu-i-pomiarach)).

## 12. Task 014 — kontrola publikacji (PUB-R01) i oficjalne przebiegi

* **PUB-R01** (`scripts/check-publication.ps1`, ADR 0029): przed każdym commitem/pushem maszynowo sprawdza zakres (skrót listy plików i blobów), autoryzowany remote i gałąź, tożsamość (autor i committer), brak trailerów atrybucji, brak zabronionych ścieżek i prywatnych danych, brak `.github/workflows`, dowód przejścia bramki dla **tej samej treści** (`perf-results/last-quality-*.json` ze skrótem treści) aktualność zdalnego HEAD (P08), poprawność wiadomości commita (P09) i autoryzację związaną ze skrótem zakresu (P15): od D-109/D-112 **delegowaną** (`Authorize`, nieinteraktywną, wydawaną dopiero po zaliczeniu wszystkich pozostałych kontroli; [ADR 0052](adr/0052-delegated-publication-authorization.md)) albo — opcjonalnie — ręczną zgodą właściciela (fraza z interaktywnej konsoli). Nie wykonuje commita ani pusha. Testy: `test-publication.ps1` (38 przypadków). To zabezpieczenie przed pomyłką, nie przed celowym fałszerstwem.
* **GATE-R01** (stabilność Q-10): `run-task014-gate.ps1`; przyczyna niestabilności = ponowne użycie PID (test identyfikuje proces parą pid + czas utworzenia).
* **Oficjalny przebieg = zamrożona generacja** (§4a): nie wolno użyć ani zastąpić artefaktów poprzedniej generacji.

## 14. Task 024 — bramka testów czasowych Q-22 i wiązanie dowodu Strict z drzewem

* **Q-22** (`scripts/timing-gate.ps1`, [ADR 0056](adr/0056-hevc-source-and-evidence-integrity.md), L-169): testy czasowe (`*_meet_the_time_limit`, `#[ignore]` w równoległym `cargo test`) są uruchamiane **sekwencyjnie** w debug (a w trybie full także w release), z zmierzonym obciążeniem maszyny. Werdykt: PASS; FAIL na cichej maszynie; BLOCKED na zajętej (kod 2); FAIL, gdy nie uruchomiono żadnego testu. **Bez automatycznego powtarzania do skutku**, limity (150/400 ms, zbiorczo 5 s) bez zmian. Testy poprawności (bez limitu czasu) działają w każdym `cargo test`. Testy zachowania reguły werdyktu: TIM-1…4 w `scripts/test-gates.ps1`.
* **Diagnostyka Q-22 (057H, D-327)** — wyłącznie informacyjna, bez wpływu na werdykt: test zapisuje raz, przed pomiarem, znacznik `<powtórzenia>.proc` (czas i numer procesu); próbnik otwiera tylko ten proces (utworzony nie później niż znacznik) i co ok. 0,5 s dopisuje do `timing-*-process.tsv` czas CPU, bajty i operacje wejścia-wyjścia oraz błędy stron. Przyrost podaje się tylko z sąsiednich ważnych odczytów tej samej tożsamości; brak, zmiana procesu, cofnięcie licznika i luka to przerwa, nie zero. Odczyty z wnętrza powtórzenia są oddzielone od otoczenia, sąsiednie opóźnienia mają wspólne okno (`STALL-GROUP`). Liczniki nie wskazują pliku, urządzenia ani przyczyny. Przypadki: OBS-4…10, SMP-4, SMP-5, TG-8, TG-9.
* **Dowód Strict związany z drzewem** (L-168): `scripts/mf-evidence.ps1` waliduje skrót (jedna linia, 64 znaki hex, kod wyjścia) i pola dowodu schema 2; `check-publication.ps1` (`Authorize`/`PreCommit`/`PrePush`) odrzuca dowód dla innego drzewa lub innej treści commita. Testy PUB-39…59 w `scripts/test-publication.ps1`; P11 ma jeden audytowany wyjątek na dopasowanie (D-267, PUB-83…101, [PUBLICATION §3a](procedures/PUBLICATION.md)); test zachowania parametru `-CommitDelta` (D11) w `test-gates.ps1`.

## 13. Task 015 — strażnik zasobów RES-01 (Q-21), zamrożone generacje i pomiary eksportu

* **RES-01 / Q-21** (`scripts/resource-guard.ps1`, [ADR 0038](adr/0038-resource-guard-res01.md)): przed kosztownymi operacjami sprawdza dostępną pamięć, commit i wolny dysk wg **kryteriów zarejestrowanych z góry** (start: ≥ 8192 MB dostępnej pamięci, commit ≤ 75 %, wolny dysk; przerwanie: < 2560 MB lub commit > 92 %). `quality.ps1` (tryby full/measure = ciężkie, quick = lekkie) i `test-gates.ps1` wywołują precheck automatycznie (`BLOCKED`, kod 2, gdy zasobów brakuje — bez uruchamiania czegokolwiek); `-Action Run` uruchamia proces potomny, sprawdza zasoby co 2 s i przerywa **wyłącznie własne drzewo** (PID + czas utworzenia). Testy: `scripts/test-resource-guard.ps1` (12 przypadków, 12/12 PASS). Dziennik: `perf-results/task015/guard/resource-guard.jsonl` (poza Git).
* **Zasady dla każdej sesji:** (1) kompilacje i pełne bramki uruchamiaj przez strażnika albo przez `quality.ps1`; (2) kosztowne operacje **sekwencyjnie** (blokada pliku), `CARGO_BUILD_JOBS` domyślnie 4; (3) nigdy nie zamykaj gier ani aplikacji użytkownika, nie zmieniaj pliku stronicowania ani ustawień Windows; (4) po przerwaniu przez strażnika nie ponawiaj automatycznie — opisz stan (`-AcknowledgeStop`); (5) brak zasobów ≠ PASS (`BLOCKED`).
* **GATE-R02:** pełny przebieg `test-gates.ps1` w Task 015: 82 przypadki, 0 niezgodnych z oczekiwaniem (przebieg 13 min 20 s pod strażnikiem; log i JSON w `perf-results/task015/`). To jest dowód z bieżącej sesji; plik `perf-results/gate-negative-tests.json` z Task 013 nie jest dowodem aktualnego stanu.
* **Pomiary eksportu:** `scripts/measure-task015-export.ps1` (grupy Export / Size / Resources / Isolation) uruchamia **zamrożone** binaria generacji (`freeze-measurement.ps1`), weryfikuje każdy plik niezależnym `ffprobe` i zapisuje wynik JSON, którego nie nadpisuje. Kryteria: [PHASE_05_A §5](phases/PHASE_05_A_EXPORT_ENGINE.md) (zapisane przed pomiarami).
* **Rejestr zamrożonych artefaktów** (`freeze-measurement.ps1 -Action Check`) obejmuje binaria generacji i jej manifest; **skróty bibliotek natywnych, skryptów i ewaluatorów są w manifeście** i sprawdza je `measure-manifest.ps1 -Action Verify` — samo `-Action Check` ich nie obejmuje (KNOWN_ISSUES L-94).

## 14. Task 016 — budżet, migawki i generacje pomiarowe

* **Rejestr budżetu (BUDGET-R01):** `scripts/budget-ledger.ps1` (limity kategorii z `perf-results/<zadanie>/budget/limits.json`, polecenia przez `-Action Run`, odmowa po wyczerpaniu, rejestr `ledger.jsonl`); test `scripts/test-budget.ps1` (14 przypadków). W `-ArgumentList` ścieżki **względne** (token z `D:` jest czytany przez `pwsh` jako parametr z wartością).
* **Migawki (PUB-R03):** `scripts/mf-store.ps1` (Create/Verify/DiffLive/Restore/List; magazyn adresowany treścią w `perf-results/store`), `scripts/test-store.ps1` (18 przypadków). Migawka na granicy każdego zadania jest obowiązkowa (CLAUDE.md).
* **Zamrażanie generacji (FREEZE-R01):** `freeze-measurement.ps1` tworzy też migawkę `gen-<id>` z dokładnymi kopiami źródeł, skryptów, ewaluatorów, binariów i bibliotek natywnych; `test-freeze.ps1` (17 przypadków). Generacja nigdy nie jest nadpisywana; nieudana próba (np. `task016-g1`) zostaje nieużywana i niezarejestrowana.
* **Pomiary Task 016:** `scripts/measure-task016.ps1` (grupy Caps/Formats/Size/Mix/Preset/Safety/Resources) i `scripts/measure-task016-ui.ps1` (UI Automation własnego okna) uruchamiane na zamrożonych binariach; kryteria zarejestrowane przed pomiarem (PHASE_05_B §3).

## 15. Task 031 — przewidywalność `test-gates` (L-241), weryfikacja kryteriów przed zamrożeniem i przegląd dwuosiowy

* **Czas bramek (D-222):** `scripts/test-gates.ps1` zapisuje czas każdego przypadku (`seconds`) i sekcję `timing` w JSON. Przed startem drukuje szacunek z ostatniego **pełnego** przebiegu („estimate, not a guarantee”; rekord startowy ma podane źródło), 5 najdroższych przypadków i rezerwę względem limitu polecenia (`MF_GUARD_TIMEOUT_S`, ustawiany przez `resource-guard.ps1` wyłącznie dla procesu potomnego) z werdyktem OK / TIGHT (< 15 %) / OVER / UNKNOWN. Historia: `perf-results/gate-timing-history.jsonl`, maks. 50 rekordów. Moduł `scripts/gate-timing.ps1` jest informacyjny: jego błąd nie zatrzymuje przebiegu i nie zmienia wyniku. Znaczenie wyników, kody wyjścia, kolejność i zbiór przypadków bez zmian.
  - Nowe przypadki: GT-1…GT-9 (125 przypadków zamiast 116).
  - Checkpoint Documentation Consolidation (D-232, D-237): DI-1…DI-16 (DOC-10 w pamięci) i N6A (DOC-10 przez Q-01) — 142 przypadki.
  - `test-resource-guard.ps1`: przypadek G9 (eksport limitu do potomka; 13 przypadków).
* **Przed zamrożeniem (D-220, AGENTS.md §6a):** dla każdego nowego lub istotnie zmienionego kryterium wymagane są dowód wykrywania błędu (mutacja / test negatywny), przebieg deweloperski i warunki PASS/FAIL/BLOCKED/NOT RUN. Zmiana kryterium oznacza nowy, osobno nazwany scenariusz (§4e.1).
* **Przegląd (D-221):** dwie osie — A: polecenie i kryteria; B: architektura, bezpieczeństwo, UNSAFE_INVENTORY. Domyślnie jeden recenzent ze świeżym kontekstem.

## 16. Task 056 — kontrola dostępu do funkcji przy zmianie wyglądu (D-315, REQ-UX-ACCESS-01)

Obowiązkowa część **Q-07 / Q-10 / quick** (zwykły `cargo test -p library-app`, bez nowego skryptu ani nowego numeru bramki): (1) `feature_access::the_register_keeps_every_function_of_the_frozen_list_and_every_claim_is_backed` — porównanie rejestru `docs/feature-access/register.psv` z **zamrożoną** listą `baseline-ids.txt` (brak wiersza = FAIL; wzorzec nigdy nie jest tworzony z bieżącego UI), dozwolone losy (`wycofano` tylko z numerem decyzji `D-…`), każdy dowód `tree:`/`code:` wskazuje istniejący test, `none` oznacza `NOT RUN`; (2) testy drzewa widoków `app::tree_tests` (wejście z normalnego Startu przez prawdziwe przyciski, menu i skróty; sprawdzany skutek, nie sama obecność nazw); (3) `the_theme_meets_the_contrast_goals_on_every_surface` (7:1 / 4,5:1 / 3:1); (4) test negatywny pochodzenia danych obrazów. Każda zmiana funkcji (dodanie, przeniesienie, usunięcie) musi być widoczna w różnicy `register.psv`; procedura: [UI_CHANGE_REVIEW](procedures/UI_CHANGE_REVIEW.md). Brak testu wiersza = `NOT RUN`, nigdy PASS.
