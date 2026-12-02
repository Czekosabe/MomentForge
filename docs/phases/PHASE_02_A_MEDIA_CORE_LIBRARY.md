# Faza 02-A — Media Core & Library

> **Status dokumentu:** wykonana; **zaakceptowana przez koordynatora jako checkpoint rozwojowy, nie jako ukończony, zweryfikowany fundament produkcyjny**; opublikowana za zgodą właściciela (Task 009, część C → Task 010 część A; D-053). Historyczne FAIL (LIB-12, LIB-14) pozostają bez zmian; dalsze prace: Phase 02-B (Task 010; osobny raport, jeszcze nieopublikowany). Sekcja „Kryteria LIB” poniżej została **zarejestrowana przed pierwszym właściwym pomiarem**; skrót SHA-256 tej sekcji zapisuje runner (`scripts/run-library-bench.ps1`) przed pomiarem i sprawdza po nim. Reszta dokumentu (architektura, wyniki, wnioski) powstała po pomiarach.
> Poprzedni krok: [PHASE_01_P01_H_UI_PERFORMANCE.md](PHASE_01_P01_H_UI_PERFORMANCE.md) i raporty PoC w tym katalogu. Zakres: biblioteka klipów (Media Core, Library Storage, Folder Scanner, Metadata Probe, Thumbnail Service, Library UI, Playback Adapter). **Nie** obejmuje edytora, eksportu, nagrywania produkcyjnego, Instant Replay ani pełnej integracji FFmpeg.

## 1. Kryteria LIB (zarejestrowane przed pomiarem)

<!-- LIB-CRITERIA-BEGIN -->

Statusy: wyłącznie `PASS` / `FAIL` / `BLOCKED` / `NOT RUN` / `N/A`. Brak pomiaru ≠ PASS. Wartości liczbowe poniżej są progami przyjęcia ustalonymi **przed** pomiarem; nie są wynikami.

Definicje wspólne:
- **Pierwsza strona (warm)** = czas od początku `main` procesu `mf-library` (okno i renderer wliczone) do końca pierwszej klatki, która rysuje wiersze z istniejącej, wcześniej zindeksowanej biblioteki; pamięć podręczna systemu plików jest ciepła (zimny dysk wymagałby uprawnień administratora — nie mierzony: `N/A`).
- **Opóźnienie UI operacji** = od zastosowania zmiany wejścia (w klatce UI, jak w handlerze kliknięcia) do końca pierwszej klatki rysującej wiersze nowego zapytania. Nie zawiera opóźnienia prezentacji ekranu (≈ 1 okres odświeżania).
- **Odstęp klatek** = czas między kolejnymi wywołaniami `ui()` przy ciągłym przerysowywaniu (skrypt przewijania wymusza przerysowanie co klatkę).
- **Cold/warm miniatur:** *cold* = pusty katalog miniatur na dysku (dekodowanie), *warm* = katalog zapełniony przez przebieg cold (odczyt z dysku).
- Biblioteki testowe: korpus **rzeczywistych plików** (`scripts/make-library-corpus.ps1`, FFmpeg wyłącznie jako narzędzie deweloperskie); 1000 wpisów = 1000 twardych dowiązań do plików korpusu w 6 folderach gier, indeksowanych **prawdziwym skanerem**; 50 000 wpisów = deterministyczne rekordy **faktycznie zapisane do SQLite** (bez plików) tym samym kodem zapisu. Zawartość plików w zestawie 1000 powtarza się (16 różnych źródeł) — to ograniczenie reprezentatywności, nie ukryte.

