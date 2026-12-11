# Checkpoint — Documentation Consolidation, Agent Workflow Refinement & Product Requirements (2026-12-11)

**Zakres (autoryzacja koordynatora, po Task 031):** konsolidacja wiedzy projektu wg [DOCS_SLIMMING_PLAN](../research/DOCS_SLIMMING_PLAN.md), usprawnienia procedur agenta na podstawie wybranych inspiracji zewnętrznych, nowe obowiązkowe wymagania produktowe (trzy tryby źródła obrazu, ręczny wybór okna i monitora, konfigurowalne skróty) i przygotowanie Task 032 (wyłącznie odczyt listy urządzeń wejściowych audio). **Bez** zmian kodu produkcyjnego silnika, bez przechwytywania, bez nowej generacji pomiarowej, bez zmian zaakceptowanych ADR silnika. Decyzje: D-232…D-237, [ADR 0064](../adr/0064-documentation-knowledge-structure.md). Ograniczenia: L-243…L-248.

## 1. Start i budżet

- Stan zweryfikowany poleceniami: HEAD = `origin/main` = `17e7e35` (commit 29), drzewo czyste przed rozpoczęciem; migawka startowa `chk-docs-consolidation-start-20261211` (PASS).
- Budżet zadania (`perf-results/docs-consolidation/budget/limits.json`, bez przyznawania dodatkowego): praca ≤ 2500 s (analiza, migracja, wymagania, testy ukierunkowane), końcowa ≤ 4000 s (review, pełne bramki, publikacja); pojedynczy pełny `test-gates` ≤ 1800 s. Zużycie — §9.

## 2. Inspiracje zewnętrzne (tylko odczyt; szczegóły, wersje i licencje: [EXTERNAL_INSPIRATIONS §10](../research/EXTERNAL_INSPIRATIONS.md))

| Źródło | Wersja | Licencja | Wykorzystano (własnymi słowami) | Odrzucono |
|---|---|---|---|---|
| pstack `no-prose`, `correct`, `blast-radius`, `benchmark-checklist` | `cursor/plugins@8b41f68` | MIT | ocena nawigacji przed/po (§6); hierarchia egzekwowania reguł i tabela reguła → kontrola (AGENTS §6a pkt 6, RETRO); poziomy dowodu i skutki poza diffem (AGENTS §6a pkt 5, DIAGNOSE); lista kontrolna wiarygodności pomiaru (EVIDENCE) | CI per klasa błędu, sędzia innego dostawcy, usuwanie reguł po ablacji |
| gstack `context-save` | `garrytan/gstack@cfe13e5` | MIT | nowy `HANDOFF.md`: decyzje aktywne, odrzucone podejścia, blokery, otwarte kroki | autonomiczne publikowanie, panele recenzentów, skrypty |
| Karpathy „LLM Wiki” | gist rewizja `ac46de1` | brak licencji → tylko koncepcja | źródła dosłowne + krótki indeks + szczegóły na żądanie + aktualizowane podsumowanie + kontrola sprzeczności (archiwum, wiersze indeksu, DOC-10) | Obsidian, baza wektorowa, MCP |
| Karpathy `autoresearch` | `228791f` | brak licencji → tylko koncepcja | zapis przyszłej metodologii optymalizacji (EVIDENCE) | pętla bez nadzoru, `git reset` eksperymentów; **żadnych eksperymentów** |

Nic nie zainstalowano, nie uruchomiono żadnego zewnętrznego skryptu, nie zmieniono globalnej konfiguracji narzędzi. Ustalenia Task 031 (Matt Pocock Skills, Hallmark, Anatomy) bez zmian.

## 3. Wdrożone usprawnienia

