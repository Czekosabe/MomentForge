# Rejestr dostępu do funkcji (Task 056, D-315, REQ-UX-ACCESS-01)

**Zasada właściciela (obowiązuje każdą zmianę wyglądu):** zmiana wyglądu zachowuje wszystkie istniejące funkcje użytkownika, ich warianty, parametry, skróty, zapisane dane i zabezpieczenia. Funkcje wolno **przenosić i grupować**. Usunięcie funkcji, ograniczenie wariantu, odcięcie drogi do niej albo zastąpienie jej atrapą wymaga **osobnej, jawnej decyzji właściciela** zapisanej w [DECISIONS.md](../DECISIONS.md). Milczenie, brak elementu w makiecie albo trudność dopasowania do stylu **nie są** taką decyzją.

## Pliki

| Plik | Rola |
|---|---|
| `register.psv` | rejestr: jeden wiersz na punkt (ID + podpunkt), pola rozdzielone `\|` |
| `baseline-ids.txt` | **zamrożona** lista ID+Sub; zmiana tylko razem z decyzją właściciela, widoczna w różnicy Git |
| `crates/library-app/src/feature_access.rs` | test spójności (część zwykłego `cargo test`, więc bramki Q-07/quick) |
| `crates/library-app/src/app/tree_tests.rs` | testy drzewa widoków prawdziwej aplikacji w pamięci (wejście z Startu przez przyciski, menu i skróty) |

## Kolumny `register.psv`

`ID|Sub|Funkcja|Warunek dostępności|Droga w bazie 0b98c3e|Stan po 055, przed poprawką|Droga od Startu (po poprawce)|Los|Dowód|Uwagi`

* **Los** (wyłącznie): `zachowano`, `przeniesiono`, `przywrócono`, `dodano`, `wycofano` (tylko z numerem `D-…` decyzji właściciela w Uwagach).
* **Wynik** (PASS/FAIL/BLOCKED/NOT RUN) **nie jest** zapisany w rejestrze: powstaje z przebiegu testów (`perf-results/<zadanie>/results/tree.psv`, lokalnie). Los i wynik to dwie osobne rzeczy.
* **Dowód:** `tree:<test>` (droga i skutek w drzewie widoków; wiersz musi być „zgłoszony” przez ten test: `claim(&t, "<test>", &["ID", …])`), `code:<test>` (istniejący test kodu), `none` (wtedy Uwagi zaczynają się od `NOT RUN` i podają powód).
* **Droga:** skróty `LIB` (ekran Biblioteka), `LIB/TOP` (górny pasek: szukaj, sortuj, grupuj, układ, filtry, odśwież), `LIB/F` (lewy panel: foldery, widoki, kolekcje, tagi), `LIB/V` (widoki gotowe), `LIB/PV` (do 056: prawy panel podglądu; od 057 nie istnieje — patrz `LIB/SEL` i `Odtwarzacz`), `LIB/SEL` (057: pasek wybranego klipu u dołu listy: Otwórz klip, Pokaż w Eksploratorze, Edytuj klip, Szczegóły), `Odtwarzacz` (057: osobny widok klipu: obraz, przyciski pod obrazem, panel z kartami Dźwięk / Notatki i tagi / Informacje), `Edytor` (057: karty Zakresy / Odsłuch / Do pliku, „Zapis i eksport…” w nagłówku), `REC` (ekran Nagrywanie).
* Wiersze `Z-…` to funkcje znalezione w kodzie, których nie było na liście właściciela (każda ma wynik).

## Co robi test spójności

1. Każdy wpis `baseline-ids.txt` istnieje w rejestrze (usunięcie wiersza = usunięcie wpisu = widoczne w różnicy).
2. 81 numerowanych funkcji (B, O, P, E, X, N, R, U) jest w rejestrze; każdy nowy wiersz trafia też do `baseline-ids.txt` w tej samej zmianie.
3. Los należy do dozwolonych; `wycofano` wymaga numeru decyzji.
4. Każdy wiersz `tree:` ma istniejący test i jest przez niego zgłaszany; każdy `code:` wskazuje istniejący test; `none` mówi `NOT RUN`.
5. Test **nigdy nie tworzy** nowego wzorca z bieżącego interfejsu i **nie akceptuje** go: porównuje wyłącznie z listą zamrożoną.

## Jak zmieniać (każda zmiana funkcji widoczna w różnicy rejestru)

* **Dodanie funkcji:** nowy wiersz w `register.psv` + wpis w `baseline-ids.txt` + test (`tree:` lub `code:`).
* **Przeniesienie:** zmień kolumny „Droga od Startu” i „Los” (`przeniesiono`), zaktualizuj test drogi; stara droga zostaje w kolumnie „Droga w bazie”.
* **Usunięcie/ograniczenie:** tylko z decyzją właściciela (`wycofano` + `D-…`); bez niej test spójności nie zezwoli na brak wiersza.
* Przycisk lub skrót, który nie ma testu, ma `none` i `NOT RUN`: **brak testu nie jest PASS**.

## Procedura przeglądu zmiany wyglądu

[docs/procedures/UI_CHANGE_REVIEW.md](../procedures/UI_CHANGE_REVIEW.md).