| ID | Co sprawdza | Kryterium PASS (wszystkie warunki) |
|---|---|---|
| LIB-01 | Utworzenie, ponowne otwarcie, integralność bazy | `schema_version = 1`; `integrity_check` ok; ponowne otwarcie (7×) P95 ≤ 50 ms dla pustej bazy; po zamknięciu plik WAL pusty lub nieobecny; dane (foldery, klipy) zachowane po ponownym otwarciu |
| LIB-02 | Dodawanie/usuwanie folderów | dodanie istniejącego folderu OK; duplikat i nieistniejący folder odrzucone; usunięcie folderu usuwa wyłącznie wpisy indeksu; odcisk plików korpusu identyczny przed/po |
| LIB-03 | Rzeczywiste indeksowanie, przerwanie | wszystkie 16 plików korpusu zindeksowane; `probe_errors = 0` i `dir_errors = 0`; w teście 5000 plików: anulowanie wraca ≤ 500 ms od żądania, zapisany stan spójny (`clips_after_cancel` = liczba przetworzonych), wznowiony skan przetwarza wyłącznie resztę (`new + unchanged = files_seen`, `unchanged` = zapisane przed anulowaniem) i nie oznacza niczego jako brakujące; przepustowość raportowana (bez progu) |
| LIB-04 | Skan przyrostowy | skan bez zmian: `unchanged = files_seen`, `new = changed = 0`; po zmianie 1 pliku, dodaniu 1, usunięciu 1: dokładnie `changed = 1`, `new = 1`, `marked_missing = 1`; rekord usuniętego pliku zachowany (stan `Missing`) |
| LIB-05 | Nakładające się foldery, deduplikacja | łączna liczba klipów nie rośnie po dodaniu folderu zagnieżdżonego; widok folderu wewnętrznego ⊂ widoku zewnętrznego; ten sam folder inaczej zapisany odrzucony; usunięcie wewnętrznego folderu usuwa 0 klipów |
| LIB-06 | Niedostępne foldery, uszkodzone pliki | skan odłączonego folderu: wynik `FolderUnavailable`, 0 rekordów usuniętych, żaden klip nie pozostaje `Available`; po powrocie: wcześniej dostępne klipy znów `Available`, `unchanged = files_seen − (nowe/zmienione)`; każdy plik `Damaged`/`Unsupported` ma tekst powodu |
| LIB-07 | Poprawność metadanych | 0 niezgodności względem tabeli oczekiwań dla 16 plików korpusu (rozdzielczość, fps, czas ±0,35 s, kodek, kontener, liczba ścieżek audio, stan z dozwolonego zbioru); pliki uszkodzone bez wymyślonych wartości |
| LIB-08 | Sortowanie/filtrowanie (SQLite, syntetyczne) | dla 1000 i 50 000 rekordów: P95 czasu bazy (count + pierwsza strona 60 wierszy) po wszystkich typowych zapytaniach ≤ 250 ms (50 000) i ≤ 50 ms (1000); P95 end-to-end przez `QueryService` (submit → odpowiedź) ≤ 250 ms (50 000); seria 30 żądań: odpowiedzi w porządku generacji, żadna nowsza niż ostatnia, stan końcowy spójny |
| LIB-09 | 1000 wpisów, UI (rzeczywiste pliki) | warm: pierwsza strona ≤ 1000 ms; przewijanie (2 przejścia + skoki) warm: mediana odstępu klatek ≤ 16,7 ms, P99 ≤ 33,4 ms, **0** odstępów > 100 ms; cold: brak odstępu > 500 ms (zamrożenia), reszta tylko raportowana; opóźnienie UI operacji sort/filtr P95 ≤ 250 ms; po zmianie filtra stan końcowy spójny (`burst_final_state_consistent = true`) |
| LIB-10 | 50 000 wpisów, UI | pierwsza strona (warm) ≤ 1000 ms; opóźnienie UI sort/filtr P95 ≤ 250 ms; przewijanie: mediana odstępu ≤ 16,7 ms, P99 ≤ 33,4 ms, 0 odstępów > 100 ms; wiersze w pamięci ≤ 24 stron × 128; tekstury miniatur ≤ 32 MiB; brak blokującego I/O w wątku UI (wszystko przez wątki zapytań/skanera/miniatur — kontrola architektury + `ui_cpu_ms` P99 ≤ 16 ms) |
| LIB-11 | Rzeczywiste miniatury i anulowanie | cold: wygenerowano ≥ 1 miniatury; każdy klip H.264 widoczny na ekranie dostał miniaturę lub jawny placeholder z powodem; `max_in_flight` ≤ liczba workerów (2); tekstury ≤ 32 MiB; katalog miniatur ≤ limit dysku (256 MiB); w skoku (fling) `cancelled_in_queue > 0` lub brak zaległej pracy; warm: `generated = 0` dla ponownie odwiedzonych klipów (odczyt z dysku) |
| LIB-12 | Otwieranie obsługiwanych klipów | 8 cykli otwarcia/zamknięcia H.264: otwarcie → pierwsza klatka P95 ≤ 500 ms; 3 przeskoki do klatki każdy ≤ 1000 ms; HEVC i plik uszkodzony: jawny komunikat, wątek odtwarzacza **nie** startuje; brak wzrostu uchwytów: `handles(cykl 8) − handles(cykl 2) ≤ 8` i pamięci prywatnej `≤ 20 MiB`; 0 klatek w pamięci systemowej (dekoder GPU) |
| LIB-13 | Restart aplikacji | po ponownym uruchomieniu (przebieg warm) liczba klipów w widoku = liczba zindeksowanych; foldery zachowane; pierwsza strona ≤ 1000 ms |
| LIB-14 | Pamięć i bezczynność | inwentarz pamięci zapisany w punktach: start procesu, renderer gotowy, baza otwarta, pierwsza klatka, pierwsza strona, miniatury, po przewijaniu, odtwarzacz otwarty/zamknięty, po zamknięciu wątku odtwarzacza, koniec bezczynności; ustalony stan: pamięć prywatna po 2. przejściu przewijania ≤ 110 % wartości po 1.; bezczynność: klatki własne aplikacji ≤ 1/s ponad 2/s wymuszane przez skrypt, CPU ≤ 2 % jednego rdzenia logicznego; rozróżnienie: pamięć prywatna / working set / uchwyty / VRAM (ostatnia próbka, tylko gdy istniał nasz device D3D11) |
| LIB-15 | Integralność oryginałów | odcisk (nazwy + rozmiary + zawartość) i SHA-256 wszystkich plików korpusu identyczne przed i po wszystkich testach; żaden test nie zapisuje do korpusu |

