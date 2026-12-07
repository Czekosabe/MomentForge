# ADR 0055 — Organizacja klipów, kolekcje inteligentne i grupowanie (D-131…D-137)

Status: **Przyjęty** (Task 023). Uzupełnia model biblioteki (ADR 0013–0016, tożsamość klipu) i zapisane widoki (Task 017).

## Kontekst
Biblioteka miała ulubione, grę i notatkę oraz zapisane widoki (filtry + sortowanie). Użytkownik potrzebuje tagów, notatek, kolekcji ręcznych, kolekcji inteligentnych i grup, bez ryzyka dla nagrań i bez drugiego źródła prawdy.

## Decyzja
1. **Jedna baza, dane użytkownika po tożsamości.** Schemat v5 dodaje `tags`, `clip_tags(identity, tag_id, added_ms)`, `collections`, `collection_clips(collection_id, identity, added_ms)`; notatki w `user_data.note`. Brak kluczy obcych do `clips` (wiersz klipu bywa usuwany przy ponownym skanie, dane użytkownika zostają). Przy awansie tożsamości (placeholder → odcisk) wszystkie te tabele są przekluczane w jednej transakcji. Nic nie jest zapisywane w plikach wideo ani obok nich.
2. **Reguły typowane, nie SQL.** `Rule::{All, Any, Not, Cond}` z warunkami tekst/obecność/liczba/data/ulubione/tagi/kolekcja/dostępność/projekt. Kompilacja do SQL z parametrami wiązanymi przy każdym zapytaniu (`RuleEnv{now_ms, utc_offset_min}`), więc daty względne nie są zamrażane. Zapis tekstowy ma wersję; widok w formacie v2 powstaje tylko, gdy użyto nowych pól. Nieczytelna/stara reguła lub odwołanie do nieistniejącego tagu/kolekcji → pusta lista i komunikat (zawsze zawężenie, nigdy poszerzenie).
3. **Grupowanie** jako ciągłe serie jednego porządku (`GROUP BY` wyrażenia bez kierunku, `ORDER BY` z kierunkiem) — liczniki sumują się do liczby klipów; UI układa nagłówki i wiersze binarnie, zwinięte grupy pomijają wiersze.
4. **Usługa zapytań:** żądania pomocnicze omijają odrzucanie wg generacji, zapisy idą przez jedyny wątek pisarza; wyniki nieaktualne nie nadpisują nowszych.
5. **Operacje zbiorcze** ≤ 5 000 klipów, jedna transakcja, idempotentne, bez usuwania plików.
6. **Strefa czasu:** `GetTimeZoneInformation` w `winshell` (bez nowych zależności).

## Alternatywy odrzucone
* Drugi indeks/baza dla organizacji (rozjazd źródeł prawdy). * Tagi w metadanych plików lub sidecar (zmiana nagrań/folderów źródłowych). * Własny język zapytań lub JSON edytowany ręcznie (błędy użytkownika, powierzchnia ataku). * Normalizacja Unicode i baza stref IANA (nowe zależności; patrz L-161, L-162).

## Konsekwencje
Dane organizacji są niezależne od plików (kopia zapasowa bazy = kopia organizacji). Ograniczenia: L-159…L-165 w `docs/KNOWN_ISSUES.md`.
