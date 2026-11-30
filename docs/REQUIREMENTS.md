# REQUIREMENTS — specyfikacja i identyfikatory wymagań

Źródło prawdy dla wymagań. Cel i zasady: [PROJECT_VISION.md](PROJECT_VISION.md). Fazy realizacji: [ROADMAP.md](ROADMAP.md).

**Konwencja:** `REQ-<OBSZAR>-<nr>`; priorytet `MUST` (rdzeń), `SHOULD`, `MAY`; kolumna *Faza* wskazuje fazę, w której wymaganie jest pierwszy raz weryfikowane (PoC → `P01`, docelowa implementacja → numer fazy). Status wszystkich wymagań na koniec Phase 00: `NOT STARTED` (brak kodu). Wymagania „nie obiecujemy” (NO-*) opisują świadome ograniczenia uczciwości wobec użytkownika.

## A. Media Library (LIB)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-LIB-01 | Dowolna liczba folderów z multimediami; opcjonalnie podfoldery | MUST | 02 |
| REQ-LIB-02 | Wykrywanie nowych, przeniesionych i usuniętych plików (watcher + skan uzgadniający) | MUST | 02 |
| REQ-LIB-03 | Import nagrań z innych aplikacji (w tym GG, OBS) **bez kopiowania** do własnego katalogu | MUST | 02 |
| REQ-LIB-04 | Szybkie miniaturki generowane leniwie, z budżetem cache na dysku (limit rozmiaru, polityka wygaszania) | MUST | 02 |
| REQ-LIB-05 | Sortowanie, filtrowanie, wyszukiwanie; grupowanie po grze, dacie, folderze, tagu | MUST | 02 |
| REQ-LIB-06 | Metadane: rozmiar, długość, rozdzielczość, FPS, kodeki, bitrate, liczba ścieżek audio | MUST | 02 |
| REQ-LIB-07 | Ulubione; „Pokaż w Eksploratorze” | SHOULD | 02 |
| REQ-LIB-08 | Skalowanie do dużych bibliotek: wirtualizacja listy, brak jednoczesnego ładowania wszystkich miniaturek/mediów | MUST | 02 |
| REQ-LIB-09 | Biblioteka użyteczna bez uruchomionego silnika nagrywania | MUST | 02 |

## B. Media Player (PLY)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-PLY-01 | Szybkie otwieranie; dekodowanie sprzętowe jeśli dostępne; kontrolowany fallback programowy (z informacją dla użytkownika) | MUST | 03 |
| REQ-PLY-02 | Płynne przewijanie, krok klatka-po-klatce, zmiana prędkości, pełny ekran | MUST | 03 |
| REQ-PLY-03 | Obsługa różnych rozdzielczości, FPS i zmiennego FPS (VFR) | MUST | 03 |
| REQ-PLY-04 | **Jednoczesne** odtwarzanie wielu ścieżek audio; głośność, mute, solo per ścieżka; głośność globalna | MUST | 03 |
| REQ-PLY-05 | Uszkodzone/niekompletne pliki nie crashują aplikacji (błąd izolowany, czytelny komunikat) | MUST | 03 |
| REQ-PLY-06 | Samodzielny odtwarzacz bez silnika nagrywania | MUST | 03 |

## C. Clip Editor (EDT)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-EDT-01 | Oś czasu; wybór początku/końca; precyzyjne przycinanie; podgląd przyciętego fragmentu | MUST | 04 |
| REQ-EDT-02 | Wycinanie fragmentów ze środka | MUST | 04 |
| REQ-EDT-03 | Undo/redo | MUST | 04 |
| REQ-EDT-04 | Wizualizacja ścieżek audio i przebiegi falowe; głośność/mute/solo per ścieżka | MUST | 04 |
| REQ-EDT-05 | Kadrowanie obrazu, zmiana proporcji | SHOULD | 04 |
| REQ-EDT-06 | Zapis projektów edycji; **odzyskiwanie niezapisanej sesji po awarii** | MUST | 04 |
| REQ-EDT-07 | **Niedestrukcyjność**: zmiana cięć/audio nie przekodowuje nagrania ani nie nadpisuje oryginału; projekt = opis edycji (EDL) | MUST | 04 |