Dodatkowe kryteria przekrojowe: kolejki i pamięci podręczne ograniczone (kolejka miniatur ≤ 256, wyniki oczekujące ≤ 64, strony ≤ 24, tekstury ≤ 32 MiB, dysk miniatur ≤ 256 MiB); brak procesów-sierot po zakończeniu; łączny aktywny czas pomiarów ≤ 40 min.

<!-- LIB-CRITERIA-END -->

## 2. Zakres wykonany i architektura

Zrealizowano **funkcjonalną bibliotekę klipów bez modułu nagrywania** w trzech nowych crate'ach (`crates/`, część workspace; kod eksperymentalny pozostaje w `poc/`). Dokumentacja decyzji: [ADR 0013](../adr/0013-library-storage-sqlite.md) (SQLite), [0014](../adr/0014-process-split-library-player-editor.md) (podział procesów — **tylko rekomendacja, bez implementacji**), [0015](../adr/0015-container-probe-hardening.md) (sonda), [0016](../adr/0016-thumbnail-service-and-cache.md) (miniatury); decyzje D-048…D-052 w [DECISIONS.md](../DECISIONS.md).

| Komponent (Task 009 §15) | Crate / moduł | Rola i najważniejsze granice |
|---|---|---|
| Media Core | `media-core` (`model`, `container`, `probe`, `budget`) | model domenowy bez egui i bez backendu odtwarzacza (trwały format nie zależy od backendu); utwardzony parser MP4/Matroska/WebM tylko na `std`, `#![forbid(unsafe_code)]`; budżety (`ContainerLimits`, `ProbeLimits`), `CancelToken`, jawne stany `MetaState` |
| Metadata Probe | `media-core::probe` | bez dekodowania; wynik z jawnym stanem i powodem; brak wymyślonych wartości; bramka `quick_check_file` przed Media Foundation (L-41) |
| Library Storage | `library::db` | SQLite (WAL), schemat v1, migracje `user_version`, `SchemaTooNew`, `Busy`, jedna transakcja na partię; foldery, klipy, `clip_folders` (nakładanie), `audio_tracks` (z `TrackIdentity`), `clip_user` (gra, ulubione) |
| Folder Scanner | `library::scanner` | tylko wskazane foldery; inkrementalny (rozmiar/czas modyfikacji); anulowanie; postęp; junctions/symlinki **nie** są śledzone; pliki zmieniane przed chwilą (`settle_ms`) zapisywane, ale sondowane później; niedostępny folder → klipy `Unavailable` (nic nie jest usuwane); brakujący plik → `Missing` (rekord i dane użytkownika zachowane); `max_depth`; ścieżki Unicode (folder i plik z polskimi i japońskimi znakami w korpusie) oraz długie ścieżki (test) |
| Zapytania | `library::query`, `library::service::QueryService` | własne połączenie odczytu w osobnym wątku; sortowanie/filtry po stronie SQL; generacje żądań (starsze odrzucane); UI nigdy nie sortuje i nie dotyka bazy |
| Usługa biblioteki | `library::service::LibraryService` | wątek zapisujący (`AddFolder`, `RemoveFolder`, `ScanFolder`, `ScanAll`, `SetFolderGame`, `SetClipGame`, `SetFavorite`), `data_version` do odświeżania widoku |
| Thumbnail Service | `library::thumbs` + `library-app::thumbgen` | zob. ADR 0016; generator: ograniczony odtwarzacz H.264 skalowany na GPU do kafelka 160×90 |
| Library UI | `library-app` (`mf-library`, egui/eframe 0.37.0 + wgpu) | foldery, lista/siatka (wirtualizacja własnym malarzem), wyszukiwanie, sortowanie (data/nazwa/rozmiar/długość), filtry (gra w tym „bez gry”, folder, min. rozmiar), odświeżanie, ulubione, przypisanie gry, panel podglądu; stronicowanie 128 wierszy × ≤ 24 stron |
| Playback Adapter | `library-app::video` (na `playback-poc`) | ograniczony odtwarzacz: **tylko H.264, bez dźwięku**; HEVC/AV1/plik uszkodzony → jawny komunikat, wątek odtwarzacza **nie startuje**; żadnej obietnicy HEVC |
| Narzędzie testowe | `library::bin/mf-libtool` | `bench-core`, `bench-scale`, `gen-db`, `make-real-library`, `hold` — pomiary LIB bez UI |

