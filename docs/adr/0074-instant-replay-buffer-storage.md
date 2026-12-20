# ADR 0074 — Bufor Instant Replay: model segmentów, kontrakt „Save Clip” i nośnik (RAM / dysk / hybryda) (D-308)

Status: **PROPONOWANY** (agent, Task 046, 2026-12-19; do oceny koordynatora). Rozwija kierunek ADR 0072 zaakceptowany przez koordynatora (bufor kołowy zakodowanych segmentów na obecnym CFR + Slots). Dotyczy [REQ-REP-10…16](../REQUIREMENTS.md), [L-308, L-309](../KNOWN_ISSUES.md). Model: crate `replay-buffer` (czysty, `forbid(unsafe_code)`, bez zależności).

> Decyzja koordynatora (polecenie „Tasks 049–051”, 2026-12-20): model bufora i dysk **przyjęte** jako pierwszy wariant integracji; nośnik docelowy wymaga porównania kosztów; budżet bajtów jest **sufitem**, nie zgodą na stałe przechowywanie dodatkowych 120 s.

## Kontekst
Instant Replay trzyma historię zakodowanego obrazu i dźwięku i na polecenie zapisuje ostatnie X minut. Muszą być spełnione: stała górna granica zasobów (REQ-REP-15), brak zatrzymania przechwytywania przy zapisie (REQ-REP-14), dokładny punkt końcowy = moment przyjęcia polecenia (REQ-REP-10), jawna krótsza historia (REQ-REP-12), brak mieszania źródeł (REQ-REP-13). Surowe klatki nigdy nie są przechowywane.

## Decyzja (proponowana)
### 1. Model (zaimplementowany, Task 046)
- **Oś czasu**: monotoniczna, mikrosekundy (`Us`), w obrębie sesji; sesja = jedno źródło (`SourceKey`). Zmiana źródła lub zatrzymanie = nowa sesja; segmenty starych sesji są **nieaktualne**: nie wchodzą do żadnego klipu, są zwracane do usunięcia, chyba że przypięte przez zapis w toku.
- **Segment**: numer, początek/koniec, rozmiar, stan (`Open`/`Sealed`/`Damaged`/`Missing`), licznik przypięć. Co najwyżej jeden otwarty; czas nie cofa się.
- **Rotacja**: zwraca listę segmentów do usunięcia z dysku (model nie dotyka plików). Kolejność: nieaktualne sesje → zamknięte, nieprzypięte segmenty w całości starsze niż okno historii → (gdy limit bajtów/segmentów) najstarsze nieprzypięte, z licznikiem `history_shortened`. **Przypięte segmenty i segmenty potrzebne przyjętemu, nierozwiązanemu zapisowi nigdy nie są usuwane**; gdy nic nie można usunąć, operacja jest **odrzucana jawnie** (`ResourceLimit`), nie gubi danych.
- **Save Clip**: `request_save(T, X)` przyjmuje polecenie (T = chwila przyjęcia, zakres `[T − X, T)`), chroni zakres przed rotacją; `resolve_save` oblicza klip i przypina segmenty (z `NotYet`, dopóki koder nie dogoni T; po ograniczonym oczekiwaniu wymuszenie daje bilet z jawnym `tail_shortfall`); `release_save` (zakończony/anulowany/nieudany) zwalnia przypięcia; podwójne zwolnienie jest błędem. Zakres klipu jest przycięty do **ciągłego, użytecznego odcinka najbliższego T** (uszkodzony/brakujący segment = luka; materiał sprzed luki nie wchodzi do klipu); bilet zawiera `head_shortfall`, `tail_shortfall`, `complete`. Czas eksportu nie przesuwa zakresu; materiał po T nie wchodzi. Zapisy mogą się nakładać (limit `max_saves`).
- **Zmiana długości historii**: krótsza zwalnia nadmiar od razu (z wyjątkiem przypięć), dłuższa nie przywraca niczego, co już rotowano. **Restart / utrata indeksu**: segmenty znalezione na dysku są przyjmowane jako sesja nieaktualna — nigdy klip, nigdy publikacja w bibliotece, zwracane do usunięcia.
- **Rozliczenie plików** (z przeglądu kodu): model nigdy nie zapomina segmentu bez poinformowania wywołującego — także gdy operacja zostaje odrzucona po zrobieniu miejsca (ewikcje czekają w kolejce: `take_evicted` albo następna operacja zwracająca listę); zdublowane numery po restarcie wracają do usunięcia; `NothingToSave` kończy zapis i zwalnia jego slot; bilet zawiera `before_session` (część braku sprzed początku sesji, której nikt nie zgubił) oraz licznik `history_split` (ewikcja limitowa pozostawiająca przypięty starszy segment = dziura w historii). Awaria otwartego segmentu = luka, pisarz dostaje `SegmentNotOpen` i otwiera nowy segment.
- **Niezmienniki** (`verify`): suma bajtów, brak nakładania segmentów, co najwyżej jeden otwarty, liczniki przypięć = zapisy trzymające; sprawdzane po każdym kroku symulacji.