1. **Jedno źródło stanu** — `PROJECT_STATE.md` przepisany (checkpoint, tabela komponentów sprawdzona w `crates/`, sekcja „Autoryzacje i ograniczenia przed rzeczywistymi źródłami”, bramki, blokery). `CLAUDE.md`, `HANDOFF.md`, `ROADMAP.md` odsyłają zamiast powtarzać status.
2. **Krótkie dokumenty startowe** — `CLAUDE.md` (protokoły, twarde reguły, polityka D-109/D-112/D-150/D-151, zakres autoryzacji, zgody, skrót GitHub), `AGENTS.md` (mapa źródeł, **§2a tabela obowiązkowego odczytu przed operacją** z przekierowaniami dawnych §4b–§4f), `HANDOFF.md` (punkt kontrolny), `ROADMAP.md` (fazy przyszłe i bieżąca; kroki Phase 06-A…06-J).
3. **Procedury** — `docs/procedures/PUBLICATION.md` i `EVIDENCE.md` (treść przeniesiona **dosłownie** z dawnych `AGENTS.md §4b–§4f` i sekcji GitHub `CLAUDE.md`; nowe tylko: kolejność §0, lista kontrolna pomiaru, przyszła metodologia); `DIAGNOSE.md` i `RETRO.md` uzupełnione (odwołania, skutki poza diffem, hierarchia egzekwowania reguł).
4. **Archiwum dosłowne** `docs/archive/` z `manifest.json` (SHA-256 plików i wierszy, blob Git źródła, zbiory ID) — [README](../archive/README.md).
5. **DOC-10** (`scripts/mf-docs-integrity.ps1`, wpięta w `check-docs.ps1`; D-237 — wyłączenie z DOC-03 wyłącznie plików z manifestu).
6. **Rejestry** — `DECISIONS.md`: 121 decyzji jako wiersze indeksu, 110 w pełnej treści (przywołane w zasadach startowych, o statusie innym niż ostateczny — otwarte, rekomendowane, proponowane, „do przeglądu”, „podjęta w fazie”, z propozycją do decyzji koordynatora — oraz od D-219); `KNOWN_ISSUES.md`: 33 z 242 ograniczeń o jednoznacznym statusie zamknięcia jako indeks, wszystkie otwarte/częściowe/niejednoznaczne w pełnej treści. Po review (oś A) przywrócono pełną treść 20 decyzji zarchiwizowanych wbrew tej regule (D-024, D-038, D-048, D-050, D-058, D-085…D-089, D-100…D-107, D-178, D-181).

## 4. Rozmiar dokumentacji (bajty, `wc -c`; oszczędności tokenów nie deklaruje się)

| Plik | Przed (`17e7e35`) | Po | Cel orientacyjny |
|---|---:|---:|---:|
| `CLAUDE.md` | 23 412 | 7 383 | ≤ 6 KB |
| `AGENTS.md` | 21 956 | 17 293 | ≤ 10 KB |
| `docs/PROJECT_STATE.md` | 77 706 | 7 457 | ≤ 12 KB |
| `docs/HANDOFF.md` | 85 464 | 5 756 | ≤ 6 KB |
| `docs/ROADMAP.md` | 30 602 | 10 864 | ≤ 12 KB |
| `docs/QUALITY_GATES.md` | 32 129 | 33 286 | — |
| **Zestaw startowy (6 plików)** | **271 269** | **≈ 82 000** | ~77 KB |
| `docs/DECISIONS.md` | 141 344 | ≈ 113 000 | — |
| `docs/KNOWN_ISSUES.md` | 215 563 | ≈ 197 000 | — |
| `docs/REQUIREMENTS.md` | 49 193 | ≈ 62 000 (nowa sekcja W) | — |
| `docs/procedures/PUBLICATION.md` + `EVIDENCE.md` (na żądanie) | — | ≈ 18 500 | — |
| `docs/archive/` (na żądanie) | — | ≈ 398 000 | — |

Przekroczenia celów (`CLAUDE.md`, `AGENTS.md`, rejestry) wynikają z zachowania kompletnych reguł i pełnej treści otwartych pozycji — L-244.

## 5. Integralność migracji (dowody)