**Brak** (poza zakresem lub odłożone): edytor, eksport, produkcyjne nagrywanie, Instant Replay, pełna integracja FFmpeg, natywne okno wyboru folderu (folder podaje się argumentem `--add-folder` lub ścieżką w polu), obserwowanie zmian systemu plików (ręczny rescan), tagi, wielokrotny wybór, dźwięk w odtwarzaczu biblioteki, proces tła/zasobnik (ADR 0014), analiza lokalnej instalacji SteelSeries (nie wykonywana).

## 3. Wyniki — przebieg końcowy (run 3)

Dane źródłowe (lokalne, ignorowane przez Git): `perf-results/task009/run-3/` (JSON z każdego kroku, `lib-results.json` z oceną mechaniczną, `run-summary.json`), manifest `perf-results/task009/manifest-lib-3.json` (**PASS przed i po**: 104 źródła, 5 plików konfiguracji, 16 binariów, 5 skryptów). Ocenę wykonuje `scripts/eval-library-bench.ps1` według progów **zarejestrowanych w §1** (nie ma w nim innych progów). Aktywny czas przebiegu: 175 s.

| ID | Status | Dowód (run 3) |
|---|---|---|
| LIB-01 | **PASS** | schemat v1; `integrity_check` ok; ponowne otwarcie P95 1,08 ms (n = 7); WAL po zamknięciu 0 B; 16 klipów i 1 folder zachowane po ponownym otwarciu |
| LIB-02 | **PASS** | duplikat i nieistniejący folder odrzucone; usunięcie folderu usuwa wyłącznie wpisy; pliki identyczne |
| LIB-03 | **PASS** | 16/16 plików korpusu (7 katalogów, 3 pliki innych rozszerzeń pominięte); `probe_errors = 0`, `dir_errors = 0`; 5000 plików: anulowanie wróciło po **1,9 ms**, zapisane 256 = przetworzone 256 (partia), wznowienie: `new 4744 + unchanged 256 = 5000`, `marked_missing 0`; przepustowość 4108 plików/s (pliki z poprawnymi nagłówkami, bez dekodowania); skan bez zmian 5000 plików: 111 ms |
| LIB-04 | **PASS** | skan bez zmian: `unchanged = files_seen = 16`, `new = changed = 0` (2 ms); po zmianie/dodaniu/usunięciu po 1 pliku: `changed 1`, `new 1`, `marked_missing 1`; rekord usuniętego pliku zachowany jako `Missing` |
| LIB-05 | **PASS** | brak duplikatów po dodaniu folderu zagnieżdżonego; widok wewnętrzny ⊂ zewnętrzny; ten sam folder inaczej zapisany odrzucony; usunięcie wewnętrznego: 0 klipów |
| LIB-06 | **PASS** | odłączony folder: `FolderUnavailable`, 0 rekordów usuniętych, żaden `Available`; po powrocie `unchanged = files_seen`; każdy `Damaged`/`Unsupported` z powodem |
| LIB-07 | **PASS** | 16 plików, **0 niezgodności** względem tabeli oczekiwań, 0 nieoczekiwanych rekordów |
| LIB-08 | **PASS** | 1000 rekordów: baza P95 0,45 ms, end-to-end P95 1,06 ms; **50 000**: baza P95 81,8 ms (max 103 ms), end-to-end P95 79,4 ms; głębokie stronicowanie (offset 49 940) 4,2 ms; seria 30 żądań: odpowiedzi w porządku, żadna nowsza niż ostatnia, ostatnia obsłużona |
| LIB-09 | **PASS** | 1000 rzeczywistych plików: pierwsza strona warm **757 ms** (cold 831 ms); przewijanie warm: mediana odstępu klatek 6,9 ms, P99 ≤ 8,1 ms, 0 odstępów > 100 ms; cold: maks. 14,4 ms (brak zamrożeń); sort/filtr P95 7,6 ms (warm), 8,5 ms (cold); stan po serii wejść spójny |
| LIB-10 | **PASS** | 50 000 rekordów (zapisanych do SQLite): pierwsza strona 769 ms; przewijanie: mediana 6,9 ms, P99 7,8 ms, 0 > 100 ms (maks. 20,0 ms); sort/filtr P95 57,3 ms (maks. 180 ms); wiersze w pamięci ≤ 3072; `ui_cpu_ms` P99 2,1 ms. **Ograniczenie:** rekordy syntetyczne nie mają plików, więc kafelki to placeholdery (tekstury 0 MiB) — limit 32 MiB dla 50 000 testowany jest w przebiegu 1000 (tekstury 32,0 MiB) |
| LIB-11 | **PASS** | cold: 594 miniatur zdekodowanych, `max_in_flight` 2, tekstury ≤ 31,97 MiB, dysk 24,6 MiB (limit 256), w skokach 14 zadań anulowanych w kolejce (łącznie 849 w przewijaniu), 0 porażek, 0 przepełnień kolejki; warm: **0** ponownych dekodowań miniatur obecnych na dysku od startu (28 nowych dla klipów nieodwiedzonych wcześniej, 740 odczytów z dysku). Warunek „widoczne miniatury ustabilizowane” spełniony trywialnie — na pierwszym ekranie nie było zleceń dekodowania (0 oczekujących kart; zob. §6.3), więc **czas do widocznych miniatur nie został zmierzony** |
| LIB-12 | **FAIL** | otwarcie → pierwsza klatka P95 ≈ 33 ms (8 cykli, 28–33 ms), 3 przeskoki 11–36 ms, HEVC i uszkodzony: jawny komunikat, wątek nie wystartował, 0 klatek w pamięci systemowej, **uchwyty stałe (2171 → 2171)**, **ale** przyrost pamięci prywatnej cykl 8 vs 2: **+29,4 MiB > 20 MiB** (zob. §6.2) |
| LIB-13 | **PASS** | po restarcie (przebieg warm) widok = 1000 klipów, foldery zachowane, pierwsza strona 757 ms |
| LIB-14 | **FAIL** | inwentarz kompletny (§5), idle: 2,1 klatki/s (≈ 2/s wymuszone), CPU 0–0,16 % rdzenia; **cold: pamięć prywatna po 2. przejściu = 114,3 % wartości po 1. (> 110 %)**; warm 84,1 %; 50k 100,0 % (zob. §6.2: w trzech przebiegach cold 120,8 / 106,7 / 114,3 %) |
| LIB-15 | **PASS** | odcisk i SHA-256 18 plików korpusu identyczne przed i po; żaden test nie zapisuje do korpusu |
| Kryteria przekrojowe | **PASS** | kolejka miniatur ≤ 256, wyniki ≤ 64, strony ≤ 24, tekstury ≤ 32 MiB, dysk ≤ 256 MiB; 0 procesów-sierot; manifest identyczny; kryteria niezmienione (SHA-256 sekcji §1 przed = po); aktywny czas ≤ 40 min (175 s w tym przebiegu) |

