# ADR 0016 — Usługa miniatur i pamięci podręczne: ograniczone kolejki i bajtowe limity (D-051)

Status: **Accepted jako zasada dla `crates/library` (`thumbs`) i `library-app`; limity liczbowe — propozycja agenta** (zatwierdza koordynator; limit dysku 256 MiB jest do decyzji właściciela). Data: 2026-12-02 (Task 009, §19).

## Kontekst

Siatka biblioteki pokazuje setki–tysiące miniatur; generowanie wymaga dekodowania (Media Foundation, urządzenie D3D11) — kosztownego pamięciowo i uchwytami (L-41). CLAUDE.md zabrania nieograniczonych kolejek/buforów/cache i blokowania UI.

## Decyzja

| Element | Zasada | Wartość (domyślna) |
|---|---|---|
| Workery dekodujące | stała, mała liczba wątków | 2 |
| Kolejka zadań | ograniczona; nadmiarowe (najmniej ważne, czyli ostatnie na liście) zadania są odrzucane i liczone (`overflow`) | 256 |
| Wyniki czekające na UI | ograniczone; workery wstrzymują się, gdy pełne (miejsce rezerwowane także dla zadań w toku) | 64 |
| Priorytet | **widoczne najpierw** (`want(lista)` ustawia kolejność od widocznych), zadania poza widokiem anulowane przy zmianie widoku (stale) | — |
| Pamięć podręczna tekstur (UI) | **bajtowy** limit z wypieraniem LRU | 32 MiB |
| Pamięć podręczna na dysku | **bajtowy** limit LRU, wpisy zapisywane **atomowo** (plik tymczasowy + zmiana nazwy), uszkodzony wpis = brak (regeneracja), klucz `thumb_key(uid, rozmiar, data modyfikacji)` → zmiana pliku unieważnia miniaturę | 256 MiB (propozycja) |
| Rozmiar miniatury | stały | 160 × 90 |
| Porażka dekodowania | zapamiętana w pamięci (bez ponawiania w pętli), w UI jawny placeholder z powodem | — |
| Usuwanie z dysku | wyłącznie wpisów własnej pamięci podręcznej miniatur (wypieranie LRU) — **nigdy** plików użytkownika | — |

Generowanie miniatur korzysta z odtwarzacza (Media Foundation) wyłącznie dla plików, które przeszły bramkę sondy ([ADR 0015](0015-container-probe-hardening.md)).

## Konsekwencje

- Miniatury powstają w procesie okna; urządzenia D3D11/dekodery workerów zwiększają pamięć prywatną i uchwyty (zmierzone w [raporcie fazy](../phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md) — LIB-11/12/14); jeśli pomiar pokaże trwały wzrost, kandydatem jest wydzielenie generatora do osobnego procesu (zgodnie z [ADR 0014](0014-process-split-library-player-editor.md)).
- Limit dysku jest twardy: po przekroczeniu najstarsze miniatury są regenerowane przy następnym wyświetleniu, co kosztuje czas dekodowania.

## Weryfikacja / warunki ponownej oceny

LIB-11 (cold/warm, anulowanie, limity), LIB-14 (pamięć). Testy jednostkowe `crates/library/tests/thumbs.rs` (granice kolejek, anulowanie, uszkodzony wpis, atomowość).

## Aktualizacja Task 010 (2026-12-02, D-054)

Domyślna liczba workerów miniatur to **1** (nie 2): koszt pamięci dekodera jest stały na workera, a drugi worker daje ≈ 1,5× szybciej kosztem ≈ 1,5× pamięci (903,7 MiB w szczycie dla 562 miniatur wobec 595–604 MiB). Worker zwalnia urządzenie D3D11 i dekoder po 3 s bez pracy (`ThumbConfig.idle_release`, hook `ThumbGenerator::idle()`), co przywraca pamięć procesu do ≈ 10 MiB w 10 s. Limit dysku 256 MiB został zatwierdzony (D-053), dodano `ThumbCache::clear()`. Dane: [raport Phase 02-B](../phases/PHASE_02_B_LIBRARY_RELIABILITY.md).
