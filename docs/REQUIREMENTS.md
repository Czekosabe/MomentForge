# REQUIREMENTS — specyfikacja i identyfikatory wymagań

Źródło prawdy dla wymagań. Cel i zasady: [PROJECT_VISION.md](PROJECT_VISION.md). Fazy realizacji: [ROADMAP.md](ROADMAP.md).

**Konwencja:** `REQ-<OBSZAR>-<nr>`; priorytet `MUST` (rdzeń), `SHOULD`, `MAY`; kolumna *Faza* wskazuje fazę, w której wymaganie jest pierwszy raz weryfikowane (PoC → `P01`, docelowa implementacja → numer fazy). Status wszystkich wymagań na koniec Phase 00: `NOT STARTED` (brak kodu). Wymagania „nie obiecujemy” (NO-*) opisują świadome ograniczenia uczciwości wobec użytkownika.

## A. Media Library (LIB)

> **Aktualizacja Task 010 (Phase 02-B, 2026-12-02, checkpoint rozwojowy opublikowany w Task 011):** REQ-LIB-12 (niedostępne dyski/foldery — dane użytkownika nie są tracone: testy PASS, [ADR 0018](adr/0018-clip-identity-user-data-and-migrations.md)) i REQ-LIB-04 (cache dyskowy 256 MiB, LRU, czyszczenie bez utraty danych użytkownika) — **zaimplementowane i zmierzone**; REQ-LIB-01 — natywne okno wyboru folderu (testy automatyczne; ręcznie niezweryfikowane); REQ-LIB-08 — wymaganie pamięciowe: **LIB-14R FAIL** (okno jako całość > 800 MiB, L-56). Raport: [Phase 02-B](phases/PHASE_02_B_LIBRARY_RELIABILITY.md).

> **Aktualizacja Task 025 (2026-12-08, publikowane jako commit 23; [raport](phases/GAME_DISCOVERY.md), D-144…D-148, ADR 0057):** warstwa **wykrywania** dla REQ-GDI-01…08 (adaptery Steam i Epic zweryfikowane na rzeczywistej instalacji; pozostałe launchery z REQ-GDI-04 jawnie `Unsupported`; ręczne dodawanie regułą), REQ-SRC-02/03 (brak okna = brak źródła; tożsamość = PID + czas utworzenia, reguły po ścieżce/katalogu/nazwie/klasie okna/rodzicu), REQ-PRF-01/02 (sześć polityk, `block` absolutny, plik reguł z zapisem atomowym) i REQ-SWT-01…03 w warstwie decyzyjnej (przypięcie, histereza, brak cichego fallbacku do pulpitu, `Ambiguous`). REQ-GDI-07: research w RESEARCH.md. REQ-GDI-08: Minecraft Java rozpoznany z prawdziwego okna (środowisko Java + klasa okna + tytuł), Bedrock tylko syntetycznie. **Nie zrealizowane (faza 06):** integracja z oknem/zasobnikiem/skrótem, przechwytywanie i nagrywanie — kolumna „Faza” i status tych wymagań bez zmian (ZAPLANOWANE). Koszt tła zmierzony (PERFORMANCE.md); wpływ na grę niezmierzony (L-185).

> **Aktualizacja Task 024 (2026-12-08, publikowane jako commit 21; [raport](phases/EXTENDED_MEDIA_COMPATIBILITY.md), D-139…D-143, ADR 0056):** zrealizowane w zakresie zgodności mediów (bez nowych identyfikatorów): zapis szybki i eksport ze źródła HEVC Main 8-bit SDR 4:2:0 (MP4, MKV) — zweryfikowane na materiale syntetycznym; odtwarzanie, seek i UX HEVC w oknie **NOT RUN**; zapis dokładny z HEVC niedostępny (odmowa z komunikatem); Main10/HDR/AV1/4K tylko scharakteryzowane.
> **Aktualizacja Task 023 (2026-12-07, opublikowane jako commit 20 `4fcca4e`; [raport](phases/ADVANCED_LIBRARY_ORGANIZATION.md), D-131…D-138, ADR 0055):** zrealizowane w zakresie biblioteki (bez nowych identyfikatorów): REQ-LIB-19 (tagi, notatki, kolekcje; stan „edytowany” celowo nie jest udawany — „Nieukończone edycje” to klipy z zapisaną, nieukończoną edycją w magazynie edytora), REQ-LIB-21 (zbiorcze tagi, gra i ulubione na dokładnie zaznaczonych klipach), REQ-LIB-26 (wirtualne kolekcje = kolekcje ręczne i inteligentne), REQ-LIB-05 (grupowanie po grze, miesiącu i folderze; **grupowanie po tagu odroczone**, L-160). Dowody: ORG-* w raporcie; NOT RUN: edytor reguł w prawdziwym oknie (L-165).

