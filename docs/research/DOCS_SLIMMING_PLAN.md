# Plan odchudzenia dokumentacji startowej (Task 031 §3) — PROPOZYCJA do osobnej akceptacji koordynatora

Status: **plan, nie wykonany.** W Task 031 nie reorganizowano dokumentacji i nie usunięto żadnego ADR, decyzji, ograniczenia ani dowodu. Wszystkie liczby poniżej to rozmiary plików w bajtach (`wc -c`, drzewo robocze Task 031, 2026-12-11). Oszczędności tokenów **nie zmierzono** — podane są wyłącznie rozmiary szacowane.

## 1. Stan obecny (zmierzone)

| Plik | Rozmiar | Rola dziś |
|---|---:|---|
| `CLAUDE.md` | 22 881 B | instrukcje startowe + długi akapit historii publikacji |
| `AGENTS.md` | 21 956 B | mapa źródeł prawdy + zasady |
| `docs/PROJECT_STATE.md` | 74 780 B | stan + sekcje „Stan po Task NNN” od Task 008 |
| `docs/HANDOFF.md` | 79 919 B | przekazanie + historia zadań |
| `docs/ROADMAP.md` | 29 803 B | plan faz + historia |
| `docs/QUALITY_GATES.md` | 30 649 B | definicje bramek (referencja) |
| **zestaw startowy (6 plików)** | **259 988 B** | czytany w całości na początku sesji (CLAUDE.md, kroki 1–5) |
| `docs/DECISIONS.md` | 131 366 B | 218 decyzji (wiersze tabeli z pełną treścią) |
| `docs/KNOWN_ISSUES.md` | 211 125 B | 19 ryzyk R-xx, 243 ograniczenia L-xx (otwarte i zamknięte razem) |
| razem z rejestrami | 602 479 B | — |

Szacunek koordynatora (≈ 539 KB) obejmuje inny zestaw plików niż powyższy. Różnica wynika z zakresu, nie z pomiaru. Cała dokumentacja `docs/**/*.md`: 126 plików, 2 407 970 B.

## 2. Cel (szacunek, nie pomiar)

| Plik | Cel | Jak |
|---|---:|---|
| `CLAUDE.md` | ≤ 6 KB | protokoły startu i końca, twarde reguły, odnośniki; historia publikacji → `PROJECT_STATE.md` / archiwum |
| `AGENTS.md` | ≤ 10 KB | mapa źródeł prawdy, zasady pracy; procedury tylko jako odnośniki |
| `PROJECT_STATE.md` | ≤ 12 KB | **jedyne główne źródło bieżącego stanu**: bieżące zadanie, ostatni commit, liczba commitów, bramki, otwarte blokery; sekcje „Stan po Task NNN” → archiwum |
| `HANDOFF.md` | ≤ 6 KB | tylko: gdzie jesteśmy, następny krok, pułapki; bez powtarzania stanu |
| `ROADMAP.md` | ≤ 12 KB | fazy przyszłe i bieżąca; zakończone → jedna linia z odnośnikiem do raportu fazy |
| `QUALITY_GATES.md` | bez zmian (≈ 31 KB) | referencja, czytana przy pracy z bramkami |
| **zestaw startowy** | **≈ 77 KB** | (≈ 30 % obecnego; szacunek) |
| `DECISIONS.md` | ≈ 35 KB | indeks: jedna linia na decyzję (ID, skrót, status, odnośnik); pełna treść w archiwum |
| `KNOWN_ISSUES.md` | ≈ 60 KB | otwarte pozycje w pełnej treści, zamknięte jako jedna linia z odnośnikiem; pełna treść zamkniętych w archiwum |

Rejestry są czytane **na żądanie** (po ID), nie przy każdym starcie.

## 3. Archiwum bez utraty ID

- `docs/archive/` z plikami tylko do dopisywania: `STATE_HISTORY.md` (sekcje „Stan po Task NNN” w niezmienionej treści), `HANDOFF_HISTORY.md`, `decisions/D-001-D-099.md`, `D-100-D-199.md`, …, `issues/L-001-L-099.md`, ….
- Przenoszenie **dosłowne** (bez redakcji). Każdy przeniesiony wpis zostawia w pliku źródłowym wiersz indeksu z tym samym ID.
- Kontrola integralności (nowa, z dowodem wykrywania przed przyjęciem): zbiór ID przed i po przeniesieniu jest identyczny. Skrót SHA-256 treści przeniesionej równa się skrótowi wyciętego fragmentu (zapis w `docs/archive/MANIFEST.md`). Żadne ID nie występuje dwa razy jako definicja.

## 4. Zależności skryptów od obecnego układu (sprawdzone w Task 031)

| Kontrola | Zależność | Wymagana zmiana przy reorganizacji |
|---|---|---|
| DOC-01 (`check-docs.ps1`) | lista wymaganych plików; próg ≥ 1200 B (poza `CHANGELOG.md`, `docs/adr/README.md`) | brak (pliki zostają); nowe pliki archiwum ≥ 1200 B |
| DOC-03 | wszystkie odnośniki i kotwice we wszystkich `*.md` | przenoszone sekcje zmieniają kotwice → przepisać odnośniki przychodzące albo zostawić krótkie sekcje-przekierowania; DOC-03 wykryje każdy przeoczony |
| DOC-08 | definicje `R-xx` tylko w wierszach `KNOWN_ISSUES.md`, `D-xxx` tylko w `DECISIONS.md`, `REQ-*` w `REQUIREMENTS.md` | jeśli definicje trafią do archiwum: rozszerzyć `getDefined` o listę plików archiwum + przypadki negatywne w `test-gates.ps1` (ID zdefiniowane wyłącznie w archiwum, ID zdublowane); prościej: wiersz indeksu zostaje definicją |
| DOC-07 | linia „Liczba commitów: N” w `PROJECT_STATE.md` | zachować dosłownie |
| DOC-09 (`mf-docs-guard.ps1`) | wiersz statusu `PROJECT_STATE.md` nazywa najnowsze zadanie; brak sklejonych akapitów | zachować format wiersza statusu; przypadki DG-* w `test-gates.ps1` bez zmian |
| `check-publication.ps1` / `test-publication.ps1` | decyzja delegacji (D-109) zdefiniowana wierszem w `DECISIONS.md`; kontrole dokumentów zakresu | wiersz indeksu D-109 musi pozostać w `DECISIONS.md` (lub zmiana skryptu + PUB-* testy) |
| `test-gates.ps1` N6 | dopisuje uszkodzoną kotwicę do `docs/HANDOFF.md` | brak (plik zostaje) |
| `mf-store.ps1`, `freeze-measurement.ps1` | całe drzewo / zamrożone artefakty | brak |

## 5. Kolejność proponowanego wykonania (osobne zadanie)

1. Migawka startowa.
2. Kontrola integralności archiwum z testem negatywnym.
3. Przeniesienie historii `PROJECT_STATE` i `HANDOFF`.
4. Indeks `DECISIONS`.
5. Indeks `KNOWN_ISSUES` (zamknięte).
6. Skrócenie `CLAUDE.md` / `AGENTS.md` / `ROADMAP.md`.
7. Pełne `check-docs -Mode All`, `test-gates`, Strict.
8. Migawka końcowa.

Szacowany koszt: 1500–2500 s aktywnej pracy plus jedna pełna bramka.

Ryzyka:
- utrata kontekstu historycznego, który dziś bywa potrzebny — łagodzenie: archiwum dosłowne + indeks;
- przerwanie odnośników — wykrywa DOC-03;
- dwa źródła stanu w okresie przejściowym — przejście jednym zestawem zmian.