Statusy poza oceną mechaniczną: **zimny cache dysku (LIB-14, część „cold disk”) — N/A** (wymaga uprawnień administratora do opróżnienia cache; nie wykonywano). **Ocena wizualna układu UI — NOT RUN** (brak przechwytywania ekranu bez zgody; nie twierdzimy, że układ jest ładny ani czytelny). **Czas do widocznych miniatur — NOT RUN** (§6.3).

## 4. Historia przebiegów i uczciwe zastrzeżenia

| Przebieg | Co się stało | Wniosek |
|---|---|---|
| Próby przed rejestracją (build debug, `perf-results/task009/trial`, `dry-*`) | uruchomienia diagnostyczne harnessu i narzędzia | **nie są wynikami**; służyły usunięciu błędów skryptów |
| run 1 (`run-main`, 203 s, manifest `manifest-lib.json` PASS przed/po) | 13 PASS / 3 FAIL według oceny; **krok odtwarzania pominięty** („BLOCKED”): wybór klipu do otwarcia szukał tylko w aktualnie załadowanych stronach, a po serii wejść widok zawierał wyłącznie pliki uszkodzone; ewaluator oceniał „warm” miniatur przybliżeniem (wszystkie dekodowania, także nowych klipów) | **wada harnessu**, nie produktu; run 1 zachowany jako zapis, wyniki LIB-11/12 z niego nie obowiązują |
| run 2 (`run-2`, 207 s, `manifest-lib-2.json` PASS przed/po) | przywracanie widoku + dokładna metryka „ponownie zdekodowane miniatury obecne od startu” działały (LIB-11 PASS), ale wybór klipu nadal zależał od pozycji przewijania → odtwarzanie znów pominięte | druga wada harnessu (zależność od przewinięcia); wyniki odtwarzania nie obowiązują |
| **run 3 (`run-3`, 175 s, `manifest-lib-3.json` PASS przed/po)** | wszystkie kroki wykonane (wybór klipu z całej biblioteki przez osobne połączenie odczytu; syntetyczna biblioteka 50 000 pomija odtwarzanie jako N/A) | **przebieg końcowy**; poprawki harnessu były zmianami kodu **przed** nowym zamrożeniem i nowym manifestem; kryteria §1 nie zmieniły się (skrót SHA-256 sekcji sprawdzany przez runner w każdym przebiegu) |

