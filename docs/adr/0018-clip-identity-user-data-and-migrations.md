# ADR 0018 — Tożsamość klipu, dane użytkownika poza wierszami indeksu i migracje schematu (D-055)

Status: **Accepted jako zasada dla `crates/library`** (agent, Task 010; do przeglądu koordynatora). Data: 2026-12-02. Rozszerza [ADR 0013](0013-library-storage-sqlite.md) (SQLite) o schemat v2.

## Kontekst

W Phase 02-A ulubione i „gra ustawiona przez użytkownika” były powiązane z wierszem klipu (`clip_user.clip_id`). Usunięcie folderu z biblioteki kasowało wiersze klipów, a razem z nimi dane użytkownika (L-55): użytkownik, który usunął i ponownie dodał folder, tracił ulubione. Task 010 wymaga: dane użytkownika przeżywają usunięcie lub niedostępność folderu; ponowne dodanie je odzyskuje; nakładające się foldery nie dublują danych; stabilna tożsamość klipu bez tanich skrótów typu „ta sama ścieżka = ten sam klip” i bez kosztownego haszowania w wątku UI; migracja v1→v2 transakcyjna, odporna na przerwanie.

## Decyzja

1. **Dane użytkownika w osobnej tabeli `user_data(identity PRIMARY KEY …)` bez klucza obcego do `clips`.** Wiersze indeksu (`clips`) można usuwać i odtwarzać; dane użytkownika zostają, a do nowego wiersza trafiają przez `clips.identity`. Wiersze bez klipu (osierocone) są **zachowywane**; usuwa je wyłącznie jawna operacja (`Library::purge_orphaned_user_data`, liczba: `orphaned_user_data_count`) — nigdy skan, zamknięcie ani usunięcie folderu.
2. **Tożsamość klipu** (`crates/library/src/identity.rs`), od najsilniejszej: `fp1-<rozmiar>-<hash>` — odcisk treści: rozmiar + 128-bitowy hash (dwa przebiegi FNV-1a) pierwszych i ostatnich 64 KiB pliku (≤ 128 KiB odczytu na plik, nigdy cały film), liczony na wątkach sondy skanera, **nie** na wątku UI; `weak-<klucz ścieżki>-<rozmiar>-<data>` gdy odcisku nie da się odczytać (plik zablokowany, błąd I/O) — wiąże dane ze **ścieżką w tym stanie**, więc żadna zmiana nie przenosi danych przypadkiem; `wip-<klucz ścieżki>` dla pliku zmodyfikowanego przed chwilą (jeszcze zapisywanego) — zamieniany na odcisk, gdy plik się ustabilizuje pod tą samą ścieżką; `legacy-<uid>` dla wierszy po migracji z v1.
3. **Przenoszenie danych z tożsamości tymczasowej na odcisk (`rekey`) tylko wtedy, gdy jest udowodnione, że to ten sam plik:** `legacy-` dopiero gdy rozmiar i data pliku zgadzają się z zapisem ze skanu v1 (`same_file`); `weak-` gdy opisuje dokładnie ten stan tej ścieżki; `wip-` gdy to ta sama ścieżka. Plik, który zmienił się po zapisie v1, **nie dziedziczy** danych — stają się osierocone i nie są kasowane.
4. **Zmiana nazwy lub przeniesienie** pliku (ta sama treść) zachowuje dane; **zastąpienie innym filmem pod tą samą ścieżką** ich nie dziedziczy; **kopia** to ta sama treść i widzi te same dane (jeden rekord, nie jeden na kopię).
5. **Migracje:** lista `MIGRATIONS`, każda w osobnej transakcji `IMMEDIATE` z podniesieniem `user_version` wewnątrz niej (przerwanie = poprzednia wersja i dane nietknięte; następne otwarcie kończy migrację); przed migracją istniejącej bazy wykonywana jest migawka `VACUUM INTO` (`library.db.bak-vN-<czas>`; spójna z WAL); plik nowszy niż ostatnia migracja → `SchemaTooNew` (odmowa, bez zmian). `Library::backup_to` tworzy spójną kopię na żądanie (odmawia nadpisania istniejącego pliku).

## Konsekwencje

- Pierwszy skan po migracji v1→v2 odczytuje po ≤ 128 KiB każdego pliku, żeby zastąpić tożsamości `legacy-`; koszt rośnie liniowo z liczbą klipów i jest raportowany (`identity_resolved` / `identity_unresolved`). Pliki, których odcisku nie dało się odczytać, zostają ze słabą tożsamością do następnego skanu.
- Dane osierocone zajmują miejsce, dopóki użytkownik jawnie ich nie wyczyści; UI nie ma jeszcze ekranu ich przeglądu (liczba dostępna w API).
- Odcisk jest dowodem pośrednim, nie matematycznym: dwa różne pliki o tym samym rozmiarze, początku i końcu zostałyby uznane za ten sam klip (konsekwencja: wspólny znacznik ulubionego). Nie rozpoznajemy klipu **edytowanego** (zmieniony rozmiar/treść) jako tego samego — to cecha, nie błąd (edytor tworzy nowy plik).
- Klucz miniatury nadal używa `uid`, nie tożsamości (zob. [ADR 0017](0017-data-location-and-native-folder-dialog.md)).

## Weryfikacja / warunki ponownej oceny

Testy `crates/library/tests/userdata.rs` (13), `identity.rs` (5), `storage.rs` (m.in. migracje w miejscu, wycofanie przy błędzie, `SchemaTooNew`): usunięcie i ponowne dodanie folderu, niedostępny folder, nakładające się foldery, jawne czyszczenie, zmiana nazwy / zastąpienie / kopia, plik w trakcie zapisu, migracja v1→v2 z migawką, zmieniony plik, przerwana migracja, kopia spójna z WAL, otwarcie po nagłym zakończeniu. Ponowna ocena: edycja klipów (potrzebna reguła „klip pochodny”), znaczniki/kolekcje (kolejne kolumny w `user_data`), bardzo duże biblioteki (koszt pierwszego skanu v2).
