# ADR 0025 — Model edycji wielu zakresów (D-068)

Status: **REKOMENDOWANY — realizacja Task 013 (lokalna, do przeglądu koordynatora)**. Data: 2026-12-03. Dotyczy `edit-core::{range, edl}` i `library-app::editor_ui`.

## Decyzja

1. Edycja jest **niedestrukcyjna**: `Document` opisuje wybór (zakresy + ustawienia ścieżek) jednego pliku źródłowego; plik źródłowy nigdy nie jest otwierany do zapisu.
2. Zakres jest **półotwarty** `[start, end)` w dokładnym czasie, granice leżą w obrębie nagrania. Zakresy są **rozłączne i chronologiczne**. Nakładanie jest **odmawiane z jawnym błędem** (nic się nie zmienia) — nie jest po cichu scalane; styk (`end == start`) jest dozwolony, scalenie przylegających zakresów jest osobną, jawną operacją. Limit `MAX_RANGES = 1000`.
3. Granice ustawiane z UI trafiają na **początki klatek** (`snap` do najbliższej klatki; koniec może być końcem ostatniej klatki). Dokładne wpisanie czasu (`[g:]mm:ss.mmm` lub sekundy, do 9 cyfr ułamka) jest zapisywane dokładnie; ewentualną różnicę wobec klatek kluczowych pokazuje plan zapisu (ADR 0026).
4. `Editor` = dokument + ograniczona historia (200 kroków). **Przeciągnięcie granicy to jeden krok** (`begin_gesture/end_gesture`); odrzucona zmiana nie zostawia wpisu w historii; `Esc` w trakcie przeciągania przywraca stan sprzed gestu.
5. Ścieżki audio: trzy niezależne rzeczy — `preview_muted/preview_gain` (tylko podgląd), `include_in_output` (czy ścieżka trafia do pliku; domyślnie **wszystkie oryginalne ścieżki**, bez automatycznego miksowania) i `bake_gain` (wtopienie głośności: wymaga ponownego kodowania, więc **blokuje zapis szybki**). Brak sztucznego limitu liczby ścieżek (test: 5 ścieżek).
6. **Podgląd wybranych zakresów** (`preview_step`): w zakresie — gra dalej; między zakresami — skok na początek następnego (odrzucona część nie jest odtwarzana); po ostatnim — koniec. Logikę wykonuje wątek odtwarzacza co kilka milisekund (`SetPlan`), nie UI, więc skok nie zależy od częstości klatek okna.
7. Dokument żyje w sesji edytora; **nie jest zapisywany w pliku ani w bazie** (trwałość listy zakresów — poza zakresem, FEATURE_BACKLOG).

## Konsekwencje

* Nakładanie odmawiane zamiast scalane: użytkownik widzi, dlaczego zakres się nie dodał (komunikat po polsku).
* Podgląd łączony nie jest buforowaną, „sklejoną” strumieniową całością: przejście między fragmentami to dokładny seek (zmierzony: patrz raport fazy).
* Miniatury osi czasu (opcjonalne) nie zostały zbudowane — NOT RUN.