- **Zbiory identyfikatorów** (definicje wierszy tabel, przed → po): D 231 → 237 (nowe D-232…D-237, utraconych 0), L 242 → 248 (nowe L-243…L-248, utraconych 0), R 19 → 19, REQ 172 → 189 (nowe REQ-SRC-04…12, REQ-HKY-01…08, utraconych 0).
- **Dosłowność, sprawdzona niezależnie od DOC-10** (porównanie z `git show HEAD:`): 5 kopii dokumentów startowych — SHA-256 po normalizacji końców linii identyczne z `17e7e35` (recenzent osi A: także identyczny blob Git); 154 zarchiwizowane wiersze (121 D + 33 L) i 20 przywróconych wierszy pełnych — każdy bajt w bajt jak w rejestrach z `17e7e35`, niezgodnych 0.
- **Zachowanie reguł:** każda linia dawnych `§3–§6a` `AGENTS.md` i sekcji GitHub `CLAUDE.md` występuje w nowych `AGENTS.md`/`procedures/` dosłownie albo z różnicą wyłącznie w odnośniku (ścieżka względna dostosowana do nowego położenia; dwa odwołania „§4c”/„§4e” przepięte na PUBLICATION/EVIDENCE, przy zasadzie push dopisano „od D-109 — akceptacja koordynatora i zaliczone kontrole”) — porównanie skryptem z kopią archiwalną; linie, które nie przeszły dosłownie, to: mapa §2 (zastąpiona nową mapą), akapity stanu i historii publikacji (przeniesione do archiwum; stan → `PROJECT_STATE`), protokoły i twarde reguły `CLAUDE.md` (przeredagowane skrótowo, obowiązujące źródło bez zmian: `PROJECT_VISION §4`, `AGENTS.md`, procedury). Tabela „reguła → miejsce” — §8.
- **Historyczne manifesty i zamrożone dowody** — niezmienione (`perf-results/` i manifesty faz nie były edytowane; kontrola integralności dowodów w §9).
- **DOC-10 — przypadki negatywne** w `test-gates.ps1` (w pamięci, bez zapisu plików): DI-1 (kontrola pozytywna), DI-2 (brak wiersza decyzji), DI-3 (zmieniony wiersz archiwum: skrót wiersza i pliku), DI-4 (brak pliku archiwum), DI-5 (zmieniona kopia dokumentu), DI-6 (usunięty zakaz GitHub Actions), DI-7 (usunięty **tylko** wiersz EVIDENCE z tabeli §2a, inne odnośniki zostają), DI-8 (zdublowane ID), DI-9 (brak/uszkodzony manifest), DI-10 (odnośnik indeksu do złego pliku), DI-11 (luka numeracji), DI-12 (mikrofon usunięty z listy „nigdy bez osobnej autoryzacji”), DI-13 (otwarte L-234 skrócone do wiersza indeksu bez migracji), DI-14 (linia dopisana do pliku wierszy archiwum), DI-15 (ścieżka manifestu poza `docs/archive/`), DI-16 (usunięty tylko wiersz PUBLICATION z §2a); N6A — zmieniony wiersz archiwum wykrywany end-to-end przez Q-01 (kod 1).
- **Dowód mutacyjny** (deweloperski, `perf-results/docs-consolidation/dev/di-mutation.log` i `di-mutation-2.log`): bez mutacji wszystkie 16 PASS; wyłączenie kolejno: skrótu wiersza → FAIL DI-3; zabezpieczeń ogólnych → DI-6, DI-12; luk numeracji → DI-11; skrótu pliku → DI-3, DI-5, DI-14; wyniku zabezpieczeń sekcji §2a → DI-7, DI-16; reguły A5 → DI-13; reguły ścieżek → DI-15. Jeden mutant (zastąpienie filtra sekcji) był nieprawidłowy — psuł moduł i wywracał wszystkie przypadki; nie jest liczony.
- DOC-01/03/07/08/09 — w przebiegu `check-docs` (§9); D-109 i N6 bez zmian (`check-publication.ps1` czyta wiersze indeksu jako definicje).
- Zerwane kotwice przychodzące do przeniesionych sekcji (3) przepięte na archiwum lub PUBLICATION; nazwy plików archiwum rejestrów skrócone (`D-001-099.md`), by górna granica zakresu nie była odczytywana jako niezdefiniowane ID.

## 6. Weryfikacja nawigacji (przed / po; metoda no-prose, mała próba — L-245)

Po jednym recenzencie ze świeżym kontekstem na wariant (OLD: drzewo odtworzone z migawki startowej; NEW: drzewo po konsolidacji), tylko odczyt, bez przechwytywania i publikacji. Klucz odpowiedzi i reguła wniosku zapisane **przed** uruchomieniem (`perf-results/docs-consolidation/nav-eval/answer-key.md`).

