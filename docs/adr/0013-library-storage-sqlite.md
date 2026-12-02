# ADR 0013 — Magazyn biblioteki klipów: SQLite przez rusqlite (D-048)

Status: **Accepted** (decyzja właściciela, Task 009, dialog 2: „rusqlite + bundled”; szczegóły schematu i limitów — propozycja agenta, do przeglądu koordynatora). Data: 2026-12-02. Zakres: `crates/library`.

## Kontekst

Biblioteka musi trwale przechowywać indeks klipów (do dziesiątek tysięcy wpisów), foldery, dane użytkownika (gra, ulubione), metadane z sondy oraz stan wpisów (dostępny/brak/niedostępny/uszkodzony/nieobsługiwany). Wymagania: odporność na przerwanie procesu w dowolnym momencie, wersjonowany schemat z migracjami, sortowanie i filtrowanie bez ładowania całości do pamięci, stronicowanie stabilne przy zmianach, działanie lokalne bez usług, brak zależności od DLL do dystrybucji.

## Opcje

| Opcja | Za | Przeciw |
|---|---|---|
| **SQLite (rusqlite, `bundled`)** | transakcje i odzyskiwanie po awarii (WAL), indeksy, `ORDER BY ... LIMIT`, dojrzałość, domena publiczna, jeden plik | kod natywny (kompilacja C przez `cc` w buildzie), FFI wewnątrz `rusqlite` |
| Własny plik (JSON/bincode) | brak kodu natywnego | całość w pamięci, zapis całego pliku, własna obsługa awarii i migracji |
| Inna baza osadzona (sled, redb…) | czysty Rust | brak ad hoc sortowania/filtrowania po wielu kluczach — trzeba budować indeksy ręcznie; mniejsza historia użycia |

## Decyzja

SQLite przez `rusqlite = "=0.43.0"` z `default-features = false, features = ["bundled"]`. Zasady:

1. **Schemat wersjonowany** przez `PRAGMA user_version` (obecnie 1); migracje w jednej transakcji; baza nowsza niż aplikacja → jawny błąd `SchemaTooNew` (nie próbujemy jej otwierać ani „naprawiać”).
2. **WAL**, `synchronous = NORMAL`, `busy_timeout` ≈ 5 s → błąd `Busy` zamiast zawieszenia; po zamknięciu plik WAL jest obcinany.
3. **Jeden wątek zapisujący** (`LibraryService`) i **osobne połączenie tylko do odczytu** (`QueryService`) w własnym wątku; UI nigdy nie dotyka bazy.
4. **Stronicowanie `LIMIT/OFFSET`** po indeksach z kluczem sortowania uzupełnionym o `id` (porządek całkowity → stabilne strony przy powtarzalnym zapytaniu); strona ≤ 1000 wierszy, w UI 128; liczba stron w pamięci UI ograniczona (24). Koszt głębokiego `OFFSET` (rośnie liniowo z przesunięciem) jest mierzony osobno (`deep_paging_sorted_by_name` w LIB-08); stronicowanie keyset jest znaną alternatywą, jeśli pomiar pokaże problem. Aktualność odpowiedzi względem szybkich zmian wejścia zapewnia `QueryService` (generacje; starsze żądania odrzucane).
5. **Bez funkcji `cache`** rusqlite (nie wciąga `hashlink`); instrukcje używane w gorących ścieżkach trzymane jawnie (`ClipStmts`), więc zużycie pamięci jest policzalne.
6. `crates/library` ma `#![forbid(unsafe_code)]`; FFI jest wyłącznie wewnątrz `rusqlite`/`libsqlite3-sys` ([UNSAFE_INVENTORY.md](../UNSAFE_INVENTORY.md)).
7. **Dane użytkownika** (gra przypisana ręcznie, ulubione) w osobnej tabeli `clip_user`, niezależnej od wpisów skanera; usunięcie folderu z indeksu **nie usuwa plików** (nigdy nie dotykamy oryginałów).

## Konsekwencje

- Nowy kod natywny w buildzie (SQLite kompilowany z amalgamacji; wymaga kompilatora C dostępnego już dla innych zależności); brak DLL w dystrybucji.
- Znane ograniczenie (do `KNOWN_ISSUES.md`): dane użytkownika wpisów, których folder usunięto z indeksu, są tracone razem z wpisami (rekordy sierocie — decyzja o zachowaniu do osobnego zadania).
- Lokalizacja bazy: obecnie katalog `library-data` (parametr); docelowo `%LOCALAPPDATA%\MomentForge` — otwarta decyzja produktowa (nie zapisywać poza projektem bez zgody).

## Weryfikacja / warunki ponownej oceny

Kryteria LIB-01…08, LIB-15 ([raport fazy](../phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md)). Ponowna ocena, gdy pomiar pokaże, że zapytania na 50 000 wpisów nie mieszczą się w zarejestrowanych progach, albo gdy pojawi się wymaganie synchronizacji między procesami wykraczające poza WAL.

## Aktualizacja Task 010 (2026-12-02)

Schemat v2: kolumna `clips.identity` i tabela `user_data(identity PRIMARY KEY …)` bez klucza obcego (zastępuje `clip_user`); migracje transakcyjne z migawką `VACUUM INTO`. Szczegóły i uzasadnienie: [ADR 0018](0018-clip-identity-user-data-and-migrations.md). Domyślna lokalizacja bazy: [ADR 0017](0017-data-location-and-native-folder-dialog.md).