## D. Capture Engine (CAP)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-CAP-01 | Nagrywanie gry, wybranej aplikacji/okna, całego ekranu; wiele monitorów | MUST | 01 PoC → 06 |
| REQ-CAP-02 | Ręczny start/stop; automatyczne wykrywanie gier; profile per gra/aplikacja | MUST | 06/07 |
| REQ-CAP-03 | Konfigurowalne: rozdzielczość, FPS, kodek, bitrate | MUST | 06 |
| REQ-CAP-04 | Kodowanie sprzętowe (NVENC/AMF/QSV/MF) z kontrolowanym fallbackiem | MUST | 01 PoC → 06 |
| REQ-CAP-05 | Obsługa zmiany rozdzielczości, przełączania okien i **utraty źródła obrazu** | MUST | 06 |
| REQ-CAP-06 | Minimalny wpływ na FPS gry (mierzony: frametime) | MUST | 01 PoC → 08 |
| REQ-CAP-07 | Jawny, prawdziwy stan nagrywania dla użytkownika (klatki gubione, stan źródeł, miejsce na dysku) | MUST | 06 |
| REQ-CAP-08 | Preferencja udokumentowanych mechanizmów systemowych (WGC, DXGI DD); **zakaz** obchodzenia anti-cheat/ochrony treści | MUST | 01 |
| NO-CAP-01 | Nie obiecujemy, że każda metoda przechwyci każdą grę/tryb fullscreen/tytuł z anti-cheat | — | — |

## E. Audio Engine (AUD) — krytyczne

Terminologia (obowiązuje w całym projekcie): **źródło** (source: urządzenie lub proces/drzewo procesów), **ścieżka** (track: strumień audio w pliku wynikowym, może łączyć wiele źródeł), **kanał** (mono/stereo/wielokanałowy wewnątrz ścieżki), **miks** (połączenie ścieżek/źródeł w jeden strumień).

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-AUD-01 | Źródła: mikrofon, dźwięk gry, Discord, Spotify, przeglądarka, inne aplikacje, wybrane urządzenia, dźwięk systemowy (w zakresie technicznie możliwym) | MUST | 01 PoC → 06 |
| REQ-AUD-02 | Użytkownik decyduje: które źródła, które do osobnych ścieżek, które grupowane w jednej, nazwy i kolejność ścieżek, głośność źródeł, profile per gra | MUST | 06 |
| REQ-AUD-03 | **Brak arbitralnego limitu liczby ścieżek**; limity wynikają wyłącznie z mierzalnych możliwości (sprzęt, kodek, kontener, wydajność) i są jawnie raportowane | MUST | 01 → 06 |
| REQ-AUD-04 | Identyfikacja aplikacji niezależna od tymczasowego PID (np. ścieżka exe + reguły); obsługa drzewa procesów; restart aplikacji źródłowej | MUST | 01 → 06 |
| REQ-AUD-05 | Zmiana/odłączenie urządzenia audio w trakcie nagrywania bez restartu aplikacji; odzyskanie źródła | MUST | 06 |
| REQ-AUD-06 | Wspólna podstawa czasu A/V; resampling różnych częstotliwości; korekcja dryfu zegarów; obsługa ciszy, opóźnień, utraty pakietów, rozłączeń | MUST | 01 → 06 |
| REQ-AUD-07 | Zapobieganie podwójnemu nagrywaniu tego samego źródła (np. loopback urządzenia + loopback procesu) | MUST | 06 |
| REQ-AUD-08 | Nagrane ścieżki miksowalne niezależnie w edycji; eksport zarówno z osobnymi ścieżkami, jak i z jednym zmiksowanym strumieniem (kompatybilność z portalami) | MUST | 04/05 |
| NO-AUD-01 | Nie obiecujemy rozdzielenia dźwięków, które aplikacja źródłowa wysyła już jako nierozdzielny miks | — | — |

## F. Instant Replay (REP)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-REP-01 | Globalny skrót klawiszowy zapisuje ostatnie N sekund/minut (konfigurowalne) | MUST | 07 |
| REQ-REP-02 | Bufor kołowy **zakodowanych segmentów** (nie surowych klatek); budżet RAM i dysku; polityka retencji | MUST | 01 PoC → 07 |
| REQ-REP-03 | Segmenty używane przez zapisywany klip są chronione przed usunięciem; wielokrotne użycie skrótu działa poprawnie | MUST | 07 |
| REQ-REP-04 | Odzyskiwanie możliwie dużej części danych po awarii | MUST | 07 |
| REQ-REP-05 | Przewidywalne zachowanie przy zapełnionym dysku; powiadomienie o zapisie klipu; brak nieograniczonego wzrostu pamięci | MUST | 07 |
| REQ-REP-06 | Wybór RAM / dysk / hybryda **na podstawie pomiarów** (PoC) | MUST | 01 |