### 2. Nośnik: porównanie (arytmetyka, nie pomiar)
Strumień obrazu 20 Mb/s = 2,5 MB/s (CBR); audio AAC (kilka ścieżek) ≈ 0,02–0,06 MB/s; narzut kontenera i indeksu pomijalny wobec obrazu. Zapas na zapisy w toku: historia + 2 min.

| Historia | Rozmiar w buforze (20 Mb/s) | RAM (cały) | Dysk (zapis ciągły) |
|---|---|---|---|
| 15 s | ≈ 38 MB | trywialne | ≈ 9 GB/h zapisu |
| 5 min (domyślna) | ≈ 750 MB | 750 MB stałej pamięci prywatnej | 750 MB na dysku, ≈ 9 GB/h zapisu |
| 30 min | ≈ 4,5 GB | 4,5 GB (przy 16 GB RAM — gra konkuruje) | 4,5 GB na dysku |
| 60 min | ≈ 9 GB | niepraktyczne | 9 GB na dysku |

- **RAM**: brak zużycia dysku i latencji odczytu przy zapisie; ale pamięć prywatna proporcjonalna do historii (konflikt z grą, L-299: kryterium nachylenia pamięci jest wrażliwe na skoki alokacji), utrata całego bufora przy awarii procesu (akceptowalne: bufor jest tymczasowy).
- **Dysk (pierścień segmentów fMP4 ≈ 1 s)**: pamięć prywatna stała i mała; odporność na awarię procesu (segmenty przeżywają, lecz po restarcie nie są klipem — patrz wyżej); koszt: ≈ 9 GB zapisu na godzinę przy 20 Mb/s (zużycie SSD) i ryzyko zatorów I/O (L-312/L-268: przestoje dysku obserwowane w tym środowisku).
- **Hybryda (mały ogon w RAM, reszta na dysku)**: ogranicza liczbę małych zapisów, ale podwaja złożoność i punkty awarii.

**Decyzja robocza:** model jest **niezależny od nośnika** (operuje na numerach segmentów i bajtach; usuwanie wykonuje wywołujący). Pierwsza implementacja produktowa (Task 047): **pierścień segmentów na dysku w katalogu tymczasowym aplikacji** z limitem bajtów i segmentów z modelu; RAM i hybryda pozostają wariantami, których porównanie wymaga **pomiaru** zapisu ciągłego na docelowym dysku (Task 047, sekcja wydajności) — liczby powyżej są arytmetyką, nie wynikiem. Wartości domyślne v1: 5 min, 1080p60, 20 Mb/s (limit bajtów ≈ historia + 2 min).

### 3. Granice
- Brak surowej historii; brak drugiego silnika przechwytywania (ponowne użycie Recording Core i wspólnego modelu źródeł); brak sterownika C2 i głębszego bufora (L-274).
- Bufor nie jest nagraniem użytkownika: segmenty są w katalogu tymczasowym, nigdy nie trafiają do biblioteki; do biblioteki trafia wyłącznie poprawnie zakończony klip.
- Bez automatycznego usuwania klipów użytkownika; dysk pełny → zapis klipu kończy się jawnym błędem, a bufor się nie rozrasta.

## Konsekwencje
- Model ma 28 testów reguł + 5 testów symulacji (w tym 2 × 8 h symulowanych, deterministyczne ziarna; model plików na dysku) i 16 mutantów niezależnych, wszystkie wykryte; **symulacja nie zastępuje rzeczywistego testu 8 h** (Phase 07).
- Dokładność cięcia klipu na granicy GOP (L-307, L-308) i niezależność segmentów dekodowania są przedmiotem Task 047; model dostarcza `Slice { from, to }` (przycięcie głowy) jako dane wejściowe dla potoku medialnego.
- Indeks na dysku (gdy powstanie) musi mieć wersję formatu (lekcja L-303).

## Odrzucone
Surowa historia w RAM (rozmiar: 1080p60 BGRA ≈ 500 MB/s); jeden plik sesji rosnący bez końca; automatyczne publikowanie odzyskanych segmentów po awarii (prywatność, REQ-REP-13).