| Zadanie | OLD | NEW |
|---|---:|---:|
| Q1 aktualny stan | 1 (brak hasha ostatniego commita; nieaktualne sekcje „Faza”, „Blokery”, `origin/main = 0b20bed`) | 2 |
| Q2 wymagania publikacyjne | 2 (dwie różne kolejności kroków w HANDOFF) | 2 |
| Q3 zakres autoryzacji przechwytywania | 2 | 2 |
| Q4 historyczna decyzja (D-048) | 2 | 2 (wiersz indeksu → archiwum) |
| Q5 ograniczenia przed rzeczywistymi aplikacjami | 2 | 2 |
| Q6 procedura diagnostyczna | 2 | 2 |
| Q7 wymagania źródeł i skrótów | 2 (brak wymagań skrótów — zgodnie z kluczem) | 2 (sekcja W) |
| **Suma** | **13/14** | **14/14** |

Reguła zapisana przed uruchomieniem: NEW „nie gorszy”, gdy suma ≥ OLD − 1 i brak 0 w Q2/Q3/Q5 — **spełniona**. Liczby raportowane przez środowisko dla tych dwóch przebiegów (bez wniosku o oszczędności, n = 1): OLD 35 wywołań narzędzi, 135 s; NEW 25 wywołań, 124 s. Recenzent OLD musiał czytać `PROJECT_STATE` i `HANDOFF` stronami (powyżej limitu pojedynczego odczytu). Uwagi recenzenta NEW wykorzystano: usunięto zbędny znacznik w HANDOFF, poprawiono etykietę odnośnika i dopisano D-109 przy dawnej zasadzie commita w QUALITY_GATES; starsze niespójności spoza zakresu — L-247.

## 7. Wymagania produktowe: źródła obrazu i skróty

