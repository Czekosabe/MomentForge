# ADR 0045 — Zakres folderów i zapisane widoki biblioteki (D-090)

Status: **REKOMENDOWANY — realizacja Task 017 (stan roboczy)**. Data: 2026-12-06. Dotyczy `crates/library/src/{query,views,db}.rs`, `crates/library-app/src/{views_ui,app}.rs`.

## Decyzja

1. **Zakres folderów jest typem:** `FolderScope::All` (wszystkie) ≠ `FolderScope::Selected{ids, subfolders}`. `Selected` z pustą listą oznacza pustą listę wyników z komunikatem słownym — nigdy „wszystko”. Identyfikatory są posortowane i bez duplikatów.
2. **Klip nie jest duplikowany** przy nakładających się folderach: filtr `c.id IN (SELECT clip_id FROM clip_folders …)`.
3. **Widok to operacja na indeksie SQLite**, nie skan dysku i nie kopiowanie plików. Drzewo katalogów (`Reader::subdirs`) jest wyprowadzane z `path_key` indeksu i ładowane leniwie na osobnym wątku (≤ 8 zapytań naraz); zmiana indeksu unieważnia pamięć węzłów.
4. **Zapisane widoki:** tabela `saved_views` (schemat v3; migracja z kopią `VACUUM INTO`), konfiguracja jako tekst `key=value` z wersją formatu (`v=1`), foldery wskazywane stabilnym `uid`. Nieznane klucze są ignorowane, **nowszy format jest odrzucany** (widok pomijany, nie czytany błędnie). Usunięcie widoku nie dotyka nagrań ani danych użytkownika. Ostatni stan: `meta` klucz `ui.last_view`, zapis z opóźnieniem 500 ms i przy zamknięciu.
5. **Folder usunięty z biblioteki:** widok nadal działa, liczba brakujących folderów jest pokazana; widok z samymi brakującymi folderami daje pustą listę.

## Konsekwencje

Brak automatycznego usuwania/przenoszenia/zmiany nazw plików. Kolekcje ręczne klipów i grupowanie pozostają planem (P2).

## Dowód

`crates/library/tests/views.rs` (8 testów), testy jednostkowe `views.rs`, zgodność `storage`/`query`/`scanner`/`userdata`. Niezależna kontrola migracji v2→v3 (literał wersji 3, struktura tabeli, dane użytkownika, kopia `.bak-v2-*` otwierana jako v2): test MIG-V3 w `tests/views.rs` — PASS. Okno: scenariusz LIB-UI-01…10 PASS ([raport](../phases/LIBRARY_EDITOR_UX.md) §8); skala: LIB-VIEW-05 PASS (`views_scale.rs`).
