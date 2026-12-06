# ADR 0032 — Rejestr zapisów w toku i odzyskiwanie po awarii (D-077; rozwija 0027, rozstrzyga L-81)

Status: **REKOMENDOWANY — realizacja Task 014 (lokalna, do przeglądu koordynatora)**. Data: 2026-12-03. Dotyczy `crates/edit-core/src/recovery.rs`, `savesafe.rs`, `crates/editor/src/jobs.rs`, interfejsu (`unfinished_ui`).

## Decyzja

1. **Trwały rejestr** (jeden mały plik na zapis w `<dane>\jobs\`): wpis powstaje **przed** utworzeniem pliku tymczasowego `.nazwa.mf-tmp-<pid>-<n>-<czas>.part`, zawiera właściciela (**pid + czas utworzenia procesu**, nie sam pid — odporność na ponowne użycie pid, L-87), ścieżkę i stan. Wpis jest usuwany po opublikowaniu albo po sprzątnięciu przez właściciela.
2. **Przy starcie:** wpisy klasyfikowane jako `Active` (właściciel żyje — nie dotykać), `Abandoned` (właściciel nie żyje, plik jest zwykłym plikiem o pasującej nazwie), `Stale` (wpis bez pliku), `Ambiguous` (cokolwiek innego: link, inna nazwa, uszkodzony wpis).
3. **Usuwanie wyłącznie za zgodą użytkownika** (przycisk „Usuń niedokończone pliki”), tylko dla `Abandoned` i tylko plików, o których **udowodniono**, że są własne (zwykły plik, pasująca nazwa tymczasowa, wpis zgodny). Nigdy: plik użytkownika, obcy `.part`, `Active`, `Ambiguous`. Niedokończony plik **nigdy nie jest publikowany ani wznawiany** (brak dowodu kompletności).
4. **Weryfikacja nie opiera się na kodzie wyjścia, rozmiarze ani deklarowanym czasie:** zapis szybki — porównanie pakietów (zgodność z planem); zapis dokładny — rozpoznawalne klatki i sygnały audio (ADR 0030).
5. **Wiele klipów (osobne pliki):** częściowy sukces jest dozwolony i opisany — opublikowane pliki zostają, niepowodzenie zatrzymuje kolejne; **brak atomowości całego zestawu** (nie deklarujemy jej); dobre pliki użytkownika nigdy nie są usuwane przy błędzie kolejnego.
6. Kolizje po rozpoczęciu zapisu, zmiana źródła, dowiązania, brak miejsca, anulowanie: ADR 0027 (publikacja przez `hard_link` bez nadpisania; zmiana źródła = odmowa; link pod nazwą docelową = odmowa).

## Weryfikacja

Testy jednostkowe `recovery` (8) i `savesafe`; scenariusze `scripts/run-task014-safety.ps1`: 9/9 PASS (EDIT-21a–e, 22, 23a, 24, 26). **NOT RUN:** pełny dysk naprawdę (tylko test jednostkowy z wstrzykniętą funkcją wolnego miejsca) — EDIT-21 „brak miejsca” w wersji rzeczywistej.