## G. Kontrola rozmiaru (SIZE)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-SIZE-01 | Tryby: stała jakość (CRF/CQ/QVBR), docelowy średni bitrate, ograniczony VBR, CBR (gdy enkoder wspiera), maksymalna jakość, profile z budżetem rozmiaru | MUST | 05/06 |
| REQ-SIZE-02 | Estymacja: MB/min, GB/h, szacowany rozmiar klipu; uwzględnia sumę bitrate'ów wszystkich ścieżek audio i narzut kontenera; pokazuje przedział niepewności (szacowane vs rzeczywiste) | MUST | 06 |
| REQ-SIZE-03 | Jednoznaczne jednostki: **MB** (10^6 B), **MiB** (2^20 B), **GB**, **GiB**, **Mb/s** (megabity/s), **MB/s** (megabajty/s) — UI nigdy nie miesza ich bez oznaczenia | MUST | 06 |
| NO-SIZE-01 | Nie deklarujemy twardej gwarancji rozmiaru wynikającej wyłącznie z ustawienia bitrate'u (twarda gwarancja tylko przez weryfikację pliku wynikowego w eksporcie — REQ-EXP-06) | — | — |

## H. Export Engine (EXP)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-EXP-01 | Eksport bez przekodowania (stream copy), gdy technicznie możliwy; przekodowanie, gdy dokładność cięcia tego wymaga (cięcie na GOP/keyframe vs precyzyjne) — z informacją dla użytkownika | MUST | 05 |
| REQ-EXP-02 | Wybór formatu, kodeka, rozdzielczości, FPS; kodowanie sprzętowe | MUST | 05 |
| REQ-EXP-03 | Zachowanie wybranych osobnych ścieżek audio ALBO jeden zmiksowany strumień | MUST | 05 |
| REQ-EXP-04 | Limit rozmiaru: presety 10/25/50/100 MB i własny limit | MUST | 05 |
| REQ-EXP-05 | Kolejka eksportów; postęp; anulowanie; obsługa błędów; zarządzanie plikami tymczasowymi | MUST | 05 |
| REQ-EXP-06 | **Twardy limit rozmiaru:** eksport nie jest `SUCCESS`, dopóki rzeczywisty rozmiar pliku nie spełnia limitu; weryfikacja rozmiaru i poprawności pliku wynikowego | MUST | 05 |
| REQ-EXP-07 | Kodowanie wieloprzebiegowe z marginesem bezpieczeństwa i **ograniczoną** liczbą ponowień; brak nieskończonej pętli; gdy niemożliwe — komunikat i propozycja zmiany ustawień | MUST | 05 |
| REQ-EXP-08 | Bezpieczny zapis: plik tymczasowy → weryfikacja → atomowy rename; oryginał nigdy nadpisany | MUST | 05 |
| REQ-EXP-09 | Integracje z portalami (Discord, YouTube) — późniejszy etap, nie mogą warunkować podstawowego eksportu | MAY | 09 |

## I. Wymagania niefunkcjonalne i przekrojowe (NFR)

| ID | Wymaganie | Faza |
|---|---|---|
| REQ-NFR-01 | Brak nieograniczonych kolejek/buforów/cache; limity jawne i testowane | od 01 |
| REQ-NFR-02 | UI nie jest blokowany przez I/O, dekodowanie, kodowanie, indeksowanie | od 01 |
| REQ-NFR-03 | Brak wycieków pamięci, uchwytów, zasobów GPU w testach długotrwałych (metodologia: [PERFORMANCE.md](PERFORMANCE.md#5-metodologia-wykrywania-wycieków)) | od 01 |
| REQ-NFR-04 | Awaria komponentu ryzykownego (dekoder, enkoder, sonda) nie zabija całej aplikacji (izolacja — [ARCHITECTURE.md](ARCHITECTURE.md#6-izolacja-awarii)) | od 01 |
| REQ-NFR-05 | Odzyskiwanie po awarii: nagrania, sesje edytora, kolejka eksportów | od 04 |
| REQ-NFR-06 | High-DPI; obsługa mysz+klawiatura; ciemny motyw domyślny | od 01 PoC UI |
| REQ-NFR-07 | Dystrybucja zgodna z licencjami (FFmpeg, kodeki, UI) — [RESEARCH.md](RESEARCH.md#licencje) | od 01 |
| REQ-NFR-08 | Wszystkie dane lokalne; zero telemetrii; zero konta; zero chmury domyślnie | zawsze |
| REQ-NFR-09 | Brak automatycznego usuwania zapisanych klipów bez jawnej zgody (retencja tymczasowych segmentów ≠ usuwanie klipów) | zawsze |
| REQ-NFR-10 | Dokumentacja aktualna względem kodu (bramka dokumentacyjna) | zawsze |

## J. Śledzenie

Mapowanie wymagań → fazy → testy będzie utrzymywane w [TESTING.md](TESTING.md#6-macierz-wymagań-i-testów) (w Phase 00 pusta macierz z planowanymi typami testów — bez implementacji).