> **Status Phase 02-A (2026-12-02, wykonane lokalnie, niezatwierdzone):** REQ-LIB-01 (foldery, podfoldery), -03/-11 (import bez kopiowania), -04 (miniatury z budżetem na dysku), -05 (sortowanie, filtrowanie, wyszukiwanie, filtr gry i folderu; **bez grupowania po dacie i tagu**), -06 (metadane bez bitrate), -08 (wirtualizacja), -09 (biblioteka bez nagrywania), -10, -12, -13, -14 — **zaimplementowane i zmierzone** (zob. [raport](phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md)); REQ-LIB-02 — **częściowo** (ręczny rescan wykrywa nowe/zmienione/brakujące; watcher i wykrywanie przeniesień **nie**); REQ-LIB-07 — **częściowo** (ulubione tak; „Pokaż w Eksploratorze” nie). Wymagania wydajnościowe: LIB-12 i LIB-14 mają FAIL w rejestrze (pamięć). Pozostałe wymagania bez zmian — status wymagań poza biblioteką nadal `NOT STARTED` poza PoC.

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-LIB-01 | Dowolna liczba folderów z multimediami; opcjonalnie podfoldery | MUST | 02 |
| REQ-LIB-02 | Wykrywanie nowych, przeniesionych i usuniętych plików (watcher + skan uzgadniający) | MUST | 02 — **zrealizowane lokalnie (Task 017-U/017-V, nieopublikowane):** LIB-WATCH-01 14/14, WATCH-R00…R06 PASS, okno W1–W4 PASS; L-129 otwarte (zasoby sieciowe, brak okresowego skanowania) |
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
| REQ-CAP-01 | Nagrywanie gry, wybranej aplikacji/okna, całego ekranu; wiele monitorów (szczegóły: REQ-SRC-04…12) | MUST | 01 PoC → 06 |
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
| REQ-REP-01 | Globalny skrót klawiszowy zapisuje ostatnie N sekund/minut (konfigurowalne); konfiguracja skrótów: REQ-HKY-01…08; działanie dla wszystkich trybów źródła: REQ-SRC-11 | MUST | 07 |
| REQ-REP-02 | Bufor kołowy **zakodowanych segmentów** (nie surowych klatek); budżet RAM i dysku; polityka retencji | MUST | 01 PoC → 07 |
| REQ-REP-03 | Segmenty używane przez zapisywany klip są chronione przed usunięciem; wielokrotne użycie skrótu działa poprawnie | MUST | 07 |
| REQ-REP-04 | Odzyskiwanie możliwie dużej części danych po awarii | MUST | 07 |
| REQ-REP-05 | Przewidywalne zachowanie przy zapełnionym dysku; powiadomienie o zapisie klipu; brak nieograniczonego wzrostu pamięci | MUST | 07 |
| REQ-REP-06 | Wybór RAM / dysk / hybryda **na podstawie pomiarów** (PoC) | MUST | 01 |
| REQ-REP-07 | **Hierarchia produktu (decyzja właściciela, 2026-12-15/16; D-304):** MomentForge jest przede wszystkim funkcjonalną alternatywą dla SteelSeries GG Moments. **C. Instant Replay jest głównym scenariuszem użytkowym**; **B. Manual Recording** (ręczny Start/Stop do trwałego pliku) jest funkcją dodatkową; **A. Capture** jest warstwą wspólną. Docelowy użytkownik: wybiera źródło, włącza przechwytywanie w tle, ustawia długość historii, normalnie korzysta z komputera, naciska skonfigurowany skrót, zapisuje ostatnie X minut i kontynuuje przechwytywanie bez przerwy | MUST | 07 |
| REQ-REP-08 | **Rozdzielenie pojęć** w specyfikacji, UI i kodzie: **A. Capture** — przechwytywanie źródła obrazu i opcjonalnie autoryzowanych źródeł dźwięku; **B. Manual Recording** — ręczny początek i koniec nagrywania do trwałego pliku; **C. Instant Replay** — ciągłe przechwytywanie w tle do ograniczonego bufora historii, z operacją **Save Clip** (zapis ostatnich X minut). Aktywne przechwytywanie **nie** jest zapisem trwałego nagrania użytkownika | MUST | 07 |
| REQ-REP-09 | Użytkownik **nie musi** ręcznie rozpoczynać nagrywania przed akcją, którą chce zapisać; Instant Replay działa dla: automatycznie wykrytej gry, ręcznie wybranego okna, ręcznie wybranego monitora (wymaganie dotyczące monitora **nie** autoryzuje jego rzeczywistego przechwytywania w testach deweloperskich: `LIVE_MONITOR_CAPTURE_RELEASED = false`) | MUST | 07 (etapowo, REQ-SRC-11) |
| REQ-REP-10 | **[STATUS po Task 046 (D-308): reguła zaimplementowana i przetestowana w modelu `replay-buffer`; integracja z rzeczywistym potokiem — Task 047, NOT RUN]** **Dokładna długość klipu:** przy ustawieniu X minut skrót zapisuje materiał z ostatnich X minut **poprzedzających przyjęcie polecenia**; punkt końcowy = moment przyjęcia polecenia, nie koniec eksportu. Przykład: X = 5 min, skrót o 18:25 ⇒ klip obejmuje 18:20–18:25 z dokładnością wynikającą z granic klatek i próbek audio. **Zakaz** niejawnego wydłużania/skracania (w tym o sekundy sprzed żądanego początku wyłącznie dlatego, że wcześniej wystąpiła klatka kluczowa) z powodu granic segmentów lub klatek kluczowych | MUST | 07 |
| REQ-REP-11 | **Zdefiniowana dokładność** początku, końca i długości z uwzględnieniem rzeczywistego odstępu klatek obrazu i próbek audio (ramka AAC 1024 próbek ≈ 21,33 ms); bez obietnicy dokładności większej, niż reprezentowalna w formacie; **dokładne cięcie nie jest zakładane dla kopiowania strumienia, dopóki nie jest potwierdzone** w odtwarzaczach i edytorach | MUST | 07 |
| REQ-REP-12 | **[STATUS po Task 046 (D-308): reguła zaimplementowana i przetestowana w modelu `replay-buffer`; integracja z rzeczywistym potokiem — Task 047, NOT RUN]** **Niepełny bufor** (np. tuż po uruchomieniu): aplikacja informuje o dostępnej długości; krótszy klip nie jest przedstawiany jako pełny X-minutowy | MUST | 07 |
| REQ-REP-13 | **[STATUS po Task 046 (D-308): reguła zaimplementowana i przetestowana w modelu `replay-buffer`; integracja z rzeczywistym potokiem — Task 047, NOT RUN]** Rozliczone przypadki: zmiana długości klipu w trakcie działania; utrata źródła; nieciągłości materiału; **zmiana źródła i zapobieganie mieszaniu zawartości** (brak automatycznego łączenia materiału z różnych źródeł bez polityki); **kolejne i nakładające się żądania zapisu** | MUST | 07 |
| REQ-REP-14 | **Ciągłe przechwytywanie w tle:** zapis klipu nie zatrzymuje, nie restartuje i niepotrzebnie nie zakłóca przechwytywania; po zapisie przechwytywanie trwa | MUST | 07 |
| REQ-REP-15 | **[STATUS po Task 046 (D-308): reguła zaimplementowana i przetestowana w modelu `replay-buffer`; integracja z rzeczywistym potokiem — Task 047, NOT RUN]** **Bufor ograniczony** pod względem RAM, przestrzeni dyskowej, liczby segmentów, oczekujących operacji zapisu, CPU i GPU; **kontrolowana rotacja i usuwanie przeterminowanych danych tymczasowych**; segmenty potrzebne zapisywanemu klipowi zabezpieczone przed nadpisaniem; bufor tymczasowy wyraźnie oddzielony od zapisanych klipów; **awaria aplikacji i brak miejsca** obsłużone przewidywalnie (odzyskiwanie, REQ-REP-04/05); **brak niejawnego utrwalania obrazu poza okresem bufora**; brak nieograniczonych plików z całej sesji; **brak automatycznego usuwania zapisanych klipów** dla odzyskania miejsca bufora; praca wielogodzinna bez nieograniczonego wzrostu pamięci, kolejek i dysku | MUST | 07 |
| REQ-REP-16 | Konfigurowalne: długość historii/klipu, FPS, rozdzielczość, jakość i rozmiar materiału, limit bufora, lokalizacja bufora i klipów, skrót zapisu, **niezależne ścieżki audio** (źródła audio włączane i wyłączane osobno; bez limitu liczby ścieżek), włączanie/wyłączanie Instant Replay, opcjonalne automatyczne uruchamianie przechwytywania. Prywatność: zawartość bufora nie jest widoczna w logach, dowodach ani niezwiązanych plikach. **Ostateczne wartości domyślne zatwierdza właściciel** (nie agent) | MUST | 07 |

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
| REQ-BRAND-01 | **Każdy program okienkowy MomentForge używa oficjalnej ikony** (od Task 019: symbol z `assets/branding/ikona momentforge.png`, wcześniej pełne logo; wyłącznie skalowanie i konwersja formatu, bez zmian kolorów, przezroczystości i proporcji; pełne logo `Logo MomentForge.png` zostaje do większych elementów, „O aplikacji”, dokumentacji i materiałów; ta sama ikona w przyszłym zasobniku, skrótach i instalatorze): ikona okna i paska zadań (WM_SETICON), ikona pliku wykonywalnego (zasób Windows), tytuł okna bez oznaczeń faz („MomentForge — Biblioteka i edytor”). Pochodne pliki: `assets/branding/derived/` (`scripts/make-branding-icons.ps1`); kontrola: `scripts/task018-verify-branding.ps1` (BRAND-ICON-01). Oba oryginały pozostają bajt w bajt niezmienione, skróty kontrolowane (DOC-04, Q-03; [BRANDING.md](BRANDING.md) §1a, §6). | od Task 018 (trwałe) |
| REQ-EDIT-ANCHOR-01 | **Nowy zakres i chwyt granicy na osi czasu zaczynają się w punkcie wciśnięcia przycisku** (nie w miejscu rozpoznania przeciągnięcia); dotyczy przeciągania w obu kierunkach, powiększenia i krawędzi klipu. Kontrola: testy `editor_ui::tests` + okno rzeczywiste (`scripts/task019-real-ux-l136-l137.ps1`, odchyłka ≤ 2 px). | od Task 019 (trwałe) |
| REQ-PLAY-RESTART-01 | **„Odtwarzaj” po końcu odtwarzania zaczyna od początku** (cały film) lub **od pierwszego zakresu** (podgląd połączony); wznowienie pauzy nie cofa pozycji. Kontrola: `video::tests::play_restarts_after_the_end_and_resumes_a_pause_in_place` + okno rzeczywiste (C6–C8). | od Task 019 (trwałe) |
| REQ-UX-THEME-01 | **Interfejs używa jednego motywu (`theme.rs`)**: ciemny neutralny grafit (tło `#101115`, panele `#15161B`, powierzchnie `#1A1B21`; nazwa i wartości ustalone w 056C, D-318), pomarańcz marki `#FFA332` jako jedyny akcent (zaznaczenie, fokus, główna akcja), osobne kolory sukcesu/ostrzeżenia/błędu; kontrast tekstu ≥ 7:1 (wtórny i stany ≥ 4,5:1, elementy nietekstowe ≥ 3:1); bez cieni, rozmyć i animacji; brak obciętej zawartości w oknach 1000×640 i 1360×820 (kontrola zrzutami). Kontrola: testy `theme::tests` i zrzuty `perf-results/task019/visual/`. | od Task 019 (trwałe) |
| REQ-UX-ACCESS-01 | **Zmiana wyglądu zachowuje wszystkie funkcje użytkownika** (D-315): warianty, parametry, skróty, dane i zabezpieczenia zostają; przenoszenie i grupowanie dozwolone; usunięcie, ograniczenie wariantu, odcięcie drogi lub atrapa tylko z osobną jawną decyzją właściciela. Każda funkcja ma wiersz w rejestrze `docs/feature-access/register.psv` i drogę z normalnego startu; test spójności i testy drzewa widoków (wejście z Startu przez prawdziwe przyciski, menu i skróty, sprawdzenie skutku) są obowiązkowe; wzorzec nie jest generowany z bieżącego UI. Kontrola: `feature_access`, `app::tree_tests`; procedura `docs/procedures/UI_CHANGE_REVIEW.md`. | od Task 056 (trwałe) |
| REQ-UX-THEME-02 | **Obrys kontrolki w spoczynku ≥ 3:1** względem powierzchni (`theme::BORDER_CONTROL`; dekoracyjne separatory wyłączone); animacje i przejścia nadal wykluczone (REQ-UX-THEME-01). Kontrola: `the_theme_meets_the_contrast_goals_on_every_surface`. | od Task 056 (trwałe) |
| REQ-UX-ABOUT-01 | **Okno „O MomentForge”** (przycisk i F1): pełne logo, numer kompilacji z Git, adres repozytorium z kopiowaniem, odnośnik do wykazu komponentów i licencji, jawna informacja „licencja projektu: jeszcze nie wybrana”, „bez konta, telemetrii, chmury i automatycznego sprawdzania aktualizacji”; nie szersze niż okno programu, przewijalne; tekstura tylko gdy okno otwarte. Kontrola: zrzuty 1000×640 (skale 1,0 i 1,5) i test `about::tests`. | od Task 020 (trwałe) |
| REQ-GOP-PROOF-01 | **Pominięcie kroku wstecz przed dokładnym seekiem i wybór startu kopii wymagają dowodu z tablic próbek (`edit_core::gop`): każda próbka synchronizacji = IDR bez obrazów wiodących; brak dowodu = zachowanie zachowawcze; nie-AVC/Matroska/fragmentowany = brak dowodu (jawnie).** Kontrola: GOP-PROOF-01, GOP-NEG-01, SEEK-SAFE-R, SEEK-R04-R ([SAFE_SMART_RENDERING](phases/SAFE_SMART_RENDERING.md)). | MUST | Task 021 | zrealizowane (lokalnie, checkpoint) |
| REQ-SMART-EXP-01 | **Smart rendering wyłącznie jako eksperymentalne CLI (`poc/smart-render`), domyślnie nieużywane, bez UI i bez obietnicy w README; wynik publikowany tylko po weryfikacji, tylko do katalogu `smart-experimental`, bez niejawnego fallbacku, z odmową i przyczynami; niezależny walidator v2.** Kontrola: SMART-VERIFY-01/NEG, SMART-RUST-01, SMART-SAFE-01. | MAY | Task 021 | eksperyment (L-151, L-152 otwarte) |
| REQ-PLAY-SEEK-01 | **Seek w odtwarzaczu: podgląd podczas przeciągania nie udaje wyniku dokładnego; dokładny seek po puszczeniu zawsze kończy działanie; odstęp przed celem pomijany tylko z dowodem braku obrazów wiodących.** Kontrola: SEEK-R02 (S1/F3), PLY-03R (S7), testy `coalesce_seeks`, `no_reordering_of`, `all_keys_clean`. | od Task 020 (trwałe) |
| REQ-NFR-08 | Wszystkie dane lokalne; zero telemetrii; zero konta; zero chmury domyślnie | zawsze |
| REQ-NFR-09 | Brak automatycznego usuwania zapisanych klipów bez jawnej zgody (retencja tymczasowych segmentów ≠ usuwanie klipów) | zawsze |
| REQ-NFR-10 | Dokumentacja aktualna względem kodu (bramka dokumentacyjna) | zawsze |

## J. Śledzenie

