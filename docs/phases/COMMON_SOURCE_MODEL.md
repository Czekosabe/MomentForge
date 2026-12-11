# Task 033 — Phase 06-F: wspólny model źródła przechwytywania (raport)

**Data:** 2026-12-11 · **Polecenie:** koordynator (akceptacja checkpointu Documentation Consolidation, D-238; Phase 06-F §1–§10) · **Status:** wykonany lokalnie, **bez commita i pusha** — do oceny koordynatora · **Decyzje:** D-238, D-239, D-240, D-241 · **ADR:** [0065](../adr/0065-common-capture-source-model.md) · **Ograniczenia:** L-249, L-250, L-251.

## 1. Model

- **`recording-core/src/source.rs`** (bez `unsafe`, bez wywołań systemowych): `SourceKind` {Game, Window, Monitor}; `SourceIdentity` — okno (`SourceBinding`: PID + czas utworzenia procesu + HWND; klasa; token dowodu), monitor (urządzenie + LUID karty + wyjście), gra (okno gry + plik wykonywalny); etykieta nie jest tożsamością; `Availability` {Available, Hidden, Gone, Unsupported}; `Candidate`; `Refusal` (brak wpisu, niepełna tożsamość, niedostępne, brak zgody, zmiana tożsamości, nieobsługiwane, zły stan).
- **Rozdzielone etapy** (`SourceSlot`): `select` (świadomy wybór jednego wpisu; pojawienie się na liście niczego nie uruchamia) → `authorize` (`SourcePolicy` → `Grant` dokładnie dla wybranej tożsamości, tylko obraz — nigdy audio, REQ-SRC-10) → `start` (jedyna droga do przechwytywania; `CaptureBackend` rodzaju źródła ponownie weryfikuje tożsamość; strumień musi być związany z przyznaną tożsamością) → `Active` ⇄ `Lost` (powrót tylko tej samej tożsamości w karencji sesji) → `Ended` (grant usunięty; ponowne nagrywanie = nowy wybór i nowa zgoda). Odmowy nie zmieniają stanu (wyjątek bezpieczny: zmiana tożsamości przy starcie usuwa grant). Domyślnie odmowa (`DenyByDefault`).
- **Jeden silnik:** każdy rodzaj źródła dostarcza istniejący `FrameFeed`; kolejka, zegar stałej częstotliwości, automat sesji, helper kodera, manifest i audio bez zmian. `SlotFeed` utrzymuje stan slotu podczas nagrania; worker raportuje zgodność slotu z sesją. Dodano `FrameFeed::picture_size` (domyślnie brak).
- **Integracja z `capture-win`** (`src/source_window.rs`, `forbid(unsafe_code)`): `fixture_candidate` (kandydat z tożsamości linii `READY`, dostępność z `verify_target` i sondy), `OwnTestWindowsPolicy` (jedyna polityka przyznająca; pełny dowód tożsamości okna testowego), `WindowBackend` (otwiera `WgcFeed`; okna innych klas — „nieobsługiwane” do 06-G), `backends()` (tylko okna). `WgcFeed::open` jest `pub(crate)`: `mf-rec-worker` (lista `--candidate`, `--select`, linie `CANDIDATE`/`SELECTED`/`AUTHORIZED`/`REFUSED <etap>`/`SOURCE`) oraz tryb okna `mf-audio-worker` przechodzą przez model — wymusza to kompilator.
- **Przyszły Instant Replay:** slot jest stanem „co jest nagrywane” wspólnym dla trybów; bez bufora i zapisu klipów (Phase 07).

## 2. Dowód wyboru i nagrania okna (generacja `src-g2`, oficjalnie, zdekodowany plik)

Dwa własne okna testowe GDI 1280×720 w tym samym miejscu ekranu, obrazy z rozłącznymi zakresami numerów (A `0x10000000`, B `0x20000000`, okno odtworzone `+0x01000000`, nowy proces `0x30000000`); okno **niewybrane jest nad wybranym** i ma ten sam prostokąt. Każda klatka zdekodowanego pliku przypisana do instancji okna po numerze.

