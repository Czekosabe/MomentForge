# ADR 0050 — Autosave opisu edycji i watcher folderów biblioteki (D-100, D-101, D-102)

Status: **Rekomendowany** (Task 017-U, do przeglądu koordynatora). Funkcje są lokalne, nieopublikowane.

## Kontekst
REQ-EDT-06 (nie tracić edycji po zamknięciu lub awarii) i REQ-LIB-02 (biblioteka sama zauważa nowe, zmienione i usunięte pliki) wymagają trwałego stanu i obserwacji systemu plików. Oba muszą być ograniczone (kolejki, pamięć, wątki, procesy), nie mogą blokować UI, nie mogą dotykać oryginałów ani kasować danych użytkownika i nie mogą wymagać uprawnień administratora ani nowych zależności.

## Decyzja
1. **Opis edycji jest tekstem o wersji formatu** (`mf-edit-project v1`; `crates/edit-core/src/project.rs`): tożsamość źródła (odcisk treści `fp2-…`) i rozmiar, zakresy jako dokładne liczby wymierne, ustawienia ścieżek, wykluczenia, kursor, zoom i przewinięcie. Zapis w SQLite, tabela `edit_projects` (schemat v4; migracja tylko dodaje tabelę; sprawdzona na izolowanych bazach).
2. **Autosave** (`crates/library-app/src/autosave.rs`): jeden wątek, jedno miejsce „ostatni wygrywa” (kolejka ograniczona do 1), scalanie zmian (debounce 700 ms, najpóźniej 3 s), transakcja SQLite, numer `seq` (milisekundy · 1024) pobierany przy zgłoszeniu; zapis spóźniony względem nowszego jest **odrzucany** (`Stale`); odrzucenie edycji ma własny numer (nagrobek), więc opóźnione zapisy nie „wskrzeszą” rekordu. Zachowana edycja jest przytrzymana, a autosave wstrzymany do decyzji użytkownika. **Nie twierdzimy odporności na utratę zasilania**; najdłuższy czas niezapisanej zmiany ≈ 3 s + czas jednego zapisu.
3. **Ocena źródła zachowanej edycji** (`library::projects::judge_source`, czysta funkcja): dostępne / zmienione / brak / niedostępne / nieznane bibliotece. Zakresy nigdy nie są stosowane automatycznie do zmienionego źródła; projekt nie jest usuwany z powodu chwilowo niedostępnego dysku; udany eksport nie odrzuca projektu.
4. **Watcher** (`crates/library-app/src/{fswatch,watcher}.rs`, `crates/library/src/watch.rs`): tylko foldery jawnie dodane; jeden wątek `ReadDirectoryChangesW` na korzeń (bufor 64 KiB, `CancelIoEx` do zatrzymania), koordynator z ograniczonym zbiorem oczekujących, który scala zdarzenia; gotowość pliku = cisza + stabilny rozmiar i czas w dwóch kontrolach + otwarcie odmawiające współdzielenia zapisu (sonda jest ostatnim sędzią); kontrola zdrowia korzenia co 5 s (uchwyt katalogu podąża za zmienioną nazwą); utracone zdarzenia i utrata korzenia → ograniczone w częstotliwości (30 s) skanowanie uzgadniające; ręczne „Skanuj” niezależne; przełącznik wyłącza watcher i zwalnia zasoby; dławienie przy zajętości; bez podążania za punktami ponownej analizy; dane użytkownika wiązane z tożsamością.
5. **Zależność systemowa bez nowego pakietu:** crate `windows` 0.62.2 (już w drzewie: ADR 0006, 0017, `audio-win`) dostaje w `library-app` trzy dodatkowe flagi funkcji (`Win32_Security`, `Win32_Storage_FileSystem`, `Win32_System_IO`). Jedyny nowy `unsafe`: moduł `fswatch.rs` (`#![allow(unsafe_code)]`, reszta `library-app` pozostaje pod `deny(unsafe_code)`), zapisany w [UNSAFE_INVENTORY](../UNSAFE_INVENTORY.md).
6. **Wspólna weryfikacja zestawu FFmpeg na sesję edytora** (D-104): usługi miniatur i fal współdzielą jedno `SharedTools` zamiast weryfikować (hashować ≈ 178 MiB) osobno — odczyty na otwarcie edytora z ≈ 344 do ≈ 184 MiB. Gwarancja `HelperTools::verify` bez zmian; nic nie jest pamiętane między sesjami.
7. **Tożsamość klipu w edytorze** (D-105): odwołanie do klipu używa tożsamości treści (`ClipRow::identity`), nie losowego `uid` wiersza; oferta wznowienia znika po wznowieniu.

## Konsekwencje / ryzyka
- Utrata zdarzeń systemu plików, dyski sieciowe i bardzo duże foldery: obsługa przez skanowanie uzgadniające; dyski sieciowe nieprzetestowane (L-129).
- Klip bez odcisku treści (tożsamość zastępcza `wip-`/`weak-`/`legacy-`) nie ma stabilnego klucza projektu do czasu uzyskania odcisku (L-128).
- Stan „odłożone” jest tylko w pamięci i przełącznik watchera nie jest zapamiętywany między uruchomieniami (L-128, L-129).

## Alternatywy odrzucone
- Zewnętrzne crate'y obserwacji plików (nowa zależność, brak potrzeby); okresowe skanowanie jako jedyny mechanizm (opóźnienie, koszt); pamiętanie weryfikacji FFmpeg między sesjami (blokada plików DLL na czas życia aplikacji — zmiana kontraktu FFI-R02, wymaga osobnej decyzji).