Suma czasu aktywnego trzech przebiegów zarejestrowanych: ≈ 9,7 min (≤ 40 min). Kryteria **nie** były zmieniane po pomiarach. Zmieniono natomiast **ewaluator** (przybliżenie „warm” → dokładna metryka zgodna z brzmieniem kryterium) i **harness** (kroki odtwarzania) — jawnie, przed przebiegami 2 i 3; ewaluator nie zawiera żadnego progu spoza §1.

Zmienność między przebiegami (cold, ten sam build kodu aplikacji z różnicami wyłącznie harnessu): pierwsza strona 1344 / 817 / 831 ms; pamięć prywatna po 2. przejściu / po 1.: 120,8 / 106,7 / 114,3 %. Wartość graniczna LIB-14 (cold) jest więc **niestabilna**: w 2 z 3 przebiegów > 110 % → status FAIL.

## 5. Inwentarz pamięci (run 3)

Definicje (nie mieszać): **private** = pamięć prywatna procesu (commit), **working set** = strony rezydentne, **handles** = uchwyty procesu, **VRAM** = ostatnia próbka pamięci dedykowanej GPU **tylko gdy istniało nasze urządzenie D3D11** (pusta wartość = brak próbki), nie jest sumą po procesach.

| Punkt (cold, 1000 plików) | t [s] | private [MiB] | working set [MiB] | uchwyty | VRAM ded. [MiB] |
|---|---|---|---|---|---|
| process_main_start | 0,0 | 2 | 8 | 185 | — |
| renderer_ready | 0,7 | 451 | 234 | 1087 | — |
| library_db_open | 0,7 | 451 | 235 | 1092 | — |
| window_first_frame_no_data_yet | 0,7 | 453 | 238 | 1107 | — |
| first_page_shown | 0,9 | 471 | 270 | 1145 | — |
| visible_thumbnails_ready | 0,9 | 473 | 272 | 1146 | — |
| after_scroll_pass1 | 16,9 | 1056 | 808 | 1850 | 300 |
| after_scroll_pass2 | 33,0 | 1207 | 904 | 1899 | 449 |
| after_scrolling (po skokach) | 39,0 | 1169 | 855 | 2106 | 270 |
| player_open_first_frame | 39,2 | 1145 | 874 | 2173 | 231 |
| player_playing_end | 42,2 | 1043 | 781 | 2174 | 232 |
| player_closed_thread_alive | 42,3 | 1041 | 780 | 2173 | 236 |
| after_playback_player_gone | 42,7 | 1072 | 810 | 1943 | 306 |
| idle_end (po 10 s bezczynności) | 52,7 | 926 | 676 | 1931 | 306 |

Warm (miniatury z dysku): private 1057 → 888 MiB po przewijaniu, uchwyty 1706 stałe; idle_end 886 MiB. 50 000 (bez plików, bez dekodowania): private **491 MiB stałe** przez cały przebieg (≈ 450 MiB to renderer egui/wgpu i runtime D3D — zgodne z ADR 0012).

Pamięć aplikacji w sensie danych: wiersze ≤ 3072, tekstury ≤ 32 MiB, kolejki ograniczone — **nie** są głównym składnikiem. Dominuje maszyneria dekodowania miniatur (2 workery, każdy z własnym urządzeniem D3D11 i dekoderem Media Foundation): +≈ 580 MiB private i +≈ 700 uchwytów względem stanu bez dekodowania; po bezczynności pamięć nie wraca do ≈ 470 MiB (925 MiB).

## 6. Obserwacje, ograniczenia i problemy

### 6.1. Metoda
- Odstęp klatek = czas między kolejnymi `ui()` przy wymuszonym ciągłym przerysowaniu; monitor ma odświeżanie ≈ 144 Hz (mediana odstępu 6,9 ms), więc wartości nie dowodzą płynności na ekranie 60 Hz ani opóźnień prezentacji. Opóźnienie operacji = od zastosowania wejścia do końca pierwszej klatki z wierszami nowego zapytania (bez opóźnienia prezentacji ekranu).
- Czas pierwszej strony liczony od początku `main` procesu (okno i renderer wliczone), cache systemu plików ciepły.
- CPU bezczynności próbkowane z `TotalProcessorTime` co 100 ms między znacznikami skryptu — **kwantyzowane tikiem schedulera** (wyniki 0 lub 0,16 %); uzupełnienie: w kroku bezczynności rejestrowany czas CPU `ui()` na klatkę (`frames.ui_cpu_ms`).
- Zestaw 1000 wpisów to 1000 twardych dowiązań do 16 różnych plików (powtarzająca się zawartość); korpus zawiera katalog `bad/` (7 plików: uszkodzone, puste, nieobsługiwane i tekstowy, który skaner pomija), więc znaczna część wpisów to placeholdery, a twarde dowiązania mają ten sam czas modyfikacji co źródło — sortowanie po dacie grupuje identyczne pliki.