| Scenariusz | Klatki w pliku | Wybrane / inne / odtworzone / zastępcze / obce / nieczytelne | Stan źródła (slot) | Wynik |
|---|---|---|---|---|
| A ×2 (10 s) | 300, 300 | 300/0/0/0/0/0 | `Ended(UserRequest)`, zgodny z sesją | PASS |
| B ×2 (10 s) | 300, 300 | 300/0/0/0/0/0 | `Ended(UserRequest)` | PASS |
| zamknięcie A (5000 ms, karencja 2 s) | 131 | 131/0/0/0/0/0 | `Lost` → `Ended(SourceGone)`, wyjście workera 1 | PASS |
| odtworzenie A w tym samym procesie (nowy HWND) | 131 | 131/0/**0**/0/0/0 | `Ended(SourceGone)`, wznowień 0 | PASS |
| nowy proces o tytule B (gotowy 4965 ms, worker do 9246 ms) | 131 | 131/0/0/**0**/0/0 | `Ended(SourceGone)`, wznowień 0 | PASS |
| minimalizacja i przywrócenie B | 300 | 300/0/0/0/0/0 | utrata 1, wznowienie 1, odrzuconych 0 | PASS |

Odmowy (13 rodzajów, każda: kod 3, powód reguły, nic nie utworzono): `other-hwnd`, `other-process`, `bad-created`, `zero-created`, `short-nonce`, `dead-pid`, `duplicate-nonce`, `foreign-class`, `decoy-title` (dowód tożsamości) oraz `no-such-candidate`, `monitor-candidate` (Phase 06-H), `game-candidate` (D-149), `hidden-window` (model) — wszystkie PASS. Listy okien użytkownika, picker i podgląd — 06-G (poza zakresem).

## 3. Bezpieczeństwo i regresja

- Testy jednostkowe modelu (15) i backendu (3): wybór nie otwiera przechwytywania; wybór po tożsamości, nie po tytule (identyczne tytuły); odmowy bez zmiany stanu; domyślna odmowa monitora/gry/okna; grant dla innej tożsamości odrzucony; backend otwierający inne źródło odrzucony (grant usunięty); monitor bez sesji i bez zastępstwa; rodzaj bez backendu = nieobsługiwany; utrata czeka na tę samą tożsamość (inne okno, odzyskany HWND nowego procesu, nowy HWND tego samego procesu — odrzucone), powrót po karencji nie jest wznowieniem; koniec wymaga nowego wyboru; zduplikowane identyfikatory listy odrzucone.
- Reguła statyczna `tests/source_rule.rs`: zakaz tras monitora/pulpitu bez zmian; nowa kontrola — `WgcFeed::open` `pub(crate)`, jedyny użytkownik typu przechwytywania `source_window.rs`, kolejność `select` → `authorize` → `start` → `SlotFeed` → `run_live`, odmowa obcych klas osobno w polityce i backendzie.
- **Regresja 1080p60** (REG-33-I, 3 × 30 s, D3D 60 Hz, wzór lokalny, ewaluator CAP-28-I skopiowany bez zmian): wszystkie PASS — 1800 klatek, nieobecne 0 %, powtórzenia 0,056 %, najdłuższe serie 1/0, uzbrajanie 728/207/195 ms. Wartości oficjalne `cap-g6`: 0 % / 0–0,056 %. Przebieg deweloperski pod wyższym obciążeniem przekroczył limity w 2 z 3 nagrań; pary naprzemienne `cap-g6` vs nowe w jednej sesji nie wykazały różnicy (L-250).
- Bez nowego `unsafe` i FFI ([UNSAFE_INVENTORY](../UNSAFE_INVENTORY.md)); bufory bez zmian (ograniczona historia slotu: 64 stany).

## 4. Stan przyszłych źródeł

| Rodzaj | Kontrakt (tożsamość, dostępność, wybór, zgoda, utrata, odmowy) | Backend | Zweryfikowano |
|---|---|---|---|
| Okno własnego procesu testowego | gotowy | `WindowBackend` (WGC) | end-to-end na zdekodowanym pliku (`src-g2`) |
| Okno aplikacji użytkownika | gotowy (tożsamość okna) | odmowa „nieobsługiwane” (06-G: dowód bez nonce, lista okien, zgoda) | odmowa w teście jednostkowym |
| Monitor | gotowy bez tożsamości sesji | brak (06-H); `source_rule.rs` bez zmian | atrapy w testach jednostkowych; odmowa end-to-end w workerze |
| Gra (auto) | gotowy przez ten sam slot | brak; polityka odmawia (D-149) | atrapy; odmowa end-to-end w workerze |

## 5. Review, pomiary, bramki