Mapowanie wymagań → fazy → testy będzie utrzymywane w [TESTING.md](TESTING.md#6-macierz-wymagań-i-testów) (w Phase 00 pusta macierz z planowanymi typami testów — bez implementacji).

---

## Dodatek Task 007 (2026-12-01): wymagania produktowe właściciela

Źródło uzasadnień, priorytetów, zależności i stanu: [FEATURE_BACKLOG.md](FEATURE_BACKLOG.md) (tam też tabela śledzenia „pomysł → ID → dokument → faza → status”). **Znaczniki źródła w treści:** **[W]** wymaganie wynikające bezpośrednio z wypowiedzi właściciela · **[K]** propozycja koordynatora · **[D]** wymaga przyszłej decyzji · **[E]** rozwiązanie eksperymentalne (kandydat) · **[Z]** decyzja zatwierdzona. Zapis wymagania **nie oznacza implementacji**. Liczbowe „cele badawcze” to propozycje do zweryfikowania pomiarem, nie osiągnięcia.

## K. Moduł nagrywania opcjonalny (MOD)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-MOD-01 | [W] Klipowanie i nagrywanie można całkowicie wyłączyć; biblioteka, odtwarzacz, edytor i eksport działają niezależnie od nagrywania | MUST | 02 → 06 |
| REQ-MOD-02 | [W] Wyłączony moduł nie uruchamia capture workera, sesji przechwytywania, mikrofonu, loopbacku audio, enkodera ani bufora Instant Replay (weryfikowane brakiem procesów, uchwytów i zasobów GPU) | MUST | 06 |
| REQ-MOD-03 | [W] Zasoby nagrywania są przydzielane na żądanie; wyłączenie funkcji rzeczywiście je zwalnia (mierzone) | MUST | 06/08 |
| REQ-MOD-04 | [W] Tryb „tylko biblioteka i edytor” jest pełnoprawnym sposobem użycia | MUST | 02–05 |
| NO-MOD-01 | Wyłączone nagrywanie nie jest tożsame z ukryciem przycisków | — | — |

## L. Biblioteka — rozszerzenia (LIB-10…)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-LIB-10 | [W] Wiele folderów z różnych dysków; widok wszystkich nagrań oraz widoki poszczególnych folderów | MUST | 02 |
| REQ-LIB-11 | [W] Pliki z folderów SteelSeries GG, OBS i innych aplikacji obsługiwane bez kopiowania, przenoszenia i ponownego kodowania | MUST | 02 |
| REQ-LIB-12 | [W] Bezpieczna obsługa niedostępnych dysków i katalogów (wpis oznaczony jako niedostępny; metadane nie są tracone) | MUST | 02 |
| REQ-LIB-13 | [W] Brak wielokrotnego indeksowania tego samego pliku przy nakładających się folderach | MUST | 02 |
| REQ-LIB-14 | [W] Indeksowanie wyłącznie do odczytu; oryginalne pliki użytkownika nietknięte | MUST | 02 |
| REQ-LIB-15 | [W] Wygodne otwieranie pojedynczych plików spoza biblioteki | SHOULD | 03 |
| REQ-LIB-16 | [E]/[D] Magazyn metadanych: kandydat SQLite z indeksami, aktualizacją inkrementalną i ograniczonymi zasobowo skanami (decyzja po PoC) | SHOULD | 02 |
| REQ-LIB-17 | [W] Sortowanie i filtrowanie po grze, dacie i rozmiarze pliku | MUST | 02 |
| REQ-LIB-18 | [K] Dodatkowe pola sortowania/filtrowania: nazwa, folder źródłowy, długość, rozdzielczość, FPS, kodek, kontener, liczba ścieżek audio | SHOULD | 02 |
| REQ-LIB-19 | [K] Tagi; ulubione; klipy edytowane i nieedytowane | SHOULD | 02/04 — **Task 023:** tagi, notatki, ulubione i widok „Nieukończone edycje” zrealizowane (dane po tożsamości klipu, schemat v5) |
| REQ-LIB-20 | [K] Wyszukiwanie tekstowe; łączenie wielu filtrów; sortowanie rosnące i malejące | SHOULD | 02 |
| REQ-LIB-21 | [K] Ręczne przypisanie gry; zbiorcze przypisywanie tagów i gier | SHOULD | 02 — **Task 023:** zbiorcze tagi/kolekcje/ulubione/gra na zaznaczonych klipach (≤ 5 000) |
| REQ-LIB-22 | [K] Zapamiętywanie wybranych filtrów i sposobu sortowania | MAY | 02 |
| REQ-LIB-23 | [W]/[K] Rozróżnienie daty utworzenia pliku, daty modyfikacji i rzeczywistej daty nagrania (jeśli dostępna) | MUST | 02 |
| NO-LIB-01 | Nie zakładamy automatycznego rozpoznania gry dla każdego starszego pliku | — | — |

## M. Skalowalność biblioteki (SCL)

Kontekst: właściciel zgłasza zacinanie SteelSeries GG przy dużej liczbie klipów; MomentForge nie może powielać problemu.

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-SCL-01 | [W] Wirtualizacja listy i siatki klipów | MUST | 01 PoC (P01-H) → 02 |
| REQ-SCL-02 | [W] Miniaturki ładowane na żądanie; brak dekodowania każdego filmu przy wejściu do biblioteki; brak jednoczesnego otwierania wszystkich filmów | MUST | 02 |
| REQ-SCL-03 | [W] Ograniczone cache RAM, VRAM i dyskowy (jawne limity i metryki) | MUST | 02 |
| REQ-SCL-04 | [W] Asynchroniczne indeksowanie i generowanie miniaturek; ograniczona liczba równoległych operacji; anulowanie zadań niepotrzebnych po przewinięciu | MUST | 02 |
| REQ-SCL-05 | [W] Brak blokującego I/O w wątku UI; brak odświeżania całej biblioteki przy zmianie jednego pliku | MUST | 02 |
| REQ-SCL-06 | [W] Priorytet rozgrywki i aktywnego odtwarzania nad zadaniami pomocniczymi | MUST | 02/06 |
| REQ-SCL-07 | [K] Benchmarki dla 100, 1000, 5000, 10 000 i 50 000 klipów: czas otwarcia biblioteki, przewijanie, wyszukiwanie, filtrowanie, czas klatki UI, opóźnienie reakcji, pamięć, zachowanie w długim przeglądaniu | MUST | 01 (P01-H), 02, 08 |
| REQ-SCL-08 | [K] **Cel badawczy:** 60 FPS UI przy przewijaniu i obsługa 50 000 klipów — niezmierzone, nieosiągnięte | SHOULD | 01–02 |

## N. Odtwarzacz i edytor — rozszerzenia (PLY-07…, EDT-08…)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-PLY-07 | [W] Szybkie otwieranie istniejących lokalnych nagrań | MUST | 01-G → 03 |
| REQ-PLY-08 | [K] Seek do klatki kluczowej i seek dokładny rozróżnione i mierzone osobno; nieaktualne żądania seek anulowane, nie kolejkowane | MUST | 01-G → 03 |
| REQ-PLY-09 | [K] Podstawa pod podgląd wielu zaznaczonych fragmentów (pomijanie niezaznaczonych części) | SHOULD | 03/04 |
| REQ-PLY-10 | [K] Niezależne miksowanie ścieżek (por. PLY-04) z jawną polityką clippingu i headroomu | MUST | 01-G → 03 |
| REQ-PLY-11 | [D] Odtwarzanie HEVC: na tej maszynie dekoder HEVC w Media Foundation jest nieobecny — wymagana decyzja: rozszerzenie systemowe użytkownika albo drugi backend (np. FFmpeg LGPL) jako fallback; użytkownik jest informowany o braku dekodera (nie ma cichej degradacji) | MUST | po P01-H |
| REQ-PLY-12 | [K] Zamknięcie odtwarzacza i przełączenie pliku zwalnia zasoby wideo/audio (w tym `Flush` kontekstu D3D11); brak trendu wzrostu pamięci i uchwytów w 50+ cyklach (zmierzone w P01-G) | MUST | 03 |
| REQ-PLY-13 | [D] Podgląd wideo w oknie bez pełnego GPU→CPU→GPU na klatkę (import tekstury dekodera do renderera) albo udokumentowany, zmierzony koszt kopii przy docelowym rozmiarze podglądu (P01-H: 1,9 ms/klatkę przy 960×540) | SHOULD | po P01-H |
| REQ-PLY-14 | [K] Seek do klatki w pobliżu klatki kluczowej otwartego GOP wybiera POPRZEDNIĄ klatkę kluczową, gdy klatki wiodące nie są odtwarzalne (HEVC: L-42) | MUST | 03 |
| REQ-UI-01 | [K] Lista/siatka biblioteki rysuje wyłącznie widoczne elementy (+ bufor); liczba rysowanych kart nie zależy od liczby klipów (P01-H: 28 przy 100…50 000) | MUST | 03 |
| REQ-UI-02 | [K] Miniaturki ładowane poza wątkiem UI, z ograniczoną liczbą wątków i kolejką, limitem pamięci wyrażonym w bajtach i anulowaniem żądań nieaktualnych | MUST | 03 |
| REQ-UI-03 | [K] Bezczynny interfejs nie renderuje bez potrzeby (P01-H: 1 klatka/10 s) i nie uruchamia modułu nagrywania; zminimalizowane okno nie jest rysowane | MUST | 03 |
| REQ-UI-04 | [K] Błąd lub uszkodzenie pliku multimediów nie blokuje interfejsu i jest pokazany użytkownikowi; plik odrzucany przed backendem, gdy struktura kontenera jest nieprawidłowa (L-41) | MUST | 03 |
| REQ-EDT-08 | [W] Wiele niezależnych przedziałów czasowych na osi filmu; liczba przedziałów nie jest ograniczona modelem danych (np. 0:00–1:00 i 4:00–5:00 z 5-minutowego filmu) | MUST | 04 |
| REQ-EDT-09 | [W] Dodawanie i usuwanie zaznaczonych fragmentów; edycja początku i końca każdego | MUST | 04 |
| REQ-EDT-10 | [W] Podgląd zaznaczonych momentów i pomijanie niezaznaczonych części w podglądzie | MUST | 04 |
| REQ-EDT-11 | [W] Zapis wybranych fragmentów jako jeden połączony film albo jako osobne filmy | MUST | 04/05 |
| REQ-EDT-12 | [W] Zachowanie poprawnej synchronizacji A/V; niezależne operacje na ścieżkach audio | MUST | 04 |
| REQ-EDT-13 | [K]/[D] Zdefiniowane zachowanie: nakładające się zakresy (propozycja: scalanie z informacją), puste zakresy (odrzucane), anulowanie, błędy zapisu (brak plików częściowych) | MUST | 04 |

## O. Tryby zapisu (SAV)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-SAV-01 | [W] **Tryb A „Wytnij i zapisz”:** nowy plik w folderze źródłowym; zachowanie kontenera, kodeków, rozdzielczości, FPS i ścieżek audio, jeśli technicznie możliwe; bez zbędnego przekodowania; jeden połączony klip lub wiele osobnych; automatyczna bezkolizyjna nazwa; nowy klip pojawia się w bibliotece; oryginał nigdy nie jest nadpisany | MUST | 05 |
| REQ-SAV-02 | [W] Preferowanie stream copy tam, gdzie pozwalają granice klatek kluczowych, kontener i parametry strumienia; użytkownik jest informowany o granicach cięcia | MUST | 05 |
| REQ-SAV-03 | [W]/[D] Smart Rendering (ponowne kodowanie tylko fragmentów, które tego wymagają) — wyłącznie badanie, później | MAY | po 05 |
| NO-SAV-01 | Nie obiecujemy cięcia z dokładnością do klatki bez ponownego kodowania | — | — |
| REQ-SAV-04 | [W] **Tryb B „Eksportuj”:** lokalizacja, nazwa, kontener, kodek, rozdzielczość, FPS, jakość i bitrate, maksymalny rozmiar pliku, zachowywane ścieżki audio, połączenie lub rozdzielenie fragmentów | MUST | 05 |
| REQ-SAV-05 | [W] Eksport dostosowany do platform internetowych (presety; por. EXP-04, EXP-09) | SHOULD | 05 |
| REQ-SAV-06 | [W] Ścisły limit rozmiaru uwzględnia rzeczywiste dane wideo, wszystkie ścieżki audio i narzut kontenera; gotowy plik jest sprawdzany (por. EXP-06) | MUST | 05 |

## P. Bezpieczeństwo oryginalnych nagrań (SAF)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-SAF-01 | [W] Domyślnie edycja niedestrukcyjna (por. EDT-07); brak nadpisywania istniejących plików | MUST | 04/05 |
| REQ-SAF-02 | [W] Brak automatycznego usuwania oryginałów | MUST | 05 |
| REQ-SAF-03 | [W] Nowy film jest weryfikowany przed zaoferowaniem usunięcia oryginału; usunięcie wyłącznie po jawnej zgodzie; preferowany Kosz tam, gdzie dostępny i właściwy | MUST | 05 |
| REQ-SAF-04 | [W] Bezpieczna obsługa przerwanej operacji i braku miejsca; możliwość anulowania | MUST | 05 |
| NO-SAF-01 | Brak automatycznego masowego usuwania lub zastępowania plików | — | — |

## Q. Przechowywanie i kompresja klipów (STO)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-STO-01 | [W] Wewnętrzny format przechowywania jest niezależny od formatu eksportu | MUST | 06 |
| REQ-STO-02 | [W] Preferowanie efektywnych sprzętowych enkoderów; H.264, HEVC i AV1 zależnie od rzeczywistych możliwości sprzętu; brak ograniczenia do jednego producenta GPU | MUST | 01 → 06 |
| REQ-STO-03 | [W] Wybór FPS i rozdzielczości nagrywania; wybór priorytetu jakość/rozmiar/kompatybilność; profile dostosowane do możliwości urządzenia | MUST | 06 |
| REQ-STO-04 | [W] Brak ukrytego przełączenia nagrywania na kosztowny enkoder programowy | MUST | 06 |
| REQ-STO-05 | [K] Efektywność kompresji badana przy porównywalnej jakości, nie wyłącznie przy identycznym bitrate | SHOULD | 01 → 06 |
| REQ-STO-06 | [Z] Brak niepotrzebnego dopełniania strumienia w nagrywaniu lokalnym; CBR nie jest preferowanym trybem lokalnego przechowywania ([D-036](DECISIONS.md)) | MUST | 06 |
| REQ-STO-07 | [K] Limit bitrate oddzielony od ścisłego limitu pliku (limit pliku dotyczy eksportu — SAV-06) | MUST | 05/06 |
| REQ-STO-08 | [W] Zarządzanie limitem bufora Instant Replay i rezerwą wolnego miejsca | MUST | 07 |
| REQ-STO-09 | [K]/[D] Profile: Automatyczny, Oszczędzanie miejsca, Zbalansowany, Wysoka jakość, Maksymalna jakość, Kompatybilność, Niestandardowy (bez wyboru parametrów produkcyjnych przed pomiarami) | SHOULD | 06 |
| REQ-STO-10 | [E]/[D] Wewnętrzny kontener: MKV kandydatem, **niezatwierdzony przed P01-E**; porównać MKV, fMP4 i inne uzasadnione pod kątem odporności na awarię, wielu ścieżek audio, przewijania, rozmiaru i edycji; WebM kandydatem do eksportu/przechowywania kompatybilnych strumieni | SHOULD | 01-E |

## R. Audio wielościeżkowe — uzupełnienia (AUD-09…)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-AUD-09 | [W] Niezależna regulacja głośności i wyciszanie ścieżek po nagraniu | MUST | 03/04 |
| REQ-AUD-10 | [W] Zachowanie niezależnych ścieżek przy zwykłym przycinaniu | MUST | 04/05 |
| REQ-AUD-11 | [W] Wybór ścieżek przy eksporcie; eksport miksu albo niezależnych ścieżek zależnie od kontenera | MUST | 05 |
| REQ-AUD-13 | [K] Tożsamość ścieżki audio pochodzi z metadanych kontenera (numer/nazwa/język), nie z indeksu strumienia backendu (MP4: Source Reader odwraca kolejność względem pliku) | MUST | 03/04 |
| REQ-AUD-12 | [W] Wybór źródeł audio bez obowiązkowego SteelSeries Sonar | MUST | 01-B → 06 |

## S. Wydajność produktowa (PERF)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-PERF-01 | [W] Osobne budżety wydajności dla: bezczynności, trybu zasobnika, wyłączonego nagrywania, Instant Replay, aktywnego nagrywania, przeglądania biblioteki, odtwarzania, edycji i eksportu ([PERFORMANCE §3a](PERFORMANCE.md#3a-budżety-stanów-aplikacji-task-007--propozycje)) | MUST | 01–02 (definicja), 08 |
| REQ-PERF-02 | [W] Preferowanie sprzętowego kodowania i dekodowania; ograniczone kolejki i cache; zwalnianie niepotrzebnych zasobów; brak renderowania ukrytego UI bez potrzeby; brak zbędnych usług i procesów; kontrola zużycia podczas grania | MUST | wszystkie |
| REQ-PERF-03 | [W] Brak obowiązkowej telemetrii, konta i usług chmurowych (por. NFR-08) | MUST | zawsze |
| REQ-PERF-04 | [K] **Cele badawcze (nieosiągnięte):** CPU bezczynności < 1% całkowitej mocy maszyny; RAM trybu zasobnika bez nagrywania < 100 MB; płynna biblioteka przy dziesiątkach tysięcy wpisów; testy wielogodzinne 8–24 h przed wydaniem; brak niekontrolowanego wzrostu zasobów | SHOULD | 08 |
| REQ-PERF-05 | [W] Przyszły benchmark MomentForge kontra SteelSeries GG: ten sam komputer, porównywalne warunki i jakość obrazu; wszystkie procesy obu aplikacji; CPU, RAM, VRAM, silniki GPU, I/O, średni FPS gry, 1% low, stabilność, rozmiary filmów, płynność biblioteki ([PERFORMANCE §8](PERFORMANCE.md#8-przyszłe-benchmarki-task-007)) | MUST | 08 |

## T. Badania (RES)

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-RES-01 | [W] Analiza funkcji SteelSeries GG Moments: publiczna dokumentacja, inwentaryzacja funkcji (biblioteka, sortowanie, filtry, odtwarzacz, edytor, eksport), wygoda obsługi, porównanie z MomentForge, wykrycie braków w wymaganiach; opcjonalnie lokalna instalacja i metadane klipów **wyłącznie po wyraźnej zgodzie właściciela** | SHOULD | przed finalizacją wymagań 02/04 |
| NO-RES-01 | Nie przeglądamy prywatnych nagrań właściciela; nie modyfikujemy katalogów ani konfiguracji SteelSeries; nie kopiujemy zamkniętego kodu ani zasobów graficznych | — | — |

## Status po Task 011 (2026-12-02; Phase 03-A, lokalnie)

REQ-PLY-04 (wiele ścieżek audio, głośność i wyciszenie per ścieżka, głośność globalna): **zrealizowane na materiale syntetycznym** (PLY-04/05 PASS, do 8 ścieżek zmierzone); na rzeczywistych klipach nierozstrzygnięte (PLY-13 FAIL). REQ-PLY-01/03: H.264 sprzętowo przez MF; VFR nie badano w Task 011. REQ-PLY-11 (HEVC): **niezrealizowane** — MF nie dekoduje HEVC, jasny komunikat; plan ADR 0022. Nie zrealizowano: krok klatka-po-klatce, zmiana prędkości, pełny ekran (REQ-PLY-02). [raport Phase 03-A](phases/PHASE_03_A_MEDIA_PLAYER_AUDIO.md).

**Status po Task 012 (2026-12-02, lokalnie):** REQ-PLY-08 (seek kluczowy vs dokładny): zrealizowane i zmierzone względem niezależnej referencji (PLY-03R PASS na materiale syntetycznym — 0 z 1824 niezgodności; na rzeczywistych klipach PLY-13R-V FAIL z dwóch jawnych powodów, L-71/L-72). REQ-PLY-11 (HEVC): zrealizowane w backendzie FFmpeg (HEVC-01…05 PASS, sprzętowe D3D11VA udowodnione licznikiem silnika), **nie podłączone do okna biblioteki**; dystrybucja FFmpeg nierozstrzygnięta (ADR 0023). REQ-AUD-13/REQ-PLY-04 na rzeczywistych klipach: cisza na ścieżkach jest zapisana w plikach (PLY-13R-A PASS, 90/90 okien). Kontrakt osi czasu edytora (EDIT-PRE-01): długość, pozycja, PTS, stabilne id ścieżek, seek dokładny, pojedyncza klatka — PASS; **przesunięcia startu ścieżek audio nieraportowane** (warunek wstępny REQ-EDT-12).

## Status po Task 013 (2026-12-03; Phase 04-A, lokalnie)

Stan realizacji wymagań edytora (checkpoint rozwojowy, materiał syntetyczny, szczegóły i liczby: [raport fazy](phases/PHASE_04_A_MULTI_RANGE_EDITOR.md)):

| Wymaganie | Status | Uwagi |
|---|---|---|
| REQ-EDT-01 (oś czasu, początek/koniec, podgląd) | zrealizowane częściowo | oś, dokładne wpisanie czasu, podgląd; ocena obsługi myszą ręczna (L-84) |
| REQ-EDT-02 (wycinanie ze środka) | zrealizowane | zapis dwóch zakresów jako jeden plik bez środka (EDIT-07) |
| REQ-EDT-03 (undo/redo) | zrealizowane | 200 kroków, przeciągnięcie = 1 krok (testy `edit-core`) |
| REQ-EDT-04 (audio per ścieżka) | zrealizowane częściowo | mute/gain/włączenie per ścieżka w podglądzie i w zapisie; przebiegi falowe i miniatury osi czasu lokalnie (Task 017-T, nieopublikowane); wtopienie głośności blokuje zapis szybki |
| REQ-EDT-05 | niezrealizowane | kadrowanie |
| REQ-EDT-06 | **zrealizowane lokalnie (Task 017-U, nieopublikowane)** | autosave opisu edycji w SQLite i odzyskiwanie po restarcie/awarii procesu: EDT-PROJECT-01 8/8 PASS, UX-FINAL-01 17/17 PASS (`g6`); granice: najdłuższy czas niezapisanej zmiany ≈ 3 s + zapis, brak odporności na utratę zasilania, „odłożone” tylko w pamięci (L-128) |
| REQ-EDT-07 (niedestrukcyjność) | zrealizowane | oryginał tylko do odczytu; SHA-256 przed/po (EDIT-12 PASS) |
| REQ-EDT-08…10 | zrealizowane | wiele zakresów (limit 1000), dodawanie/usuwanie/edycja granic, podgląd z pominięciem odrzuconych części |
| REQ-EDT-11 (jeden film albo osobne) | zrealizowane (zapis szybki) | EDIT-07/08 |
| REQ-EDT-12 (synchronizacja A/V) | zrealizowane dla zapisu szybkiego | przesunięcia audio zachowane (EDIT-09.5); `Unknown` blokuje zapis |
| REQ-EDT-13 (nakładanie, puste, anulowanie, błędy) | zrealizowane **z decyzją odmienną od propozycji**: nakładanie jest **odmawiane**, nie scalane (D-068) | puste zakresy odrzucane; brak plików częściowych poza `.part` po awarii (L-81) |
| REQ-SAF (bezpieczeństwo oryginałów) | zrealizowane dla zapisu szybkiego | ADR 0027, EDIT-10…12 |
| Zapis dokładny / ponowne kodowanie | **zrealizowane lokalnie w Task 014** (H.264 + AAC w MP4; HEVC → komunikat; ADR 0030; EDIT-15…20 24/24 PASS dla obu koderów) | ograniczenia: L-91; niezależne od zapisu szybkiego, który pozostaje ograniczonym baseline'em |
| REQ-SAF — odzyskiwanie po awarii (EDIT-22), kolizje po rozpoczęciu zapisu, zmiana źródła, anulowanie, awaria kodera | zrealizowane (Task 014; 9/9 PASS) | NOT RUN: rzeczywisty pełny dysk; wiele klipów = częściowy sukces bez atomowości (ADR 0032) |
| REQ-EDT-04 — stałe wzmocnienie ścieżki | zrealizowane w zapisie dokładnym (EDIT-19a) | nigdy pokazywane jako kopiowanie pakietów |

## U. Task 015 (2026-12-05): wymagania właściciela i propozycje koordynatora — ZAPLANOWANE

**Wszystkie wiersze tej sekcji mają status ZAPLANOWANE (nic nie zaimplementowano ani nie zweryfikowano w Task 015)**, chyba że w kolumnie „Status” napisano inaczej. Typ: **[W]** wymaganie właściciela, **[K]** propozycja koordynatora. Źródło: uzupełnienie Task 015 (rozmowa właściciela z koordynatorem). Priorytet pozostaje: biblioteka → odtwarzacz → edytor → eksport → dopiero opcjonalne nagrywanie (Task 015 nie zmienia kolejności faz).

### U.1 Wykrywanie zainstalowanych gier (Game Discovery) — Phase 06

| ID | Typ | Wymaganie | Pri | Faza | Status |
|---|---|---|---|---|---|
| REQ-GDI-01 | [W] | Wykrywanie zainstalowanych gier i aplikacji na różnych dyskach; brak założenia, że gry leżą w katalogu launchera; niestandardowe lokalizacje; wiele bibliotek jednego launchera | MUST | 06 | ZAPLANOWANE |
| REQ-GDI-02 | [W] | Gry bez launchera, aplikacje przenośne i emulatory; ręczne dodawanie brakujących gier | MUST | 06 | ZAPLANOWANE |
| REQ-GDI-03 | [K] | Architektura: niezależne adaptery launcherów (lokalne manifesty, rejestr, dostępne metadane), weryfikacja rzeczywistej lokalizacji plików, lokalna baza wykrytych gier i profili, aktualizacja przyrostowa; ograniczony skan dodatkowych katalogów; opcjonalne rozszerzone wyszukiwanie dysków z kontrolą kosztów | SHOULD | 06 | ZAPLANOWANE |
| REQ-GDI-04 | [W] | Kandydaci do obsługi (lista otwarta, uwzględnić także mniej popularne): Steam, Epic Games, GOG Galaxy, EA app, Ubisoft Connect, Battle.net, Xbox/Microsoft Store, Riot Client, Rockstar Games Launcher, Amazon Games, Minecraft Launcher, Prism Launcher, Modrinth App, CurseForge, Papaya Play, Wargaming Game Center, HoYoPlay, Nexon Launcher, Gameforge Client, NCSoft PURPLE, emulatory, gry bez launchera. **Kompatybilność wolno deklarować dopiero po zweryfikowaniu formatu danych i zachowania danego launchera** | MUST | 06 | ZAPLANOWANE |
| REQ-GDI-05 | [W] | Podstawowe wykrywanie bez logowania do kont launcherów, bez pobierania prywatnych danych użytkownika, bez uprawnień administratora i bez usługi systemowej | MUST | 06 | ZAPLANOWANE |
| REQ-GDI-06 | [K] | Brak ciągłych kosztownych skanów; indeks wszystkich plików komputera nie jest utrzymywany w RAM bez udowodnionej potrzeby; wyszukiwarka plików nie jest obowiązkowym komponentem (zatwierdzono: brak nowej zależności) | MUST | 06 | ZAPLANOWANE |
| REQ-GDI-07 | [K] | Research przed implementacją (porównanie: odczyt manifestów, zdarzenia systemowe, ograniczony skan katalogów, opcjonalne szybkie indeksowanie NTFS): zapisane źródła referencyjne w [RESEARCH.md](RESEARCH.md) (Playnite, Everyfind, goz, Anything, Steam, `SetWinEventHook`, Windows Graphics Capture, USN Journal, `FSCTL_ENUM_USN_DATA`); żadne z nich nie zostało jeszcze przeczytane w całości ani zweryfikowane | MUST | 06 (przed kodem) | ZAPLANOWANE |
| REQ-GDI-08 | [W] | Minecraft: Java Edition, Bedrock Edition, różne launchery, współdzielone środowiska uruchomieniowe (np. `javaw.exe`), kilka jednoczesnych instancji, gry z niestandardowymi launcherami, aplikacje uruchamiane przez proces pośredniczący, ręczne zapisanie brakującej reguły. **Nie klasyfikować każdej aplikacji Java jako Minecrafta.** Powód: właściciel zgłasza, że SteelSeries GG nie wykrywał Minecrafta i próby zapisu klipów kończyły się brakiem nagrania | MUST | 06 | ZAPLANOWANE |

### U.2 Wybór źródła nagrywania, profile i blacklista — Phase 06 (rozszerza REQ-CAP-01, CAP-02, CAP-05, CAP-07)

| ID | Typ | Wymaganie | Pri | Faza | Status |
|---|---|---|---|---|---|
| REQ-SRC-01 | [W] | Tryby źródła: (1) automatyczne wykrywanie aktywnych gier, (2) ręczny wybór aktualnie otwartego okna, (3) ręczny wybór uruchomionego procesu z listy (jak Menedżer zadań), (4) dodanie nieuruchomionej aplikacji przez wskazanie EXE, folderu lub innej zweryfikowanej tożsamości, (5) nagrywanie wybranego monitora/pulpitu („pulpit” = jeden wybrany monitor; wszystkie monitory naraz poza zakresem — REQ-SRC-08). Uzupełnione 2026-12-11: trzy równorzędne tryby obrazu, wybór okna i monitora, utrata źródła — [§W](#w-źródła-przechwytywania-i-skróty-klawiszowe-wymagania-właściciela-2026-12-11) (REQ-SRC-04…12) | MUST | 06 | ZAPLANOWANE |
| REQ-SRC-02 | [W] | Proces bez przechwytywalnego okna nie jest automatycznie dostępnym źródłem obrazu | MUST | 06 | ZAPLANOWANE |
| REQ-SRC-03 | [W] | Aplikacja nie jest identyfikowana wyłącznie po PID ani nazwie EXE; uwzględnić ścieżkę, tożsamość procesu, czas jego utworzenia, okno, drzewo procesów, metadane launchera i reguły użytkownika; zapisane profile działają po ponownym uruchomieniu gry i systemu | MUST | 06 | ZAPLANOWANE |
| REQ-PRF-01 | [W] | Polityki profilu aplikacji: automatycznie nagrywaj · nagrywaj tylko po ręcznym wyborze · ignoruj podczas automatycznego wykrywania · całkowicie zablokuj jako źródło · tylko obraz · tylko audio; reguły przechwytywania obrazu i audio są rozróżnione | MUST | 06 | ZAPLANOWANE |
| REQ-PRF-02 | [W] | Blacklista bezwzględna ma pierwszeństwo przed automatycznym i ręcznym wyborem, dopóki użytkownik jawnie nie zmieni reguły | MUST | 06 | ZAPLANOWANE |
| REQ-PRF-03 | [W] | Ograniczenia prywatności przy przechwytywaniu całego monitora są jawnie opisane; **nie obiecujemy** niezawodnego usuwania z nagrania okien innych aplikacji | MUST | 06 | ZAPLANOWANE |
| REQ-PRF-04 | [W] | Tryb wstrzymania nagrywania przy wykryciu zablokowanego lub niejednoznacznego źródła oraz przy blokadzie sesji Windows | MUST | 06 | ZAPLANOWANE |
| REQ-SWT-01 | [W] | Ręcznie przypięte dozwolone źródło ma pierwszeństwo; Alt+Tab nie zmienia automatycznie nagrywania gry na pulpit | MUST | 06 | ZAPLANOWANE |
| REQ-SWT-02 | [W] | Opcjonalne podążanie za aktywną dozwoloną grą; konfigurowalne priorytety profili; ręczny wybór i przełączanie przez UI, zasobnik lub skrót; rozpoznawanie zamknięcia i ponownego uruchomienia gry | SHOULD | 06 | ZAPLANOWANE |
| REQ-SWT-03 | [W]/[K] | Ograniczenie nadmiernego przełączania przy szybkich zmianach fokusu (histereza); **brak cichego fallbacku do nagrywania pulpitu**; przy niejednoznaczności nagrywanie nie rozpoczyna się przypadkowo; domyślnie jedna aktywna sesja przechwytywania obrazu | MUST | 06 | ZAPLANOWANE |
| REQ-SWT-04 | [W] | Bufor Instant Replay zachowuje tożsamość źródła i generacji; zasady dostępności wcześniejszych klipów po zmianie źródła (bez mieszania nagrań różnych gier) | MUST | 06/07 | ZAPLANOWANE |

### U.3 Faktyczny status nagrywania; autostart i zasobnik — Phase 06/07 (status), 06 lub 09 (autostart; zależnie od zależności)

| ID | Typ | Wymaganie | Pri | Faza | Status |
|---|---|---|---|---|---|
| REQ-STS-01 | [W] | UI i zasobnik pokazują: aktualne źródło, stan detekcji i nagrywania, **faktyczny** stan dostarczania i kodowania klatek, gotowość bufora Instant Replay, rzeczywistą długość dostępnego nagrania, problemy z przechwytywaniem, wynik zapisu klipu | MUST | 06/07 | ZAPLANOWANE |
| REQ-STS-02 | [W] | Wykrycie gry nie oznacza poprawnego przechwytywania; gdy skrót zapisu użyto bez dostępnego nagrania — konkretna przyczyna; zapis nie jest potwierdzany, dopóki wynik nie został poprawnie utworzony | MUST | 06/07 | ZAPLANOWANE |
| REQ-TRY-01 | [W] | Niezależne, opcjonalne ustawienia: uruchamiaj po zalogowaniu do Windows · uruchamiaj zminimalizowane do zasobnika · automatycznie wykrywaj gry · automatycznie aktywuj Instant Replay dla dozwolonych źródeł · opcjonalnie odświeżaj informacje o instalacjach | MUST | 06/09 | ZAPLANOWANE |
| REQ-TRY-02 | [W] | Autostart nie oznacza zgody na przechwytywanie obrazu, mikrofonu ani audio; wyłączony moduł nagrywania nadal nie uruchamia capture workera, enkodera, audio ani bufora (wiąże się z REQ-MOD-02) | MUST | 06/09 | ZAPLANOWANE |
| REQ-TRY-03 | [W] | Tryb zasobnika nie wymaga aktywnego renderera wgpu, dekoderów ani całej biblioteki miniaturek | MUST | 06/08 | ZAPLANOWANE |

### U.4 Widoki biblioteki — następne zadanie rozbudowy UX biblioteki po priorytetach eksportu (rozszerza REQ-LIB-10)

| ID | Typ | Wymaganie | Pri | Faza | Status |
|---|---|---|---|---|---|
| REQ-LIB-24 | [W] | Widok wszystkich nagrań ze wszystkich dodanych folderów oraz widok jednego wybranego folderu | MUST | 02-UX (po 05) | ZAPLANOWANE |
| REQ-LIB-25 | [W] | Jednoczesne zaznaczenie dowolnej kombinacji folderów; wyświetlanie podfolderów zgodnie z ustawieniami użytkownika | MUST | 02-UX (po 05) | ZAPLANOWANE |
| REQ-LIB-26 | [K] | Drzewo folderów; widok siatki i listy; własne zapisane widoki; wirtualne kolekcje; zapamiętywanie sortowania, filtrów i ostatniego widoku; opcjonalne liczniki klipów przypisanych do folderów | SHOULD | 02-UX (po 05) | ZAPLANOWANE |
| REQ-LIB-27 | [W]/[K] | Zmiana widoku nie wymaga ponownego skanowania dysków ani generowania wszystkich miniatur (istniejąca baza SQLite i relacja plik–folder); nakładające się foldery nie dublują nagrań; usunięcie widoku wirtualnego nie usuwa plików; brak dodatkowych kopii nagrań na widok | MUST | 02-UX (po 05) | ZAPLANOWANE |

### U.5 Wydajność i stabilność tych funkcji — Phase 08 (rozszerza REQ-PERF)

| ID | Typ | Wymaganie | Pri | Faza | Status |
|---|---|---|---|---|---|
| REQ-PERF-06 | [W] | Testy kosztu: wykrywanie aplikacji w bezczynności; monitorowanie zmian procesów i okien; odświeżanie manifestów launcherów; czas wykrycia i rozpoczęcia rzeczywistego przechwytywania; CPU/RAM/GPU/IO; przełączanie źródła; wpływ na FPS gry i 1% low; wstrzymywanie kosztownych skanów podczas rozgrywki; przełączanie widoków biblioteki przy 1000–50 000 nagrań; długotrwała stabilność bezczynności i Instant Replay. **Nie zakładamy zerowego kosztu bez pomiarów** | MUST | 08 | ZAPLANOWANE |

### U.6 Eksport i proces lokalny (Task 015)

| ID | Typ | Wymaganie | Pri | Faza | Status |
|---|---|---|---|---|---|
| REQ-OPS-01 | [W] | Przed kosztownymi operacjami (kompilacje, pełne bramki, pomiary) sprawdzana jest dostępna pamięć/commit/dysk wg kryteriów zarejestrowanych z góry; kosztowne operacje wykonywane sekwencyjnie; własne operacje zatrzymywane kontrolowanie przy presji pamięci (tylko własny proces po PID + czasie utworzenia); brak zamykania gier i procesów użytkownika, brak zmian pagefile i globalnej konfiguracji; brak automatycznych powtórzeń | MUST | 05-A | **WYKONANE (RES-01: `scripts/resource-guard.ps1`, 12/12 PASS)** |

## V. Task 016 (2026-12-05): status wymagań eksportu i kontrola unikalności identyfikatorów

* REQ-EXP-02/03/04/05/07 — zrealizowane lokalnie dla MP4/MKV × H.264/HEVC + AAC (PHASE_05_B §12); AV1/WebM/Opus, Main10/HDR — niezweryfikowane (nie twierdzimy wsparcia). Wymagania §U (Game Discovery, źródła, profile, widoki) **bez zmian i nierozpoczęte**.
* Kontrola unikalności: identyfikatory REQ-LIB-24…27 występują jednokrotnie (sprawdzono `grep` po całym pliku; brak duplikatów).

## W. Źródła przechwytywania i skróty klawiszowe (wymagania właściciela, 2026-12-11)

Obowiązkowe wymagania przekazane przez właściciela przez koordynatora (checkpoint Documentation Consolidation, D-233, D-234). **Nie są opcjonalne** — pominięcie wymaga zgody właściciela. Uzupełniają (nie powielają) REQ-CAP-01/02/05/07, REQ-SRC-01…03, REQ-PRF-*, REQ-SWT-*, REQ-STS-* i REQ-REP-01. Zapis jest specyfikacją i planem — **nie** autoryzacją przechwytywania nowych źródeł ani wyboru konkretnej technologii (decyzje technologiczne w ADR odpowiednich kroków [ROADMAP](ROADMAP.md#phase-06--recording-engine)). Stan rzeczywisty każdej funkcji: tabela W.0.

### W.0 Stan rzeczywisty na 2026-12-11 (zweryfikowany w kodzie)

Migawka z datą, wykonana na potrzeby specyfikacji (polecenie koordynatora); **nie jest aktualizowana** — bieżący stan komponentów: [PROJECT_STATE](PROJECT_STATE.md#stan-komponentów-kod-w-crates-eksperymenty-w-poc).

| Funkcja | Stan | Dowody i pliki |
|---|---|---|
| Automatyczne wykrywanie gier | **częściowo**: silnik klasyfikacji, tożsamość procesu, tracker sesji i wybór źródła (`Selection`) bez integracji z UI i nagrywaniem; rzeczywisty test gry NOT RUN (D-149) | `crates/game-discovery/src/tracker.rs`, [raport Task 025](phases/GAME_DISCOVERY.md), ADR 0057, L-184…L-188 |
| Przechwytywanie konkretnego okna | **częściowo**: WGC `CreateForWindow` wyłącznie okna własnego procesu testowego (tożsamość PID + czas utworzenia + HWND + klasa + nonce; minimalizacja lub ukrycie okna = utrata źródła; po ograniczonym czasie oczekiwania na powrót tego samego źródła sesja kończy się bez wyboru innego okna); brak listy okien i wyboru przez użytkownika; deweloperskie CLI nagrywa ręcznie wyłącznie własne okno testowe | `crates/capture-win/src/identity.rs`, `crates/capture-win/src/wgc.rs`, `crates/recording-core/src/session.rs`, [Task 027](phases/WINDOW_CAPTURE_INTEGRATION.md), [Task 028](phases/CAPTURE_FINAL_FIXES_R4.md) (L-205, L-221) |
| Lista okien | **częściowo, do innego celu**: `game-discovery` wylicza widoczne okna najwyższego poziomu do klasyfikacji gier (bez interfejsu wyboru, bez ikon) | `crates/game-discovery/src/win.rs` |
| Przechwytywanie całego monitora | **tylko PoC** (P01-A: DXGI Desktop Duplication jednego monitora, jednorazowo za zgodą — scenariusz A12, Task 003; P01-AR go nie powtarzał; WGC w PoC wyłącznie dla własnego okna testowego, `CreateForMonitor` nie występuje); w produkcie **zabronione testem** | `poc/capture-poc/src/dxgi_dup.rs`, `crates/capture-win/tests/source_rule.rs` (`no_route_to_a_monitor_the_desktop_or_another_capture_technique_exists`) |
| Ręczne nagrywanie / Instant Replay dla okna i monitora | **nie istnieje** w produkcie (Phase 07 NOT STARTED); fundamenty: rejestr segmentów z przypinaniem w `recording-core` (model przyszłego bufora), ręczny start/stop w CLI deweloperskim dla własnego okna testowego | `crates/recording-core/src/lib.rs`, [ROADMAP](ROADMAP.md) |
| Konfigurowalne skróty klawiszowe | **dotychczas nieuwzględnione** w kodzie; wymaganie tylko jako „globalny skrót zapisu” (REQ-REP-01) | brak kodu (`RegisterHotKey` nie występuje w `crates/` ani `poc/`) |

### W.1 Trzy tryby źródła obrazu i wspólny model (rozszerza REQ-CAP-01, REQ-SRC-01)

| ID | Typ | Wymaganie | Pri | Faza | Status |
|---|---|---|---|---|---|
| REQ-SRC-04 | [W] | Trzy **równorzędne** tryby przechwytywania obrazu: (1) automatyczne wykrywanie i przechwytywanie gier, (2) ręczne przechwytywanie konkretnego wybranego okna, (3) przechwytywanie całego wybranego ekranu. Użytkownik nie jest ograniczony do aplikacji sklasyfikowanych jako gry. Wszystkie trzy korzystają z **jednego** wspólnego modelu źródła i jednego silnika nagrywania (bez trzech niezależnych, powielających się silników); szczegóły techniczne — ADR kroku 06-F | MUST | 06-F (model), 06-G/06-H/06-J (tryby) | CZĘŚCIOWO (Task 033, D-239: wspólny model i jeden silnik; backend tylko dla okna testowego; monitor i gra — kontrakty bez backendu) |
| REQ-SRC-07 | [W] | Utrata wybranego źródła (okno zamknięte lub odtworzone przez aplikację, monitor odłączony) **nie** przełącza nagrywania automatycznie na inne okno — nawet o identycznym tytule — ani na inny monitor; przechwytywanie całego ekranu **nie** jest awaryjnym zastępstwem utraconego okna. Stan utraty jest jawny (REQ-STS-01), a ponowne podjęcie wymaga świadomej decyzji użytkownika albo powrotu **tego samego** źródła o zweryfikowanej tożsamości (dla okna — w ograniczonym czasie, bo okno odtworzone przez aplikację jest nowym źródłem; dla monitora — dopiero po zdefiniowaniu tożsamości monitora w ADR 06-H, do tego czasu bez automatycznego wznowienia). Dotyczy trybów ręcznych (okno, monitor); tryb automatyczny gier — REQ-SWT-01…03 i reguły profilu | MUST | 06-F | CZĘŚCIOWO (Task 033: utrata, odtworzenie okna i nowy proces o tym samym tytule sprawdzone na własnych oknach testowych; monitor — 06-H) |
| REQ-SRC-10 | [W] | Wybór źródła obrazu (gra, okno, monitor) **nie** oznacza zgody na przechwytywanie mikrofonu, całego dźwięku systemu ani innych źródeł audio; źródła audio wybiera się i autoryzuje osobno | MUST | 06-F | CZĘŚCIOWO (Task 033: `Grant` obejmuje wyłącznie obraz; zgody audio pozostają osobne — ADR 0063) |
| REQ-SRC-11 | [W] | Ręczne nagrywanie (rozpoczęcie i zakończenie) oraz Instant Replay działają dla **każdego** z trzech trybów; interfejs jednoznacznie pokazuje, co jest aktualnie przechwytywane; w trybach ręcznych (okno, monitor) zmiana źródła wyłącznie świadomą akcją użytkownika i nigdy jako niejawne nagrywanie innego okna lub monitora; w trybie automatycznym gier wybór i zmiana źródła wg REQ-SWT-01…03 i reguł profilu (włączonych przez użytkownika), nigdy na pulpit ani monitor. Bezszwowe przełączanie źródła w trakcie sesji **nie** jest wymagane, dopóki architektura nie zapewnia bezpiecznej obsługi (dopuszczalne: zakończenie sesji i nowa sesja) | MUST | 06-F / 07 | CZĘŚCIOWO (Task 033: stan „co jest nagrywane” — `SourceSlot`; ręczny start/stop i Instant Replay — UI/06-I/Phase 07) |

### W.2 Ręczny wybór okna (rozszerza REQ-SRC-01 tryb 2, REQ-SWT-01)

| ID | Typ | Wymaganie | Pri | Faza | Status |
|---|---|---|---|---|---|
| REQ-SRC-05 | [W] | Wybór dowolnego okna obsługiwanej aplikacji bez klasyfikacji jako gra, bez wskazywania pliku EXE i bez dodawania do bazy gier. Interfejs: lista dostępnych okien; tytuł okna; nazwa aplikacji; ikona, jeśli dostępna; odświeżanie listy; czytelne rozróżnienie kilku okien tej samej aplikacji; wskazanie aktualnie wybranego źródła; informacja o niedostępności lub braku obsługi okna. Opcjonalny podgląd **wyłącznie wybranego** okna (SHOULD) — podgląd jest przechwytywaniem tego okna: te same zasady tożsamości i autoryzacji, bez zapisu na dysk. Czarna lista ma pierwszeństwo przed wyborem ręcznym (REQ-PRF-02) | MUST | 06-G | CZĘŚCIOWO (Task 034, D-243: lista z ikoną, tytułem, aplikacją i rozróżnieniem, odświeżanie, wybór, start/stop i wskazanie nagrywanego okna w `mf-library`; zweryfikowane wyłącznie na własnych oknach testowych w trybie `own:`; tryb `session` na rzeczywistych aplikacjach NOT RUN — L-254) |
| REQ-SRC-06 | [W] | Zachowanie i scenariusze testowe cyklu życia okna: zmiana rozmiaru; minimalizacja i przywrócenie; zasłonięcie; przeniesienie na inny monitor; zmiana DPI; zamknięcie; ponowne utworzenie okna przez aplikację (nowe okno = nowe źródło, REQ-SRC-07); zmiana trybu pełnoekranowego; kilka okien jednego procesu; okna chronione lub nieobsługiwane (jawny komunikat, bez obchodzenia ochrony — REQ-CAP-08). Dla **każdego** scenariusza ADR kroku 06-G ustala przed implementacją oczekiwany wynik jako kryterium weryfikacji (np. dla minimalizacji: wstrzymanie obrazu z zachowaniem sesji albo utrata źródła po ograniczonym czasie — wybór jawny; obecny kod traktuje minimalizację jako utratę źródła); niezmienne minimum dla wszystkich scenariuszy: brak przełączenia na inne źródło, brak awarii i uszkodzenia nagrania, stan widoczny w interfejsie i logu. Zgodności z „wszystkimi aplikacjami Windows” nie deklaruje się na podstawie testów kontrolowanych okien | MUST | 06-G | CZĘŚCIOWO (Task 034: zasłonięcie, zmiana rozmiaru, krótka i długa minimalizacja, przywrócenie, zamknięcie, odtworzenie okna i nieaktualny wybór na własnych oknach testowych; inny monitor i zmiana DPI NOT RUN — L-254) |
| REQ-SRC-12 | [W] | Przygotowanie listy okien **nie** uruchamia przechwytywania obrazu żadnego okna (ani niejawnych miniatur wszystkich okien); dane listy (tytuły, nazwy procesów) nie są zapisywane w logach domyślnych ani poza bieżącym widokiem | MUST | 06-G | CZĘŚCIOWO (Task 034: lista bez przechwytywania i miniatur — reguła statyczna; w trybie testowym nic poza zakresem nie jest czytane — test jednostkowy; dziennik zdarzeń i wyjście workera bez tytułów — pomiar; tryb `session` nie uruchomiony — L-254) |

### W.3 Przechwytywanie całego wybranego ekranu (rozszerza REQ-SRC-01 tryb 5, REQ-PRF-03/04)

| ID | Typ | Wymaganie | Pri | Faza | Status |
|---|---|---|---|---|---|
| REQ-SRC-08 | [W] | Świadomy wybór przechwytywania całego ekranu niezależnie od uruchomionych gier; w konfiguracji wielomonitorowej wybór **konkretnego** monitora; lista monitorów z czytelną identyfikacją (np. nazwa, rozdzielczość, oznaczenie monitora głównego). Rozróżnienie przechwytywania okna i monitora jest zachowane w modelu i interfejsie. Jednoczesne przechwytywanie wszystkich monitorów (kompozytor wieloźródłowy) — **poza zakresem**, ewentualnie osobna funkcja | MUST | 06-H | ZAPLANOWANE |
| REQ-SRC-09 | [W] | Zachowanie i scenariusze: różne rozdzielczości i częstotliwości odświeżania; różne DPI; zmiana rozdzielczości; podłączenie i odłączenie monitora; utrata dostępności źródła (bez automatycznego przełączenia na inny ekran — REQ-SRC-07); blokada sesji (REQ-PRF-04); wymagania wydajności (REQ-CAP-06, REQ-PERF-06) i prywatności (REQ-PRF-03: monitor może zawierać okna innych aplikacji). Oczekiwany wynik każdego scenariusza — jak w REQ-SRC-06 (ADR kroku 06-H przed implementacją; to samo niezmienne minimum) | MUST | 06-H | ZAPLANOWANE |

### W.4 Konfigurowalne skróty klawiszowe (rozszerza REQ-REP-01, REQ-SWT-02)

| ID | Typ | Wymaganie | Pri | Faza | Status |
|---|---|---|---|---|---|
| REQ-HKY-01 | [W] | Pełna kontrola użytkownika: zmiana kombinacji każdego skrótu; indywidualne wyłączenie każdego skrótu; **główny przełącznik** wyłączający wszystkie konfigurowalne skróty; ponowne włączenie bez utraty poprzednich przypisań; zapis konfiguracji między uruchomieniami; przywrócenie ustawień domyślnych. Konkretne domyślne kombinacje — **niezatwierdzone** | MUST | 06-I | CZĘŚCIOWO (Task 035, D-247: dla jedynej istniejącej akcji Start/Stop — zmiana kombinacji, indywidualny przełącznik, główny przełącznik, ponowne włączenie bez utraty przypisań, trwały zapis, przywrócenie domyślnych; domyślne kombinacje wg polecenia koordynatora; pozostałe akcje dopiero z ich funkcjami) |
| REQ-HKY-02 | [W] | Akcje (co najmniej, gdy dana funkcja istnieje): rozpoczęcie i zakończenie nagrywania; zapis Instant Replay; włączenie i wyłączenie Instant Replay; wyciszenie i przywrócenie mikrofonu; inne akcje uzasadnione rzeczywistymi funkcjami produktu. Akcja (np. wstrzymanie nagrania) powstaje dopiero po zdefiniowaniu prawidłowego kontraktu funkcji, nie dlatego, że można jej przypisać skrót. Skrót startu nagrywania lub zapisu Instant Replay bez wybranego lub przy niedostępnym źródle **nie** wybiera źródła domyślnego (np. monitora) — pokazuje konkretną przyczynę (REQ-STS-02) | MUST | 06-I / 07 | CZĘŚCIOWO (Task 035: Start/Stop nagrywania wybranego okna przez wspólny kontrakt akcji przycisków; bez wybranego okna odmowa z przyczyną i otwarcie pickera — `HKY-35-F-NOSEL`; Instant Replay i mikrofon tylko jako identyfikatory w modelu, nigdy rejestrowane) |
| REQ-HKY-03 | [W] | Skróty globalne działają także, gdy MomentForge jest w tle, a fokus ma gra lub inna aplikacja | MUST | 06-I | CZĘŚCIOWO (Task 035: rejestracja systemowa i ścieżka obsługi `WM_HOTKEY` przy zminimalizowanym oknie `mf-library` — `HKY-35-F-REC`; fizyczne naciśnięcie przy fokusie innej aplikacji lub gry NOT RUN — L-259) |
| REQ-HKY-04 | [W] | Konflikty: wykrywanie kolizji wewnątrz konfiguracji (także z istniejącymi skrótami wewnątrz aplikacji, np. Ctrl+Z/Y w edytorze); wykrywanie kombinacji niedostępnych z powodu rezerwacji systemowej lub przez inne aplikacje; czytelny komunikat o nieudanej rejestracji; **brak** niejawnego zastępowania istniejących skrótów | MUST | 06-I | CZĘŚCIOWO (Task 035: konflikty wewnątrz konfiguracji, ze skrótami lokalnymi i rezerwacjami znanymi modelowi; zajętość przez inny proces — kod 1409 bez zastępowania, `HKY-35-R-CONFLICT`, `HKY-35-F-STARTUP`; heurystyka układu polskiego — L-258) |
| REQ-HKY-05 | [W]/[K] | Jedno naciśnięcie = jedno wyzwolenie akcji (ochrona przed powtórzeniami przy przytrzymaniu klawisza); prawidłowe wyrejestrowanie skrótów po wyłączeniu funkcji, wyłączeniu głównym przełącznikiem i zakończeniu aplikacji | MUST | 06-I | CZĘŚCIOWO (Task 035: `MOD_NOREPEAT` + odstęp 500 ms i stany przejściowe — `HKY-35-F-REC`; zwolnienie po wyłączeniu akcji, głównym przełącznikiem, zmianie przypisania, zamknięciu i końcu procesu — `HKY-35-R-*`, `HKY-35-F-MASTER-OFF/DISABLE/EXIT`; fizyczne przytrzymanie klawisza NOT RUN — L-259) |
| REQ-HKY-06 | [W] | Główny przełącznik rzeczywiście dezaktywuje rejestrację skrótów (nie tylko ukrywa ustawienia); wyłączenie wszystkich skrótów **nie** uniemożliwia sterowania nagrywaniem z interfejsu | MUST | 06-I | CZĘŚCIOWO (Task 035: główny przełącznik zwalnia rejestracje i kończy wątek rejestratora — `HKY-35-F-MASTER-OFF`; przyciski UI działają przy wyłączonych skrótach, przełączanie w trakcie nagrania go nie przerywa — `HKY-35-F-UI`, `HKY-35-F-MASTER-DURING-REC`; spełnione dla istniejącej akcji) |
| REQ-HKY-07 | [W]/[K] | Prywatność: żadnych mechanizmów rejestrujących treść wpisywanych znaków ani przechwytujących klawiaturę szerzej, niż wymaga obsługa przypisanych kombinacji. Wymagany standardowy mechanizm rejestracji skrótów globalnych systemu Windows (rejestracja konkretnej kombinacji, bez odczytu innych klawiszy), po weryfikacji jego ograniczeń w dokumentacji pierwotnej (D-013); globalny hak niskopoziomowy klawiatury (widzi każde naciśnięcie) **wyłącznie** jako wyjątek uzasadniony w osobnym ADR z zabezpieczeniami i testem, że nie zapisuje ani nie przekazuje naciśnięć | MUST | 06-I | CZĘŚCIOWO (Task 035: wyłącznie `RegisterHotKey` konkretnych kombinacji, bez haka i odczytu innych klawiszy — test reguły statycznej; edycja tylko we własnym, widocznym polu bez historii klawiszy; dziennik bez klawiszy i tytułów — `HKY-35-F-PRIVACY`, `HKY-35-F-EDIT`; spełnione dla istniejącej akcji) |
| REQ-HKY-08 | [W] | Zgodności ze wszystkimi grami i trybami pełnoekranowymi nie deklaruje się bez testów; wynik testów zgodności jest jawny (lista sprawdzonych scenariuszy) | MUST | 06-I / 08 | CZĘŚCIOWO (Task 035: lista sprawdzonych i niesprawdzonych scenariuszy w [raporcie fazy](phases/GLOBAL_HOTKEYS.md); zgodność z grami nie jest deklarowana — L-259) |

## X. Język interfejsu i lokalizacja (wymaganie właściciela, 2026-12-12)

Obowiązkowe wymaganie produktowe właściciela, przekazane przez koordynatora (Task 035 — akceptacja końcowa, §4; D-250). Zapis jest specyfikacją i planem — **nie** autoryzacją implementacji (w sesji 2026-12-12 wyłącznie analiza stanu, wymagania i ROADMAP; bez mechanizmu, zależności i tłumaczeń). Uzupełnia REQ-NFR-06 i REQ-HKY-01…08 (walidacja skrótów — L-258); nie powiela innych wymagań.

### X.0 Stan rzeczywisty na 2026-12-12 (zweryfikowany w kodzie i dokumentacji)

Migawka z datą (nie jest aktualizowana; bieżący stan: [PROJECT_STATE](PROJECT_STATE.md#stan-komponentów-kod-w-crates-eksperymenty-w-poc)). Wynik analizy: lokalizacja **nie była dotąd uwzględniona** (ani zaimplementowana, ani przygotowana, ani zaplanowana).

| Obszar | Stan | Dowody |
|---|---|---|
| Mechanizm lokalizacji | **brak**: żadnego kodu, zasobów tłumaczeń, pakietu ani decyzji o języku interfejsu; jedyna decyzja językowa dotyczy dokumentacji i kodu (D-001: dokumentacja po polsku, kod po angielsku) | `crates/*/Cargo.toml`, `Cargo.lock`, [DECISIONS](DECISIONS.md), `docs/adr/` |
| Teksty interfejsu | **wyłącznie polskie, wpisane w kodzie** `library-app` (np. `editor_ui.rs`, `export_ui.rs`: „Texts shown to the user are Polish”; `app.rs`: polskie nazwy kluczy sortowania nad neutralnymi etykietami crate'u `library`); powody odmów i błędy jako polskie zdania (`recorder_ui.rs`, `hotkeys.rs`) | `crates/library-app/src/` |
| Wymagania, ROADMAP, ADR | **brak** wymagania, kroku i ADR o języku interfejsu | REQUIREMENTS, ROADMAP, ADR przed 2026-12-12 |
| Testy | skrypty UI wyszukują kontrolki po polskich nazwach dostępności (L-262) | `scripts/measure-task034-picker.ps1`, `scripts/measure-task035-hotkeys.ps1` |
| Elementy już neutralne językowo | identyfikatory stanów i zdarzeń w dziennikach (`started`, `refused`, `ignored-burst`, kody Win32), identyfikatory akcji skrótów (`toggle-recording`), etykiety crate'ów poza UI | `recorder_ui.rs`, `hotkeys.rs`, `crates/library` |

### X.1 Wymagania

| ID | Typ | Wymaganie | Pri | Faza | Status |
|---|---|---|---|---|---|
| REQ-LANG-01 | [W] | **Pełna obsługa języka polskiego i angielskiego** w jednej aplikacji, z możliwością dodania kolejnych języków bez przebudowy logiki aplikacji; bez osobnych wersji aplikacji dla języków; **angielski** jest językiem bazowym i zapasowym dla brakujących tłumaczeń | MUST | LOC-1 (fundament), LOC-2 (komplet) | CZĘŚCIOWO (Task 037, D-260: mechanizm, polski i angielski w zakresie LOC-1; rejestr rozszerzalny; komplet — LOC-2) |
| REQ-LANG-02 | [W] | **Automatyczny wybór języka** na podstawie **języka interfejsu użytkownika Windows** — nie regionu, lokalizacji geograficznej, formatu daty ani układu klawiatury: polski język interfejsu (każdy wariant) → polski; każda odmiana angielskiego → angielski; każdy inny język → angielski; brak możliwości wykrycia → angielski. Wykrywanie lokalne, bez połączenia z Internetem; MomentForge nie zmienia ustawień językowych Windows. Metoda (API) — do wyboru w LOC-1 po lekturze dokumentacji pierwotnej (D-013) | MUST | LOC-1 | CZĘŚCIOWO (Task 037, D-261: reguła i odczyt zaimplementowane, pomiar z odczytem wstrzykniętym; system z innym językiem Windows NOT RUN — L-272) |
| REQ-LANG-03 | [W] | **Ręczny wybór języka** w ustawieniach: „Automatyczny / System default”, „Polski”, „English”; wybór ręczny ma pierwszeństwo przed językiem systemu i jest zapamiętywany między uruchomieniami; powrót do trybu automatycznego ponownie używa języka interfejsu systemu; brakujące lub uszkodzone ustawienie → tryb automatyczny bez przerwania startu. **Preferowane (SHOULD):** zmiana języka bez restartu MomentForge i bez przerywania nagrywania ani edycji materiału | MUST (zmiana bez restartu: SHOULD) | LOC-1 | CZĘŚCIOWO (Task 037: Automatyczny / Polski / English, trwałość, zmiana bez restartu w trakcie nagrywania — zmierzone; `loc-g3`; zakres LOC-1 przyjęty przez koordynatora, D-266; pozostałe ekrany — LOC-2) |
| REQ-LANG-04 | [W] | **Zakres tłumaczeń:** wszystkie elementy interfejsu widoczne dla użytkownika — menu, przyciski i ustawienia; biblioteka nagrań; odtwarzacz i edytor; konfiguracja skrótów; wybór okien i monitorów; konfiguracja nagrywania i audio; Instant Replay; statusy, powiadomienia i komunikaty błędów; opisy funkcji i podpowiedzi; kreator pierwszego uruchomienia (jeśli powstanie); nazwy dostępności kontrolek. **Bez tłumaczenia:** nazwy gier, aplikacji, plików, urządzeń i tytuły okien użytkownika. Diagnostyczne identyfikatory błędów i decyzje wewnętrzne pozostają stabilne i niezależne od języka. Walidacja kombinacji skrótów zależy od rzeczywistego układu klawiatury, nie od języka interfejsu (L-258) | MUST | LOC-1 (istniejące ekrany), kolejne kroki (nowe ekrany), LOC-2 (przegląd) | CZĘŚCIOWO (Task 037: nawigacja, język, nagrywanie, Window Picker, monitory, skróty; reszta — inwentarz LOC-2, L-272) |
| REQ-LANG-05 | [W]/[K] | **Architektura rozszerzalna:** jeden wspólny interfejs korzystający z oddzielnych zasobów tłumaczeń (teksty dla użytkownika nie są wpisywane w logikę); Unicode i polskie znaki; parametry w komunikatach (kolejność argumentów zależna od języka); odmiana liczebników i liczba mnoga według reguł języka (polski: kilka form, np. 1 plik, 2 pliki, 5 plików); interfejs znoszący różną długość tekstów bez utraty kluczowych informacji; dostępność (nazwy i opisy dla czytników ekranu w języku interfejsu); **stabilne identyfikatory** kontrolek, akcji, stanów i błędów niezależne od tłumaczeń (dzienniki, kody błędów i automatyzacja testów nie opierają się na przetłumaczonych tekstach — L-262). Dodanie języka = dodanie zasobów, bez zmian logiki. Konkretna biblioteka lokalizacyjna i format zasobów — **niezatwierdzone**: wybór po analizie dokumentacji pierwotnej (D-013), licencji i kosztu, w ADR kroku LOC-1 | MUST | LOC-1 | CZĘŚCIOWO (Task 037: zasoby oddzielne, parametry, liczba mnoga, Unicode, identyfikatory mf.* w zakresie LOC-1; obszary LOC-2 — L-262) |
| REQ-LANG-06 | [K] | **Weryfikacja** — preferowane testy automatyczne ze **wstrzykiwanym** językiem systemu (bez zmiany konfiguracji Windows właściciela): automatyczny wybór polskiego; różne odmiany angielskiego (np. en-US, en-GB, en-AU); inne języki systemu → angielski; brak lub błąd wykrycia → angielski; ręczne nadpisanie i powrót do trybu automatycznego; trwałość ustawienia (także plik brakujący lub uszkodzony); brakujące i uszkodzone tłumaczenia (zapas angielski, bez awarii); kompletność obu wersji językowych (zgodność kluczy i parametrów jako kontrola automatyczna); polskie znaki i dłuższe teksty (układ bez obcięć); zachowanie funkcjonalności po zmianie języka (nagrywanie i edycja nieprzerwane) | MUST | LOC-1, LOC-2 | CZĘŚCIOWO (Task 037: testy deterministyczne, pomiar UI w obu językach, mutanty 8/8; LOC-2 do weryfikacji) |

## Y. Podgląd okien (PRV) — wymaganie właściciela (2026-12-15/16; D-304; Task 044)

Podgląd wybranego okna w selektorze źródła (jak w OBS). **Wybór lub podgląd nie rozpoczyna Instant Replay ani nagrywania.** Testy wyłącznie na własnych, kontrolowanych oknach; podgląd prywatnych okien użytkownika i rzeczywistego monitora nie jest autoryzowany.

| ID | Wymaganie | Pri | Faza |
|---|---|---|---|
| REQ-PRV-01 | **[STATUS po Task 044 (D-306): stan API zweryfikowany; wygląd, koszt, zmiana skali systemu — NOT RUN; L-310]** **Podgląd wybranego okna w Window Picker:** rzeczywista, aktualna zawartość; pozwala rozróżnić kilka okien tego samego programu; maksymalnie jedna aktywna miniatura; zachowanie proporcji i poprawne skalowanie; zwolnienie zasobów po zamknięciu panelu; brak zapisu podglądu na dysku, w logach i dowodach; brak przechwytywania audio; brak wpływu na wybór źródła nagrania i brak automatycznego wyboru innego okna; czytelny stan „podgląd niedostępny” (zamknięte, zminimalizowane, nieaktualny uchwyt, chroniona zawartość, zmiana rozmiaru) | MUST | Task 044 |",
| REQ-PRV-02 | Preferowane natywne mechanizmy DWM (miniatury) lub istniejący strumień przechwytywania, **zweryfikowane wg dokumentacji pierwotnej (D-013)**; nie zakładać, że okna chronione/zminimalizowane są podglądalne; **brak niejawnego fallbacku do przechwytywania całego pulpitu**; brak osobnej sesji WGC dla każdego okna listy | MUST | Task 044 |",
| REQ-PRV-03 | **[NIE wdrożony w Task 044: koszt niezmierzony; L-311]** **Opcjonalny podgląd po najechaniu kursorem:** wstępnie 400 ms opóźnienia aktywacji, ≈ 320 × 180, ograniczona częstotliwość aktualizacji, maksymalnie 1 dodatkowa miniatura, kończenie po opuszczeniu pozycji, możliwość wyłączenia, bez przechwytywania wszystkich okien listy w tle i bez nieakceptowalnego pogorszenia aktywnego Instant Replay; wdrożenie tylko po potwierdzeniu kosztu i bezpieczeństwa | SHOULD | Task 044 |",
| REQ-PRV-04 | **[STATUS po Task 045 (D-307): tożsamość PID + czas utworzenia + ślad faktów wdrożona i przetestowana (mutanty 5/5); bez gwarancji bezwarunkowej, L-252/L-314]** PL/EN, stabilne identyfikatory kontrolek i dostępność dla panelu podglądu i miniatur; respektowanie ograniczeń prywatności i tożsamości źródła (HWND, PID, czas utworzenia procesu) | MUST | Task 044 |
