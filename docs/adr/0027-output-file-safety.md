# ADR 0027 — Bezpieczeństwo pliku wyjściowego (D-070)

Status: **REKOMENDOWANY — realizacja Task 013 (lokalna, do przeglądu koordynatora)**. Data: 2026-12-03. Dotyczy `edit-core::savesafe` i `editor::save`.

## Decyzja (protokół zapisu)

1. **Oryginał jest tylko czytany.** `SourceGuard` (rozmiar + czas modyfikacji) jest zdejmowany przed skanem, sprawdzany po skanie i **jeszcze raz tuż przed publikacją**; zmiana pliku w trakcie = błąd, nic nie jest publikowane.
2. **Nigdy nie nadpisujemy istniejącego pliku.** Kolizja nazwy (w tym z plikiem użytkownika) kończy się odmową z komunikatem. Nazwa docelowa jest sprawdzana (`check_name`): bez separatorów, bez nazw urządzeń Windows (`CON`, `NUL`…), bez kropek/spacji na końcu, nie może równać się nazwie źródła.
3. **Plik tymczasowy w folderze docelowym** (ten sam wolumin): `.nazwa.mf-tmp-<pid>-<n>-<nanos>.part`, tworzony z `create_new`, usuwany przy `Drop` **wyłącznie** gdy nazwa ma ten kształt i leży w tym katalogu. Zapis → **weryfikacja odczytem** (liczba pakietów, klatka kluczowa na początku, dokładne znaczniki czasu, rozmiar) → publikacja.
4. **Publikacja bez nadpisania**: `hard_link` temp → nazwa docelowa (kończy się błędem, gdy nazwa istnieje), potem usunięcie temp; rezerwa: rezerwacja nazwy (`create_new`) i zamiana, gdy system plików nie zna linków twardych. Plik końcowy nigdy nie jest częściowy.
5. **Miejsce na dysku** sprawdzane przed zapisem (oszacowanie z planu + margines; `GetDiskFreeSpaceExW`); brak miejsca = czytelny błąd, nic nie powstaje.
6. **Anulowanie** jest kooperacyjne (`CancelToken`), sprawdzane w pętli remuxu i weryfikacji; po anulowaniu plik tymczasowy jest usuwany, a w oknie zamknięcie podczas zapisu najpierw anuluje zapis.
7. **Awaria procesu** (zabicie w trakcie zapisu): plik końcowy nie powstaje, oryginał jest nietknięty, a **pozostaje własny plik `.part`** — aplikacja nie czyści go automatycznie po restarcie (nie wolno jej usuwać plików, których nie jest pewna); L-81. Scenariusz EDIT-11 to wykazuje.
8. Brak dowiązań symbolicznych do źródła; zapis nie dotyka folderu poza docelowym.

## Konsekwencje

* Najgorszy skutek błędu to nieużyteczny plik `.part` obok nagrań, nigdy utrata ani nadpisanie nagrania.
* Zapis do folderu biblioteki powoduje ograniczoną aktualizację: skan folderu sonduje tylko nowe lub zmienione pliki; nowy klip dostaje własną tożsamość i **nie dziedziczy** ulubionych ani gry (EDIT-13).