- **Dwuosiowy niezależny review** (przed zamrożeniem): oś A (bezpieczeństwo/poprawność) — 0 BLOCKER, 1 MAJOR (drugi worker otwierał WGC z pominięciem modelu, niewidoczny dla reguły statycznej → `pub(crate)` + trasa przez model), 5 MINOR (łatwa do obejścia reguła statyczna; slot mógł pokazać wznowienie odrzucone przez sesję; brak końca slotu przy błędzie i mapowania `DiskExhausted`; sformułowanie o enumeracji; parsowanie `game:`) — wszystkie poprawione; uwagi: grant po odmowie startu (usuwany), duplikaty identyfikatorów (odrzucane), proces okna testowego (L-249 (9)). Oś B (metoda) — 0 BLOCKER, 2 MAJOR (próg klatek scenariuszy zamknięcia zależny od czasu uzbrajania → zdarzenia w 5000 ms; brak dowodu, że okno zastępcze żyło w karencji → `replacement_ready_ms` < koniec − 500 ms), MINOR (brak `not-frozen` i rozmiaru w scenariuszach utraty, dowód zasłonięcia — prostokąty i kolejność na końcu, luki samotestu, brak suchego przebiegu części 2, filtr procesów bez separatora) — poprawione; pozostawione jawnie: odrzucenie innej tożsamości tylko w testach jednostkowych (L-249 (5)).
- **Siła kryteriów przed zamrożeniem:** samotest ewaluatora — 67 przypadków (oryginały PASS, każda mutacja jednego faktu FAIL; kryteria wyboru, odmów i regresji); rzeczywisty mutant workera nagrywający drugi wpis listy (przy raportowaniu poprawnego wyboru) — wykryty w każdym scenariuszu wyboru (18 FAIL, `perf-results/task033/dev/mutant-select.json`).
- **Generacja:** `src-g1` — nieudane zamrożenie (podział argumentów przez `budget-ledger`; folder z jednym plikiem, bez manifestu i wpisu w rejestrze; nieużywany); **`src-g2`** — manifest `perf-results/task033/manifest-src-g2.json`, migawka `gen-src-g2`; wynik `perf-results/task033/official/result-src-g2.json`: **130 PASS / 0 FAIL / 0 BLOCKED / 3 N/A** (raportowane koszty porównań CAP-28-I).
- **Bramki:** wyniki w §9 (bez skrótu drzewa, w którym raport się znajduje).

## 6. Ograniczenia

L-249 (granice modelu: backend tylko okna testowego; monitor i gra — kontrakty; brak listy okien; ponowne użycie HWND/PID tylko w testach jednostkowych; dwa automaty pilnujące tożsamości; klasyfikacja dostępności; `recreate` tylko GDI; dowód okna testowego bez obrazu procesu; współrzędne DPI; zasłonięcie po przywróceniu), L-250 (wrażliwość regresji na obciążenie; otwarta obserwacja), L-251 (przerwany pierwszy pełny `test-gates`, przyczyna nieustalona). L-234 otwarte (bez zmian). L-244 zaakceptowane, L-245/L-247/L-248 pozostają (D-238).

## 7. Retrospektywa (≤ 10 linii)

1. Dobrze: rozłączne zakresy numerów obrazów dały dowód „tylko wybrane okno” wprost z pliku, bez nowego narzędzia.
2. Dobrze: rzeczywisty mutant i samotest przed zamrożeniem wykazały, że kryteria łapią błędny wybór.
3. Źle: reguła statyczna skanowała jeden crate — drugi worker omijał model; poprawka strukturalna (`pub(crate)`) zamiast tekstowej.
4. Źle: progi scenariuszy utraty zależały od czasu uzbrajania; wykryte dopiero w review — przy nowych scenariuszach czasowych mierzyć margines z danych deweloperskich.
5. Źle: `budget-ledger` dzieli argumenty po `,`/`;` — zamrażanie wywoływać bezpośrednio, a czas dopisywać (`-Action Add`); generacja `src-g1` stracona.
6. Pułapka: pomiar 1080p60 jest wrażliwy na obciążenie maszyny — przed oficjalnym przebiegiem para kontrolna z binariami bazowymi.
7. Rekomendacja (nie autoryzacja): w 06-G zacząć od dowodu tożsamości okna bez nonce i testów listy na własnych oknach.
8. [dostęp do informacji] Przerwanie pełnego `test-gates` przez środowisko nie zostawiło próbek pamięci z chwili przerwania (strażnik loguje tylko zdarzenia) → rekomendacja do decyzji koordynatora: okresowa próbka pamięci w `resource-guard.jsonl` podczas długich przebiegów (L-251).