### 6.2. FAIL: pamięć i uchwyty (LIB-12, LIB-14)
- **LIB-12:** w 8 cyklach otwarcia/zamknięcia uchwyty są stałe (2171–2173), ale pamięć prywatna rośnie 1043 → 1077 MiB (cykle 1→8: +33 MiB; cykl 8 vs 2: +29,4 MiB). Wzrost skupia się w pierwszych cyklach (cykle 5–7 płaskie: 1073,2 MiB, cykl 8: +3,4 MiB) — **nie wiadomo**, czy to rozgrzewanie alokatora, czy powolny wyciek; 8 cykli tego nie rozstrzyga. Próg 20 MiB zarejestrowano przed pomiarem — status FAIL zostaje.
- **LIB-14:** po drugim przejściu pamięć prywatna w przebiegu cold jest o 14,3 % (run 3) wyższa niż po pierwszym; w warm maleje. Wzrost towarzyszy dekodowaniu kolejnych miniatur (594 dekodowań w przebiegu cold vs 28 w warm). Wcześniejszy pomiar z P01-G (plateau L38-B, L-41) wskazuje tę samą klasę zjawisk po stronie Media Foundation/D3D11; przyczyny **nie badano** w tym zadaniu.
- Wniosek (propozycja, nie decyzja): generowanie miniatur i odtwarzanie w osobnym procesie pomocniczym albo zwalnianie urządzeń workerów w bezczynności — do osobnego zadania z pomiarem; ADR 0014/0016.

### 6.3. Ograniczenia testu
- Na pierwszym ekranie (sortowanie po dacie malejąco) nie było żadnej karty wymagającej dekodowania (`visible_wanting = 0`; wniosek: widoczne karty to pliki uszkodzone/nieobsługiwane z jawnym placeholderem — sprawdzono tylko pośrednio, brakiem zleceń); **czas do pierwszych widocznych miniatur nie został zmierzony** (NOT RUN). Opóźnienie dekodowania pojedynczej miniatury pośrednio: 594 dekodowań w ≈ 34 s przewijania przy 2 workerach.
- Syntetyczne 50 000 rekordów: brak plików → brak miniatur i odtwarzania (N/A).
- Brak testu na dysku sieciowym i USB (tylko kontrola, że niedostępny folder nie kasuje danych — symulowana odłączeniem katalogu), brak testu NTFS bez rozróżniania wielkości liter jako osobnego wolumenu (przybliżenie: porównanie ścieżek znormalizowanych).
- Odtwarzacz biblioteki: tylko H.264, bez dźwięku; HEVC niedostępne (D-040 otwarte).
- Układ i czytelność UI, dostępność (AccessKit), skalowanie DPI inne niż 100 %: **NOT RUN**.

## 7. Zgodność z wymaganiami Task 009 (§14–§31) — skrót

| Wymaganie | Stan |
|---|---|
| Biblioteka bez modułu nagrywania; testy na plikach wygenerowanych przez projekt (nie na prywatnej kolekcji) | spełnione (korpus `scripts/make-library-corpus.ps1`, FFmpeg wyłącznie jako narzędzie deweloperskie; katalogi SteelSeries i prywatne klipy nie były otwierane) |
| SQLite z wersjonowanym schematem, migracjami, WAL/BUSY/checkpoint, baza poza katalogiem nagrań | spełnione (ADR 0013; lokalizacja domyślna `library-data/` w projekcie — **otwarta decyzja** o `%LOCALAPPDATA%`) |
| Skaner: Windows (Unicode, długie ścieżki, nakładanie, junctions, niedostępne woluminy, pliki w trakcie zapisu), anulowanie, postęp, błędy dostępu | spełnione i przetestowane (`tests/scanner.rs`); automatyczne obserwowanie systemu plików — nie (ręczny rescan) |
| Sonda: bez pełnego dekodowania, wrogie wejścia, L-41, tożsamość ścieżek audio | spełnione (ADR 0015, 16 testów wrogich wejść); pozostałość L-41 dla plików uszkodzonych wewnątrz, ale parsowalnych — udokumentowana |
| Miniatury: ograniczone, widoczne najpierw, anulowanie, limity bajtowe, atomowe zapisy, unieważnianie, placeholdery | spełnione (ADR 0016) |
| UI biblioteki: wirtualizacja, foldery, wyszukiwanie, sortowanie, filtry („bez gry”), odświeżanie, stabilne stronicowanie, brak sortowania w wątku UI | spełnione; brak natywnego okna wyboru folderu |
| Adapter odtwarzania: H.264, bez dźwięku, jawny komunikat o nieobsługiwanych, bez obietnicy HEVC | spełnione |
| ADR podziału procesów, bez pełnego zasobnika | ADR 0014 (Proposed) |
| Inwentarz kosztu pamięci | §5 |
| Kryteria zarejestrowane przed pomiarem; budżet ≤ 40 min; manifest po zamrożeniu kodu i weryfikacja po | spełnione (§1, §4) |