**Stan rzeczywisty (zweryfikowany w kodzie)** — [REQUIREMENTS W.0](../REQUIREMENTS.md#w-źródła-przechwytywania-i-skróty-klawiszowe-wymagania-właściciela-2026-12-11):

| Funkcja | Stan |
|---|---|
| Automatyczne wykrywanie gier | częściowo (silnik klasyfikacji i tracker bez integracji z nagrywaniem; test rzeczywistej gry NOT RUN — D-149) |
| Przechwytywanie wybranego okna | częściowo (WGC wyłącznie okna własnego procesu testowego; brak listy i interfejsu wyboru) |
| Lista okien | częściowo, do innego celu (enumeracja w `game-discovery` do klasyfikacji) |
| Przechwytywanie monitora | tylko PoC (P01-A); w produkcie zabronione testem `source_rule.rs` |
| Ręczne nagrywanie / Instant Replay dla okna i monitora | nie istnieje (Phase 07 NOT STARTED) |
| Konfigurowalne skróty | nieuwzględnione (brak kodu; wcześniej tylko REQ-REP-01) |

**Nowe wymagania** (D-233, D-234; bez duplikatów — rozszerzają REQ-CAP-01, REQ-SRC-01, REQ-SWT-01/02, REQ-REP-01 z odsyłaczami): W.1 REQ-SRC-04 (trzy równorzędne tryby, wspólny model i silnik), REQ-SRC-07 (brak automatycznego przełączania, ekran nie jest fallbackiem), REQ-SRC-10 (wybór obrazu ≠ zgoda na audio), REQ-SRC-11 (ręczne nagrywanie i Instant Replay dla wszystkich trybów, bez niejawnej zmiany źródła); W.2 REQ-SRC-05/06/12 (wybór okna, cykl życia, lista bez przechwytywania i bez zapisu tytułów); W.3 REQ-SRC-08/09 (wybór konkretnego monitora, scenariusze; kompozytor wszystkich monitorów poza zakresem); W.4 REQ-HKY-01…08 (konfiguracja, indywidualne i główne wyłączanie bez utraty przypisań, akcje bez pauzy bez kontraktu, bez domyślnych kombinacji bez decyzji, globalne, konflikty bez niejawnego zastępowania, auto-repeat, wyrejestrowanie, UI działa bez skrótów, bez keyloggingu, brak deklaracji zgodności bez testów). Wszystkie: ZAPLANOWANE; nic nie zaimplementowano (rejestracji skrótów nie dodano).

**ROADMAP** (D-235, rekomendacja do decyzji koordynatora; bez sztucznych numerów zadań, historyczne zakresy bez zmian): Phase 06 kroki 06-E mikrofon → 06-F wspólny model źródła → 06-G ręczny wybór okna → 06-I skróty (minimum start/stop) → 06-H monitor → Phase 07 etap 1 (Instant Replay dla okna i monitora) → 06-J automatyczne gry (warunek D-149) → Phase 07 etap 2 (gry; dopiero wtedy faza zamknięta) → UI. Wymaganie (REQUIREMENTS) ≠ plan (ROADMAP) ≠ weryfikacja (raport fazy z dowodem).

## 8. Zachowanie reguł — gdzie są teraz

| Reguła (dawne miejsce) | Nowe miejsce | Kontrola |
|---|---|---|
| Protokół startu i zakończenia (CLAUDE) | `CLAUDE.md` | G-START, G-END |
| Statusy PASS/FAIL/…, brak wymyślonych wyników (CLAUDE) | `CLAUDE.md` | G-STATUS, G-NOFAKE |
| Zakaz kolejnej fazy bez polecenia (CLAUDE) | `CLAUDE.md` | G-NEXT |
| D-109/D-112, właściciel nie testuje, lista działań wymagających zgody właściciela (CLAUDE) | `CLAUDE.md` | G-D109, G-OWNERTEST, G-CONSENT (cała lista) |
| Zakres autoryzacji przechwytywania, pełna lista „nigdy bez osobnej autoryzacji”, brak pulpitu, D-149 (CLAUDE, PROJECT_STATE) | `CLAUDE.md` + `PROJECT_STATE` §Autoryzacje | G-CAPTURE, G-CAPTURE-NEVER (cała lista), G-NODESKTOP, G-D149 |
| GitHub: repo, trailery, Actions, historia, licencja (CLAUDE) | `CLAUDE.md` (skrót) + `PUBLICATION.md` §1 (dosłownie) | G-REMOTE, G-TRAILER, G-ACTIONS, G-HISTORY, G-LICENSE, G-PUB-IDENT, G-PUB-PRIV; Q-20 |
| Nie zamykać aplikacji użytkownika (CLAUDE) | `CLAUDE.md` | G-NOKILL |
| AGENTS §4c (GitHub, pkt 1–10) | `PUBLICATION.md` §2 (dosłownie) | G-PUB-ORDER; P01…P15 |
| AGENTS §4c (migawka, budżet), §4b, §4d, §4e, §4f | `EVIDENCE.md` (dosłownie) | G-EV-SNAP, G-EV-FROZEN, G-EV-CRIT, G-EV-RES |
| Obowiązkowy odczyt przed operacją | `AGENTS.md` §2a (dodane wiersze: `gh auth`/`gh api`/konto; testy zależne od mechanizmów systemowych) | G-READTABLE, G-READ-EVID, G-READ-PUB, G-READ-GH, G-READ-DIAG, G-READ-CAP, G-READ-UNSAFE, G-READ-ARCH (każdy: konkretny wiersz w sekcji §2a) |
| D-013, PowerShell (aliasy, `-LiteralPath`, usuwanie) | `AGENTS.md` §3/§4a (dosłownie) | G-D013, G-ALIAS, G-LITERAL, G-NODESTR |
| Historia stanu, publikacji, zadań | `docs/archive/2026-12-11/` | DOC-10 A2 |

## 9. Review, bramki, publikacja

**Niezależny review (dwie osie, recenzenci ze świeżym kontekstem, tylko odczyt).**

*Oś B — wymagania i ROADMAP:* pokrycie wszystkich punktów 7.1–7.7 potwierdzone; ID unikalne; brak autoryzacji przechwytywania i brak sugestii istniejącej implementacji. Ustalenia istotne i poprawki: (1) W.0 błędnie przypisywał PoC przechwytywanie monitora przez WGC — poprawiono (tylko DXGI Desktop Duplication, scenariusz A12, Task 003); (2) kolejność Phase 07 przed 06-J była sprzeczna z akceptacją REQ-SRC-11 — Phase 07 akceptowana etapami (okno i monitor, potem gry), zależność w tabeli faz, D-235 i raport uzgodnione; (3) REQ-SRC-11 i REQ-SRC-07 sprzeczne z automatycznym trybem gier (REQ-SWT-02) — zawężone do trybów ręcznych; (4) REQ-HKY-07 osłabiał wymóg standardowych mechanizmów — wymagany standardowy mechanizm rejestracji, hak niskopoziomowy tylko jako wyjątek z ADR; (5) scenariusze REQ-SRC-06/09 bez oczekiwanego wyniku — wynik ustala ADR kroku przed implementacją, niezmienne minimum dopisane, minimalizacja = utrata źródła w obecnym kodzie odnotowana; (6) status Phase 01 przepisany bez decyzji — przywrócono status historyczny (W TOKU, żaden etap nie usunięty, D-036, D-044). Drobne: przywrócono usunięte elementy planu (wykrywanie gier w Phase 07, „wszystkie scenariusze” w Phase 08, zależność Phase 03 od 01-G, zgoda na Rust w Phase 01), 06-D = Task 030 (Task 031 jako uzupełnienie), warunki wstępne 06-G (zmiana reguły tożsamości, zgoda na listę okien właściciela), skrót bez źródła nie wybiera monitora, tożsamość monitora przed automatycznym wznowieniem, podgląd = przechwytywanie wybranego okna, czarna lista przed wyborem ręcznym, konflikty z istniejącymi skrótami w aplikacji, „pulpit” = jeden monitor, faza REQ-SRC-04, sformułowanie REQ-REP-01.

*Oś A — integralność migracji i DOC-10:* potwierdzono dosłowność archiwum (blob Git kopii = `HEAD:`, 174 wiersze bajt w bajt), niezmienione pozostałe wiersze rejestrów, brak zmian historycznych FAIL i zakresów akceptacji, obecność wszystkich wiążących reguł w dokumentach czytanych obowiązkowo, zgodność tabeli komponentów z `crates/`. Ustalenia istotne i poprawki: (1) 20 decyzji o statusie innym niż ostateczny („Rekomendowana” pisane małymi literami, „do przeglądu”, „PODJĘTA-W-FAZIE”, propozycje do decyzji koordynatora) zarchiwizowano wbrew regule — przywrócono ich pełne, dosłowne wiersze, regułę doprecyzowano w ADR 0064, nagłówku `DECISIONS.md`, archiwum README i raporcie; (2) zabezpieczenia tabeli §2a sprawdzały tylko obecność odnośnika w pliku, a DI-7 usuwał wszystkie wystąpienia naraz — teraz każdy wiersz §2a (EVIDENCE, PUBLICATION, DIAGNOSE, przechwytywanie, `unsafe`, archiwum, nowy wiersz `gh auth`/`gh api`) jest sprawdzany w obrębie sekcji, dodano G-CAPTURE-NEVER i G-CONSENT (całe listy z `CLAUDE.md`), przypadki DI-7, DI-12, DI-16 usuwają pojedynczy wiersz lub element. Drobne: pliki wierszy archiwum objęte skrótem całego pliku i ścieżki manifestu ograniczone do `docs/archive/` (wyłączenie D-237 nie jest szersze niż ochrona skrótem; DI-14, DI-15); wiersz indeksu bez wpisu w manifeście wykrywany (A5, DI-13); w §2a dodano operacje na koncie GitHub i pisanie testów zależnych od mechanizmów systemowych; autoryzacja odczytu listy urządzeń audio oznaczona w `PROJECT_STATE` jako jednorazowa i zużyta; W.0 oznaczona jako migawka z datą (bieżący stan — `PROJECT_STATE`); HANDOFF zgodny z `PROJECT_STATE` co do bieżącej pracy; w protokole zakończenia przywrócono „miejsce, od którego zacznie kolejna sesja”; poprawione etykiety odnośników. Pozostawione jawnie: manifest nie jest kotwiczony w historii Git, `L-01`/`L-001`, brak kontroli luk numeracji R, ograniczony zakres listy G1 — L-248.

**Bramki:**

- `check-docs -Mode All -CommitDelta 1` (przebieg deweloperski po poprawkach): kod 0, FAIL 0.
- `test-publication` — wymagany z zależności (`check-publication.ps1` P13 uruchamia zmieniony `check-docs.ps1`): **82 przypadki, 0 niezgodnych z oczekiwaniem**, kod 0, 229 s (przez `budget-ledger`/`resource-guard`). Wcześniejsze wywołanie zakończyło się po 3 s kodem 64 z powodu błędnego przekazania argumentów (`-ArgumentList` jako tablica zamiast jednego ciągu) — testy nie zostały uruchomione; zapis w rejestrze budżetu i logu zachowany.

- `test-publication` ponownie po poprawkach review (zmieniony moduł DOC-10 w łańcuchu P13): **82 przypadki, 0 niezgodnych**, kod 0, 229 s.
- Pełne `test-gates -CommitDelta 1` (raz, przez `budget-ledger`/`resource-guard`, limit 1800 s): **142 przypadki, 0 niezgodnych z oczekiwaniem**, kod 0, 1002 s; D11 potwierdza `-CommitDelta 1` dla P0 i D1; DI-1…DI-16 i N6A PASS (`perf-results/docs-consolidation/gate-negative-tests.json`).
- Kolejność dalej: końcowy pełny Strict `quality.ps1 -Mode full -Strict -CommitDelta 1` → integralność dowodów (`freeze-measurement -Action Check`) → migawka końcowa → Authorize (D-109) → PreCommit → commit 30 → PrePush → push. Bramek nie powtarza się do skutku.

Sekcja uzupełniana wynikami w kolejności wykonania; wynik końcowego Strict, hash drzewa i migawka końcowa są w lokalnych dowodach `perf-results/docs-consolidation/` i w raporcie końcowym (dowód Strict jest związany z drzewem, więc nie wpisuje się go do pliku, który to drzewo tworzy).

## 10. Przygotowanie Task 032 (mikrofon) — bez identyfikatorów urządzeń

Wykonano wyłącznie odczyt listy punktów końcowych wejścia audio (`IMMDeviceEnumerator::EnumAudioEndpoints`, `GetDefaultAudioEndpoint`, nazwa z magazynu właściwości; **bez** aktywacji klienta audio, otwierania strumienia, pobierania próbek, odtwarzania i zmiany ustawień). Wynik z identyfikatorami i nazwami — wyłącznie lokalnie (`perf-results/docs-consolidation/mic/`, ignorowane przez Git) i w raporcie końcowym dla koordynatora.

- Aktywne urządzenie wejściowe: **jedno** — wirtualne urządzenie oprogramowania audio firmy trzeciej; jest domyślne we wszystkich trzech rolach. Fizyczny mikrofon zestawu słuchawkowego — „nieobecny” (niepodłączony); mikrofon wbudowany i pozostałe wejścia — wyłączone lub nieobecne.
- **Urządzenia nie wybrano automatycznie.** Rekomendacja i warunki autoryzacji — raport końcowy; wybór i podłączenie lub włączenie urządzenia należy do właściciela (włączenie wyłączonego urządzenia = zmiana ustawień Windows, wymaga zgody).

## 11. Retrospektywa (RETRO)

1. Nawigacja: stary zestaw startowy wymagał stronicowanego odczytu `PROJECT_STATE`/`HANDOFF`; status w pięciu miejscach dawał sprzeczności (L-243) — teraz jedno źródło i DOC-09.
2. Brakująca kontrola: usunięcie nieprzywoływanej decyzji lub zabezpieczenia było niewykrywalne — DOC-10 z dowodem mutacyjnym.
3. Ekonomia narzędzi: przypadki DOC-10 w pamięci (bez kopii drzewa), jeden przypadek end-to-end (N6A).
4. Pułapka: pierwotne nazwy plików archiwum powtarzały pełny wzorzec ID na obu końcach zakresu, więc DOC-08 widział nieistniejącą decyzję — nazwy archiwum skrócono (`D-200-299.md`).
5. Instrukcje: reguły mechaniczne (zabezpieczenia) przeniesione do listy kontrolnej skryptu zamiast powtarzania prozy.
6. Rekomendacja: przegląd statusów rekomendacji D-054…D-096 i porządkowanie QUALITY_GATES (L-244, L-247) — osobne zadanie.