## 8. Rekomendowany zakres 06-G (do decyzji koordynatora)

Lista okien (wykrywanie) bez przechwytywania i bez zapisu tytułów w logach (REQ-SRC-05, 12), dowód tożsamości okna aplikacji bez nonce (PID + czas utworzenia + HWND + klasa + weryfikacja przy starcie, ADR zmieniający regułę `verify_target` tylko dla okien wybranych z listy), polityka zgody na okno wybrane przez użytkownika (osobna zgoda właściciela na odczyt listy jego okien), rozróżnianie okien jednej aplikacji, scenariusze cyklu życia (REQ-SRC-06) na własnych oknach testowych; picker i podgląd w UI dopiero po backendzie listy. Bez monitora, skrótów i Instant Replay.

## 9. Bramki i dowody końcowe

Kolejność wykonania (2026-12-11). Dowody lokalne poza Git: `perf-results/task033/`.

| Kontrola | Wynik | Dowód |
|---|---|---|
| Pierwszy pełny `test-gates` (`-CommitDelta 1`, limit 1800 s) | **NOT RUN** — przerwany przez środowisko po P0, N1–N4 (PASS); 718 s rozliczone; przyczyna **nieustalona** (L-251) | `guard/run-test-gates-full.log`, `guard/resource-guard.jsonl`, ledger `test-gates-full-interrupted` |
| Warunki przed ponownym przebiegiem (D-241) | dostępne 20 127 MB z 32 108 MB; commit 16,0 z 56,7 GB (28 %); CPU 0,5–3 %; dysk: zajętość 1,7–2,7 %, kolejka 0; brak procesów `cargo`/`rustc`/`link`; blokada `heavy.lock.json` z martwym właścicielem (strażnik sprawdza, że właściciel nie żyje, i ją nadpisuje); RES-01 precheck PASS (20 044 MB, 28,4 %) | `guard/resource-guard.jsonl` (`test-gates-full-2`) |
| Ponowny pełny `test-gates` (`-CommitDelta 1`, limit 1800 s) | **PASS** — 142 przypadki, 0 niezgodnych z oczekiwaniem, kod 0; 991,3 s (szacunek 1001 s, rezerwa przed startem ≈ 799 s); najdroższe: P0 498 s, N56 29,4 s, D1 28,2 s, N3 24,8 s, N2 19,8 s | `gates/test-gates-full-2.json`, `guard/run-test-gates-full-2.log` |
| Rejestr zamrożonych generacji (`freeze-measurement -Action Check`) | **PASS** — 336 artefaktów z 79 generacji identycznych | wyjście polecenia (sesja) |
| Manifest `src-g2` (`measure-manifest -Action Verify`, `-BinDir frozen-src-g2`, binaria i skrypt generacji) | **PASS** — 282 źródła, 5 plików konfiguracji, 3 binaria, 1 skrypt identyczne | `manifest-src-g2.json` |
| Migawki `gen-src-g2` / `chk-task033-start-20261211` (`mf-store -Action Verify`) | **PASS** / **PASS** (637 / 619 plików) | magazyn migawek |
| `git grep MF-DIAG-` (crates, scripts) | PASS (brak) | — |
| Dokumentacja (`check-docs -Mode All`), końcowy pełny Strict (`quality.ps1 -Mode full -Strict -CommitDelta 1`), migawka końcowa | po zakończeniu dokumentacji, na końcowym drzewie; wyniki, skrót drzewa i id migawki — w dowodach lokalnych i raporcie końcowym dla koordynatora (ten dokument nie zawiera skrótu drzewa, w którym się znajduje) | `perf-results/task033/` |
| `test-publication` | N/A — skrypty publikacji bez zmian | — |

**Budżet** (`perf-results/task033/budget`, przed końcowym Strict): praca 1195 s z 4000; końcowa 2234 s z 5000 (przegląd 138, zamrożenia 10,7, oficjalny `src-g2` 290,3, przerwany `test-gates` 718, ponowny `test-gates` 998,5, kontrole integralności 78); pozostało 2766 s. Dodatkowego czasu nie przyznano i nie użyto.

**L-250** pozostaje otwartą obserwacją: pary naprzemienne `cap-g6` vs nowe binaria nie wykazały regresji związanej z Task 033, ale nie dowodzą przyczyny niestabilności pod obciążeniem.