## 8. Następny krok (rekomendacja dla koordynatora — nie rozpoczęty)

1. (Wykonane w Task 010 część A) Przegląd raportu przez koordynatora i publikacja jako checkpoint rozwojowy (D-053).
2. Jeżeli kontynuacja biblioteki: zadanie na wydzielenie generatora miniatur/odtwarzacza (pomiar pamięci, ADR 0014/0016), natywny wybór folderu, lokalizacja bazy w `%LOCALAPPDATA%`, dźwięk w odtwarzaczu (wymaga osobnych zgód dla urządzenia audio).
3. Otwarte: licencja (D-011), HEVC (D-040), P01-B/C/E/F, przegląd końcowy Phase 01.

## 9. Bramki jakości (stan po zamrożeniu i pomiarach)

| Kontrola | Status | Dowód |
|---|---|---|
| `scripts/quality.ps1 -Mode full -Strict` | **PASS** (18 PASS, 0 FAIL/BLOCKED/NOT RUN, 2 N/A: Q-16, Q-18 poza trybem full) | 239 testów w debug i 239 w release; Q-05 rustfmt, Q-06 clippy `-D warnings`, Q-11 unsafe (96 plików; crates mają `forbid(unsafe_code)`), Q-12 351 pakietów zarejestrowanych, Q-13 `cargo audit`, Q-14 `cargo deny` (licencje, bany, źródła), Q-19 skrypty, Q-20 brak GitHub Actions |
| Testy negatywne bramek (`scripts/test-gates.ps1`) | **PASS** (82/82 przypadków zgodnych z oczekiwaniem) | nowe N78–N82: zmiana/nowy plik/zmiana `Cargo.toml` pod `crates/` po pomiarze → manifest FAIL; `unsafe` bez SAFETY pod `crates/` → Q-11 FAIL; brak `rusqlite` w rejestrze → Q-12 FAIL |
| Manifest pomiarowy `manifest-lib-3.json` | **PASS** przed przebiegiem, po przebiegu (runner) i po wszystkich bramkach | manifesty przebiegów 1–2 zostały unieważnione późniejszymi zmianami kodu (oczekiwane; patrz §4) |
| `scripts/check-docs.ps1 -Mode All` | zob. raport końcowy | wykonywane po zapisie dokumentacji |
| `scripts/check-no-workflows.ps1` (Q-20) | **PASS** | brak plików CI/CD i botów |
| Logo (Q-03) | **PASS** | SHA-256 zgodny |
| Procesy-sieroty (Q-17 + runner) | **PASS** | brak `mf-*`, ffmpeg, ffprobe |

Dostosowania bramek do `crates/`: DOC-06 dopuszcza kod pod `poc/` i `crates/`; Q-11 skanuje `poc/**` i `crates/**`; `measure-manifest.ps1` obejmuje źródła `crates/**` (`.rs`, `.toml`); `docs/DEPENDENCIES.md` zawiera rusqlite 0.43.0, libsqlite3-sys 0.40.0, fallible-iterator, fallible-streaming-iterator, vcpkg oraz zaktualizowane wiersze cc/shlex/find-msvc-tools/pkg-config (teraz kompilowane na Windows). `deny.toml` bez zmian (MIT / Apache-2.0).

## Dopisek Task 010 (2026-12-02)

Wyniki tego raportu **nie zostały zmienione**: LIB-12 i LIB-14 pozostają FAIL. Task 010 ([raport Phase 02-B](PHASE_02_B_LIBRARY_RELIABILITY.md)) zbadał przyczynę (stały koszt dekodera na workera), wprowadził zwalnianie urządzeń w bezczynności i dodał **nowe** scenariusze z osobnymi kryteriami: LIB-12R PASS, LIB-14R FAIL (maksimum procesu okna ≈ 904–959 MiB wobec < 800; sam renderer ≈ 452 MiB). Wyjaśnienie `probe_errors = 0` (§ liczniki) i rozwiązanie L-55 (4), (6), (7) są w raporcie Phase 02-B.
