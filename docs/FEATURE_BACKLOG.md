# FEATURE_BACKLOG — pomysły i wymagania właściciela, propozycje koordynatora, funkcje do decyzji

Źródło prawdy dla **uzasadnień, priorytetów, zależności i stanu realizacji** wymagań produktowych dodanych w Task 007 (2026-12-01). Treść wymagań (jedno zdanie na ID): [REQUIREMENTS.md](REQUIREMENTS.md) sekcje K–T. Wizja: [PROJECT_VISION.md](PROJECT_VISION.md) §7. Roadmapa: [ROADMAP.md](ROADMAP.md). **Zapis w backlogu nie jest zleceniem implementacji** — żadna z poniższych funkcji nie została zaimplementowana tylko dlatego, że jest tu wpisana; każda faza startuje na osobne zadanie.

## 1. Klasy wpisów (kolumna „Źródło”)

| Znacznik | Znaczenie | Moc |
|---|---|---|
| **[W]** | **Wymaganie wynikające bezpośrednio z wypowiedzi właściciela** (Task 007 oraz wcześniejsze rozmowy) | zobowiązanie produktowe; zmiana tylko przez właściciela |
| **[K]** | **Propozycja koordynatora** (dopełnienie wymagań właściciela) | do akceptacji; można zmienić po PoC |
| **[D]** | **Funkcja/wybór wymagający przyszłej decyzji** | nie rozstrzygnięte |
| **[E]** | **Eksperymentalne rozwiązanie techniczne** (kandydat, badany w PoC) | nie jest decyzją architektury |
| **[Z]** | **Ostatecznie zatwierdzona decyzja** (numer w [DECISIONS.md](DECISIONS.md)) | wiążąca |

Cele liczbowe oznaczone **„cel badawczy”** są **propozycjami do weryfikacji pomiarem**. **Nie deklarujemy ich osiągnięcia** na podstawie syntetycznych PoC (Phase 01).

Stan realizacji: `ZAPISANE` (wymaganie utrwalone, brak implementacji) · `PoC` (badane w PoC Phase 01) · `ZAIMPLEMENTOWANE` (kod produkcyjny, bramki) — dziś **żadne** wymaganie z tego backlogu nie jest ZAIMPLEMENTOWANE.

## 2. Priorytety produktowe (kolejność decyzji właściciela, D-036)

MomentForge jest przede wszystkim: (1) wydajnym menedżerem lokalnych klipów i nagrań, (2) szybkim odtwarzaczem, (3) lekkim edytorem wycinania momentów, (4) elastycznym systemem eksportu; **(5) nagrywanie gier i Instant Replay są istotnym, ale opcjonalnym modułem** (REQ-MOD-01…04). Aplikacja ma być użyteczna dla osoby, która nigdy nie użyje nagrywania MomentForge; właściciel ma dużą kolekcję klipów SteelSeries GG i chce je przeglądać, porządkować, skracać i eksportować. Konsekwencja dla planu PoC (potwierdzona przez właściciela 2026-12-01): P01-G (odtwarzanie i mikser) i P01-H (UI/biblioteka) wyprzedzają P01-B/C/E; nie są usuwane.

## 3. Moduł nagrywania opcjonalny

| ID | Opis | Uzasadnienie | Pri | Zależności | Faza | Źródło | Stan |
|---|---|---|---|---|---|---|---|
| REQ-MOD-01 | Klipowanie i nagrywanie można całkowicie wyłączyć; biblioteka, odtwarzacz, edytor i eksport działają niezależnie | wartość produktu bez nagrywania; zgodne z REQ-LIB-09, REQ-PLY-06 | MUST | podział na crate'y/procesy ([ARCHITECTURE §11](ARCHITECTURE.md#11-moduł-nagrywania-opcjonalny-i-zasoby-na-żądanie)) | 02 → 06 | [W] | ZAPISANE |
| REQ-MOD-02 | Wyłączony moduł nie uruchamia capture workera, sesji przechwytywania, mikrofonu, loopbacku, enkodera ani bufora Instant Replay | wyłączenie ≠ ukrycie przycisków | MUST | MOD-01; Phase 06 | 06 | [W] | ZAPISANE |
| REQ-MOD-03 | Zasoby nagrywania przydzielane na żądanie; wyłączenie je zwalnia (mierzone: procesy, uchwyty, VRAM) | prywatność i oszczędność zasobów | MUST | PERF-01 | 06/08 | [W] | ZAPISANE |
| REQ-MOD-04 | Tryb „tylko biblioteka i edytor” pełnoprawnym sposobem użycia | właściciel może nie używać nagrywania | MUST | Phase 02–05 | 02–05 | [W] | ZAPISANE |

## 4. Biblioteka multimediów

| ID | Opis | Uzasadnienie | Pri | Zależności | Faza | Źródło | Stan |
|---|---|---|---|---|---|---|---|
| REQ-LIB-10 | Wiele folderów z różnych dysków; widok „wszystkie nagrania” oraz widoki poszczególnych folderów | kolekcja rozproszona (GG, OBS, inne) | MUST | LIB-01 | 02 | [W] | ZAPISANE |
| REQ-LIB-11 | Pliki z folderów GG, OBS i innych bez kopiowania, przenoszenia i ponownego kodowania | zachowanie oryginałów | MUST | LIB-03 | 02 | [W] | ZAPISANE |
| REQ-LIB-12 | Bezpieczna obsługa niedostępnych dysków/katalogów (wpis „niedostępny”, bez utraty metadanych) | dyski wymienne/sieciowe | MUST | LIB-02 | 02 | [W] | ZAPISANE |
| REQ-LIB-13 | Brak wielokrotnego indeksowania tego samego pliku przy nakładających się folderach | spójność, koszt skanu | MUST | tożsamość pliku (ścieżka kanoniczna + id woluminu/pliku) | 02 | [W] | ZAPISANE |
| REQ-LIB-14 | Indeksowanie tylko do odczytu; oryginały nietknięte | P8 | MUST | — | 02 | [W] | ZAPISANE |
| REQ-LIB-15 | Wygodne otwieranie pojedynczych plików spoza biblioteki | szybkie podejrzenie pliku | SHOULD | P01-G (odtwarzacz) | 03 | [W] | PoC (P01-G otwiera wskazany plik) |
| REQ-LIB-16 | Magazyn metadanych: **kandydat SQLite** z indeksami, aktualizacją inkrementalną i skanami ograniczonymi zasobowo | duża kolekcja, szybkie filtry | SHOULD | benchmark SCL-07; P01-H | 02 | [E]/[D] | ZAPISANE (decyzja po PoC) |
| REQ-LIB-17 | Sortowanie i filtrowanie po **grze, dacie, rozmiarze pliku** | bezpośrednie żądanie właściciela | MUST | LIB-06 | 02 | [W] | ZAPISANE |
| REQ-LIB-18 | Dodatkowe pola: nazwa, folder źródłowy, długość, rozdzielczość, FPS, kodek, kontener, liczba ścieżek audio | wygoda przy dużej kolekcji | SHOULD | LIB-06 (metadane) | 02 | [K] | ZAPISANE |
| REQ-LIB-19 | Tagi; ulubione; klipy edytowane/nieedytowane | porządkowanie | SHOULD | LIB-07; model edycji (EDL) | 02/04 | [K] | ZAPISANE |
| REQ-LIB-20 | Wyszukiwanie tekstowe; łączenie wielu filtrów; sortowanie rosnące i malejące | wygoda | SHOULD | LIB-16 | 02 | [K] | ZAPISANE |
| REQ-LIB-21 | Ręczne przypisanie gry; zbiorcze przypisywanie tagów i gier | stare pliki bez rozpoznanej gry | SHOULD | NO-LIB-01 | 02 | [K] | ZAPISANE |
| REQ-LIB-22 | Zapamiętywanie filtrów i sortowania | wygoda | MAY | LIB-17 | 02 | [K] | ZAPISANE |
| REQ-LIB-23 | Rozróżnienie **daty utworzenia pliku, daty modyfikacji i rzeczywistej daty nagrania** (jeśli dostępna w metadanych kontenera/nazwie) | kopiowanie plików zmienia daty systemowe | MUST | probe metadanych | 02 | [W]/[K] | ZAPISANE |
| NO-LIB-01 | Nie zakładamy automatycznego rozpoznania gry dla każdego starszego pliku | brak wiarygodnego źródła | — | — | — | [W] | — |

## 5. Skalowalność biblioteki (problem zacinania SteelSeries GG przy dużej liczbie klipów)

| ID | Opis | Uzasadnienie | Pri | Zależności | Faza | Źródło | Stan |
|---|---|---|---|---|---|---|---|
| REQ-SCL-01 | Wirtualizacja listy i siatki klipów | koszt UI nie rośnie z liczbą wpisów | MUST | P01-H; LIB-08 | 01 PoC → 02 | [W] | ZAPISANE (P01-H = PoC) |
| REQ-SCL-02 | Miniaturki na żądanie; brak dekodowania każdego filmu przy wejściu do biblioteki; brak jednoczesnego otwierania wszystkich filmów | wejście do biblioteki musi być tanie | MUST | LIB-04 | 02 | [W] | ZAPISANE |
| REQ-SCL-03 | Ograniczone cache RAM, VRAM i dyskowy (jawne limity i metryki) | P4, NFR-01 | MUST | NFR-01 | 02 | [W] | ZAPISANE |
| REQ-SCL-04 | Asynchroniczne indeksowanie i miniaturki; ograniczona liczba równoległych operacji; anulowanie zadań niepotrzebnych po przewinięciu | płynność przewijania | MUST | NFR-02 | 02 | [W] | ZAPISANE |
| REQ-SCL-05 | Brak blokującego I/O w wątku UI; brak odświeżania całej biblioteki przy zmianie jednego pliku | P5 | MUST | NFR-02 | 02 | [W] | ZAPISANE |
| REQ-SCL-06 | Priorytet rozgrywki i aktywnego odtwarzania nad zadaniami pomocniczymi | nie szkodzić grze ani odtwarzaniu | MUST | planista zadań niskiego priorytetu | 02/06 | [W] | ZAPISANE |
| REQ-SCL-07 | Benchmarki dla **100, 1000, 5000, 10 000 i 50 000 klipów**: czas otwarcia, przewijanie, wyszukiwanie, filtrowanie, czas klatki UI, opóźnienie reakcji, pamięć, zachowanie w długim przeglądaniu | wykrycie regresji i granic | MUST | korpus syntetyczny (TESTING §3) | 01 PoC(P01-H) → 02 → 08 | [K] | ZAPISANE |
| REQ-SCL-08 | **Cel badawczy:** UI 60 FPS przy przewijaniu oraz obsługa 50 000 klipów | punkt odniesienia dla P01-H | SHOULD | SCL-07 | 01–02 | [K] | ZAPISANE — **nieosiągnięte, niezmierzone** |

## 6. Odtwarzacz (rozszerzenia)

| ID | Opis | Uzasadnienie | Pri | Zależności | Faza | Źródło | Stan |
|---|---|---|---|---|---|---|---|
| REQ-PLY-07 | Szybkie otwieranie istniejących lokalnych nagrań (czas do pierwszej klatki mierzony) | główny scenariusz właściciela | MUST | P01-G | 01-G → 03 | [W] | PoC WYKONANE: otwarcie p50 23 ms, do pierwszej klatki p95 47 ms ([raport](phases/PHASE_01_P01_G_PLAYBACK.md)) |
| REQ-PLY-08 | Seek do klatki kluczowej vs dokładny — rozróżniony i mierzony osobno; nieaktualne żądania seek anulowane | płynne przeglądanie | MUST | P01-G | 01-G → 03 | [K] | PoC WYKONANE (dokładny seek p95 114 ms, 0 błędnych klatek) |
| REQ-PLY-09 | Podstawa pod podgląd wielu zaznaczonych fragmentów (pomijanie niezaznaczonych) | EDT-10 | SHOULD | EDT-08 | 03/04 | [K] | ZAPISANE |
| REQ-PLY-10 | Niezależne miksowanie ścieżek z jawną polityką clippingu i headroomu | poprawność dźwięku | MUST | PLY-04 | 01-G → 03 | [K] | PoC WYKONANE (1/2/4/8 ścieżek, clipping liczony) |
| REQ-PLY-11 | Odtwarzanie HEVC: decyzja o rozszerzeniu systemowym albo drugim backendzie (dekoder HEVC nieobecny na tej maszynie, zmierzone) | HEVC jako format przechowywania (STO-02) | MUST | P01-G (wynik), P01-H | po P01-H | [D] | ZAPISANE — decyzja otwarta |
| REQ-PLY-12 | Zamknięcie odtwarzacza i przełączanie plików zwalnia zasoby (w tym `Flush` D3D11); brak trendu wzrostu w 50+ cyklach | znaleziony defekt: 8,5 MiB/cykl bez `Flush` | MUST | P01-G | 03 | [K] | PoC WYKONANE (0,07 MiB/cykl po poprawce); niezamknięte: uchwyty po plikach MKV, L-383 |

## 7. Edytor wielofragmentowy

Edytor nie może ograniczać się do jednego początku i końca. Przykład właściciela: film 5 min; zaznaczone 0:00–1:00 i 4:00–5:00; zapis jako **jeden klip 2-minutowy** albo **dwa niezależne klipy 1-minutowe**. Model danych: **lista dowolnej liczby przedziałów** (nie „dokładnie dwa”).

| ID | Opis | Uzasadnienie | Pri | Zależności | Faza | Źródło | Stan |
|---|---|---|---|---|---|---|---|
| REQ-EDT-08 | Wiele niezależnych przedziałów na osi; liczba przedziałów nieograniczona modelem danych (limity tylko praktyczne, jawne) | najważniejsze nowe wymaganie | MUST | EDT-07 (EDL) | 04 | [W] | ZAPISANE |
| REQ-EDT-09 | Dodawanie/usuwanie przedziałów; edycja początku i końca każdego | podstawowa obsługa | MUST | EDT-08 | 04 | [W] | ZAPISANE |
| REQ-EDT-10 | Podgląd zaznaczonych momentów; pomijanie niezaznaczonych części w podglądzie | szybka weryfikacja wyboru | MUST | PLY-09, P01-G | 04 | [W] | ZAPISANE |
| REQ-EDT-11 | Zapis jako jeden połączony film **albo** osobne filmy dla każdego fragmentu | przykład właściciela | MUST | SAV-01, SAV-04 | 04/05 | [W] | ZAPISANE |
| REQ-EDT-12 | Zachowanie synchronizacji A/V; niezależne operacje na ścieżkach audio | jakość | MUST | AUD-09 | 04 | [W] | ZAPISANE |
| REQ-EDT-13 | Zdefiniowane zachowanie dla: nakładających się zakresów (propozycja: scalanie z informacją), pustych zakresów (odrzucane), anulowania, błędów zapisu (brak plików częściowych) | przewidywalność | MUST | SAF-04 | 04 | [K] | ZAPISANE ([D]: polityka nakładania) |

## 8. Dwa tryby zapisu

**Tryb A — „Wytnij i zapisz”** (szybkie skracanie bez rozbudowanych ustawień) i **Tryb B — „Eksportuj”** (pełna kontrola). To różne przepływy; Tryb A nie przechodzi przez ustawienia eksportu.

| ID | Opis | Uzasadnienie | Pri | Zależności | Faza | Źródło | Stan |
|---|---|---|---|---|---|---|---|
| REQ-SAV-01 | Tryb A: nowy plik w folderze źródłowym; zachowanie kontenera, kodeków, rozdzielczości, FPS i ścieżek audio, jeśli technicznie możliwe; bez zbędnego przekodowania; jeden połączony klip lub wiele osobnych; automatyczna bezkolizyjna nazwa; nowy klip pojawia się w bibliotece; oryginał nigdy nadpisany | szybkie porządkowanie kolekcji | MUST | EXP-01, EXP-08, LIB | 05 | [W] | ZAPISANE |
| REQ-SAV-02 | Preferowanie stream copy tam, gdzie pozwalają granice klatek kluczowych, kontener i parametry strumienia (informacja dla użytkownika o granicach cięcia) | brak utraty jakości, szybkość | MUST | EXP-01 | 05 | [W] | ZAPISANE |
| REQ-SAV-03 | **Smart Rendering** (ponowne kodowanie wyłącznie fragmentów wymagających) — badanie później | dokładność cięcia bez przekodowania całości | MAY | P01-E/Phase 05 | po 05 | [W]→[D] | ZAPISANE — **tylko badanie, bez obietnicy** |
| NO-SAV-01 | Nie obiecujemy cięcia z dokładnością do klatki bez ponownego kodowania | granice GOP | — | — | — | [W] | — |
| REQ-SAV-04 | Tryb B: lokalizacja, nazwa, kontener, kodek, rozdzielczość, FPS, jakość/bitrate, **maks. rozmiar pliku**, zachowywane ścieżki audio, połączenie lub rozdzielenie fragmentów | pełna kontrola | MUST | EXP-02, EXP-03, EXP-04 | 05 | [W] | ZAPISANE |
| REQ-SAV-05 | Presety eksportu dla platform internetowych (wcześniejsze wymaganie właściciela) | udostępnianie klipów | SHOULD | EXP-04, EXP-09 | 05 | [W] | ZAPISANE |
| REQ-SAV-06 | Ścisły limit rozmiaru uwzględnia rzeczywiste dane wideo, **wszystkie** ścieżki audio i narzut kontenera; gotowy plik sprawdzany | wiarygodność limitu | MUST | EXP-06, EXP-07 | 05 | [W] | ZAPISANE |

## 9. Bezpieczeństwo oryginalnych nagrań

| ID | Opis | Uzasadnienie | Pri | Faza | Źródło | Stan |
|---|---|---|---|---|---|---|
| REQ-SAF-01 | Domyślnie edycja niedestrukcyjna (patrz EDT-07); brak nadpisywania istniejących plików | P7, P8 | MUST | 04/05 | [W] | ZAPISANE |
| REQ-SAF-02 | Brak automatycznego usuwania oryginałów | porządkowanie nie może kosztować danych | MUST | 05 | [W] | ZAPISANE |
| REQ-SAF-03 | Nowy film weryfikowany **przed** zaoferowaniem usunięcia oryginału; usunięcie tylko po jawnej zgodzie; preferowany Kosz tam, gdzie dostępny i właściwy | bezpieczeństwo | MUST | 05 | [W] | ZAPISANE |
| REQ-SAF-04 | Bezpieczna obsługa przerwanej operacji i braku miejsca; możliwość anulowania | EXP-08 | MUST | 05 | [W] | ZAPISANE |
| NO-SAF-01 | Brak automatycznego masowego usuwania lub zastępowania plików | NFR-09 | — | — | [W] | — |

## 10. Kompresja i przechowywanie klipów

Cel właściciela: **możliwie małe lokalne nagrania przy wysokiej jakości obrazu**. Wewnętrzny format przechowywania jest niezależny od formatu eksportu.

| ID | Opis | Uzasadnienie | Pri | Zależności | Faza | Źródło | Stan |
|---|---|---|---|---|---|---|---|
| REQ-STO-01 | Wewnętrzny format przechowywania niezależny od formatu eksportu | elastyczność | MUST | — | 06 | [W] | ZAPISANE |
| REQ-STO-02 | Preferowanie efektywnych sprzętowych enkoderów; H.264, HEVC, AV1 zależnie od **rzeczywistych** możliwości sprzętu; brak ograniczenia do jednego producenta GPU | rozmiar i przenośność | MUST | P01-D (część), 06 | 01 → 06 | [W] | PoC (P01-D: NVIDIA i AMD, H.264; HEVC częściowo) |
| REQ-STO-03 | Wybór FPS i rozdzielczości nagrywania; wybór priorytetu jakość/rozmiar/kompatybilność; profile dostosowane do urządzenia | CAP-03 | MUST | STO-09 | 06 | [W] | ZAPISANE |
| REQ-STO-04 | Brak ukrytego przełączenia na kosztowny enkoder programowy (jawny błąd lub jawna zgoda) | zasada „brak cichego fallbacku” | MUST | P01-D ✔ (jawny błąd) | 06 | [W] | PoC (P01-D) |
| REQ-STO-05 | Efektywność kompresji badana przy **porównywalnej jakości**, nie przy identycznym bitrate | P01-D: te same 20 Mb/s dały różną jakość | SHOULD | metryki jakości (PSNR/SSIM/VMAF) | 01 → 06 | [K] | ZAPISANE (częściowe dane P01-D) |
| REQ-STO-06 | Brak niepotrzebnego dopełniania strumienia w nagrywaniu lokalnym; **CBR nie jest preferowanym trybem** lokalnego przechowywania ([D-036](DECISIONS.md)) | P01-D: AMD CBR dopełnia do celu (600 MB na statyku) | MUST | — | 06 | [Z] | ZATWIERDZONE |
| REQ-STO-07 | Limit bitrate oddzielony od ścisłego limitu pliku (limit pliku = eksport, SAV-06) | EXP-06 | MUST | — | 05/06 | [K] | ZAPISANE |
| REQ-STO-08 | Zarządzanie limitem bufora Instant Replay i rezerwą wolnego miejsca | REP-05 | MUST | REP-02 | 07 | [W] | ZAPISANE |
| REQ-STO-09 | Profile: Automatyczny, Oszczędzanie miejsca, Zbalansowany, Wysoka jakość, Maksymalna jakość, Kompatybilność, Niestandardowy | prostota wyboru | SHOULD | STO-05 | 06 | [K]/[D] | ZAPISANE — **bez wyboru parametrów produkcyjnych** |
| REQ-STO-10 | Wewnętrzny kontener: **MKV jako kandydat**, nie zatwierdzony przed P01-E; porównać MKV, fMP4 i inne pod kątem odporności na awarię, wielu ścieżek audio, przewijania, rozmiaru i edycji; **WebM** — kandydat do eksportu/przechowywania kompatybilnych strumieni | decyzja oparta na pomiarach | SHOULD | P01-E | 01-E | [E]/[D] | ZAPISANE — **niezatwierdzone** |

## 11. Audio wielościeżkowe (uzupełnienia istniejących REQ-AUD)

Zachowane wcześniejsze wymagania (REQ-AUD-01…08, REQ-PLY-04, REQ-EDT-04, REQ-EXP-03, REQ-AUD-08). Nowe wpisy porządkują oczekiwania z Task 007:

| ID | Opis | Pri | Faza | Źródło | Stan |
|---|---|---|---|---|---|
| REQ-AUD-09 | Niezależna regulacja głośności i wyciszanie ścieżek po nagraniu | MUST | 03/04 | [W] | PoC WYKONANE (mikser P01-G: mute, gain, clipping) |
| REQ-AUD-13 | Tożsamość ścieżki z metadanych kontenera, nie z indeksu backendu (MP4: odwrócona kolejność w Source Reader) | MUST | 03/04 | [K] | ZAPISANE (znalezisko P01-G) |
| REQ-AUD-10 | Zachowanie niezależnych ścieżek przy zwykłym przycinaniu (stream copy) | MUST | 04/05 | [W] | ZAPISANE |
| REQ-AUD-11 | Wybór ścieżek przy eksporcie; eksport miksu **albo** niezależnych ścieżek zależnie od kontenera | MUST | 05 | [W] | ZAPISANE |
| REQ-AUD-12 | Wybór źródeł audio **bez obowiązkowego SteelSeries Sonar** (zarazem brak zależności od Sonar) | MUST | 01-B → 06 | [W] | ZAPISANE |

Nie obiecujemy rozdzielania dźwięków już nieodwracalnie zmiksowanych w pliku źródłowym (NO-AUD-01). Dostępność wielu ścieżek w pliku ≠ możliwość ich jednoczesnego miksowania (do zmierzenia w P01-G).

## 12. Maksymalna optymalizacja aplikacji

Optymalizacja jest **podstawowym** wymaganiem właściciela: MomentForge nie ma być bardziej zasobożernym zamiennikiem SteelSeries GG.

| ID | Opis | Pri | Faza | Źródło | Stan |
|---|---|---|---|---|---|
| REQ-PERF-01 | Osobne budżety wydajności dla stanów: **bezczynność, tryb zasobnika, wyłączone nagrywanie, Instant Replay, aktywne nagrywanie, przeglądanie biblioteki, odtwarzanie, edycja, eksport** ([PERFORMANCE.md §3a](PERFORMANCE.md#3a-budżety-stanów-aplikacji-task-007--propozycje)) | MUST | definicja 01–02; weryfikacja 08 | [W] | ZAPISANE (propozycje) |
| REQ-PERF-02 | Preferowanie sprzętowego kodowania/dekodowania; ograniczone kolejki i cache; zwalnianie zasobów; brak renderowania ukrytego UI bez potrzeby; brak zbędnych usług i procesów; kontrola zużycia podczas grania | MUST | wszystkie | [W] | ZAPISANE |
| REQ-PERF-03 | Brak obowiązkowej telemetrii, konta i usług chmurowych (= REQ-NFR-08) | MUST | zawsze | [W] | ZAPISANE |
| REQ-PERF-04 | **Cele badawcze (propozycje, nieosiągnięte):** CPU bezczynności < 1% całkowitej mocy maszyny; RAM trybu zasobnika bez nagrywania < 100 MB; płynna biblioteka przy dziesiątkach tysięcy wpisów; testy wielogodzinne 8–24 h przed wydaniem; brak niekontrolowanego wzrostu zasobów | SHOULD | 08 | [K] | ZAPISANE — **nie deklarować osiągnięcia** |
| REQ-PERF-05 | Przyszły benchmark **MomentForge kontra SteelSeries GG** na tym samym komputerze, w porównywalnych warunkach i przy porównywalnej jakości obrazu; mierzyć **wszystkie procesy obu aplikacji**: CPU, RAM, VRAM, silniki GPU, I/O, średni FPS gry, 1% low, stabilność, rozmiary filmów, płynność biblioteki | MUST (planowany) | 08 | [W] | ZAPISANE — wymaga zgody (gra, instalacja GG, przechwytywanie) |

## 13. Przyszłe zadanie badawcze: analiza funkcji SteelSeries GG

| ID | Opis | Pri | Faza | Źródło | Stan |
|---|---|---|---|---|---|
| REQ-RES-01 | Analiza publicznej dokumentacji GG Moments; inwentaryzacja funkcji biblioteki, sortowania, filtrów, odtwarzacza, edytora i eksportu; analiza wygody obsługi; porównanie z MomentForge; wykrycie braków w wymaganiach; **opcjonalnie** analiza lokalnej instalacji i metadanych klipów **po wyraźnej zgodzie właściciela** | SHOULD | przed finalizacją wymagań Phase 02/04 | [W] | ZAPISANE — **NIE wykonano** |
| NO-RES-01 | Nie przeglądamy prywatnych nagrań właściciela; nie modyfikujemy katalogów ani konfiguracji SteelSeries; nie kopiujemy zamkniętego kodu ani zasobów graficznych — celem jest analiza funkcjonalna i własne rozwiązanie | — | — | [W] | — |

## 14. Tabela śledzenia: pomysł właściciela → wymaganie → dokument → faza → status

| Pomysł właściciela | ID wymagania | Dokument | Planowana faza | Status |
|---|---|---|---|---|
| Wizja: menedżer klipów + szybki odtwarzacz + lekki edytor + eksport; nagrywanie opcjonalne | REQ-MOD-04; PROJECT_VISION §7 | [PROJECT_VISION](PROJECT_VISION.md), [REQUIREMENTS §K](REQUIREMENTS.md) | 02–05 | ZAPISANE |
| Możliwość całkowitego wyłączenia nagrywania; wyłączone = zero zasobów | REQ-MOD-01…03 | [REQUIREMENTS §K](REQUIREMENTS.md), [ARCHITECTURE §11](ARCHITECTURE.md#11-moduł-nagrywania-opcjonalny-i-zasoby-na-żądanie) | 02 → 06 | ZAPISANE |
| Foldery z wielu dysków, GG/OBS/inne, bez kopiowania | REQ-LIB-10, 11, 14; LIB-01, 03 | [REQUIREMENTS §L](REQUIREMENTS.md) | 02 | ZAPISANE |
| Opcjonalne podfoldery; wykrywanie zmian; niedostępne dyski; brak podwójnego indeksowania | LIB-01, 02; REQ-LIB-12, 13 | REQUIREMENTS §A, §L | 02 | ZAPISANE |
| Otwieranie pojedynczych plików spoza biblioteki | REQ-LIB-15 | REQUIREMENTS §L; [raport P01-G](phases/PHASE_01_P01_G_PLAYBACK.md) | 03 (PoC: 01-G) | PoC WYKONANE (otwarcie wskazanego pliku; bez UI) |
| SQLite jako kandydat magazynu | REQ-LIB-16 | REQUIREMENTS §L; [ARCHITECTURE §10](ARCHITECTURE.md#10-decyzje-oczekujące-phase-01) | 02 | ZAPISANE ([D]) |
| Sortowanie/filtrowanie: gra, data, rozmiar | REQ-LIB-17 | REQUIREMENTS §L | 02 | ZAPISANE |
| Pozostałe pola, tagi, ulubione, wyszukiwanie, filtry łączone, zapamiętywanie, ręczne przypisanie gry | REQ-LIB-18…22 | REQUIREMENTS §L | 02 | ZAPISANE ([K]) |
| Data utworzenia / modyfikacji / nagrania | REQ-LIB-23 | REQUIREMENTS §L | 02 | ZAPISANE |
| Zacinanie GG przy dużej liczbie klipów — MomentForge nie może tego powielać | REQ-SCL-01…06 | [REQUIREMENTS §M](REQUIREMENTS.md), [ARCHITECTURE §11](ARCHITECTURE.md#11-moduł-nagrywania-opcjonalny-i-zasoby-na-żądanie) | 01 (P01-H) → 02 | ZAPISANE |
| Benchmarki 100…50 000 klipów; cele 60 FPS i 50 000 | REQ-SCL-07, 08 | [PERFORMANCE §3a, §8](PERFORMANCE.md#8-przyszłe-benchmarki-task-007), [TESTING §6f](TESTING.md#6f-planowane-testy-i-benchmarki-wynikające-z-wymagań-task-007) | 01 (P01-H), 02, 08 | ZAPISANE (cele badawcze) |
| Wielofragmentowy edytor (np. 0:00–1:00 + 4:00–5:00) | REQ-EDT-08…13 | [REQUIREMENTS §N](REQUIREMENTS.md), [ARCHITECTURE §3.4](ARCHITECTURE.md#34-edycja-i-eksport) | 04 | ZAPISANE |
| Tryb A „Wytnij i zapisz” (stream copy, nowy plik obok oryginału) | REQ-SAV-01, 02; NO-SAV-01; SAV-03 | [REQUIREMENTS §O](REQUIREMENTS.md) | 05 (SAV-03 po 05) | ZAPISANE |
| Tryb B „Eksportuj” (lokalizacja, kontener, kodek, limit rozmiaru, audio) + presety platform | REQ-SAV-04, 05, 06; EXP-04, 06 | REQUIREMENTS §O, §H | 05 | ZAPISANE |
| Bezpieczeństwo oryginałów (brak nadpisywania/auto-usuwania, Kosz, weryfikacja) | REQ-SAF-01…04; EDT-07; NFR-09 | [REQUIREMENTS §P](REQUIREMENTS.md) | 04/05 | ZAPISANE |
| Małe lokalne nagrania przy wysokiej jakości; HW enkodery; H.264/HEVC/AV1; bez ukrytego softu | REQ-STO-01…05 | [REQUIREMENTS §Q](REQUIREMENTS.md), [raport P01-D](phases/PHASE_01_P01_D_HARDWARE_ENCODING.md) | 01 → 06 | PoC (P01-D) / ZAPISANE |
| Brak dopełniania; CBR niepreferowany lokalnie; limit bitrate ≠ limit pliku | REQ-STO-06, 07 | REQUIREMENTS §Q; [DECISIONS D-036](DECISIONS.md) | 06 | ZATWIERDZONE (STO-06) |
| Profile jakości; wybór FPS/rozdzielczości | REQ-STO-03, 09 | REQUIREMENTS §Q | 06 | ZAPISANE ([D]) |
| Kontener wewnętrzny (MKV kandydat; fMP4; WebM) | REQ-STO-10 | REQUIREMENTS §Q; ADR 0011 (przyszły) | 01-E | ZAPISANE ([D]) |
| Bufor Instant Replay i rezerwa miejsca | REQ-STO-08; REP-02, REP-05 | REQUIREMENTS §Q, §F | 07 | ZAPISANE |
| Wielościeżkowe audio, głośność/mute po nagraniu, wybór ścieżek przy eksporcie, bez Sonar | REQ-AUD-09…13; AUD-01…08 | [REQUIREMENTS §R](REQUIREMENTS.md) | 01-G → 03/04/05 | PoC WYKONANE (P01-G: mikser 1–8 ścieżek) |
| Maksymalna optymalizacja; budżety stanów aplikacji; brak telemetrii | REQ-PERF-01…04 | [PERFORMANCE §3a](PERFORMANCE.md#3a-budżety-stanów-aplikacji-task-007--propozycje), [REQUIREMENTS §S](REQUIREMENTS.md) | 01 → 08 | ZAPISANE (propozycje) |
| Benchmark MomentForge vs SteelSeries GG | REQ-PERF-05 | PERFORMANCE §8; [QUALITY_GATES §8](QUALITY_GATES.md#8-bramki-wynikające-z-wymagań-produktowych-task-007) | 08 | ZAPISANE (wymaga zgody) |
| Analiza funkcji SteelSeries GG (publiczna dokumentacja; lokalna tylko za zgodą) | REQ-RES-01; NO-RES-01 | [REQUIREMENTS §T](REQUIREMENTS.md) | przed finalizacją wymagań 02/04 | ZAPISANE — NIE wykonano |
| Priorytet P01-G i P01-H przed P01-B/C/E | D-036 | [ROADMAP](ROADMAP.md), [DECISIONS](DECISIONS.md) | — | ZATWIERDZONE (właściciel, 2026-12-01) |

## 15. Rzeczy świadomie nieobiecywane

- Automatyczne rozpoznanie gry dla każdego starszego pliku (NO-LIB-01).
- Cięcie co do klatki bez przekodowania (NO-SAV-01); Smart Rendering tylko jako badanie (SAV-03).
- Rozdzielenie dźwięków już zmiksowanych w źródle (NO-AUD-01).
- Osiągnięcie celów badawczych z §5 i §12 — wymagają pomiarów na właściwej aplikacji, nie na syntetycznych PoC.

## Status po Task 008 (2026-12-01; P01-G domknięcie i P01-H)

Tabela śledzenia pomysłów właściciela (§14) została sprawdzona i jest kompletna — nie została przepisana. Zmiany statusów: REQ-PLY-07/08/10, REQ-AUD-09 — PoC odtwarzacza wykonany i skorygowany ([P01-G §17](phases/PHASE_01_P01_G_PLAYBACK.md#17-domknięcie-p01-g--task-008-część-a-2026-12-01)); REQ-AUD-13 (tożsamość ścieżek z kontenera) — **zrealizowane w PoC** (`container.rs`); REQ-PLY-11 (HEVC) — **ścieżka FFmpeg LGPL zmierzona jako narzędzie CLI, REQ otwarte** ([ADR 0011](adr/0011-hevc-backend-ffmpeg-lgpl.md)); nowe: REQ-PLY-13/14, REQ-UI-01…04 — PoC P01-H wykonany ([raport](phases/PHASE_01_P01_H_UI_PERFORMANCE.md)): wirtualizacja biblioteki do 50 000 klipów, miniaturki z limitem bajtów, bezczynność, odporność na błędy. **Nie rozpoczęto** produkcyjnej biblioteki (SQLite, skaner), edytora ani eksportu.
## Status po Task 009, część C (2026-12-02; Phase 02-A, wykonane lokalnie)

REQ-LIB-10…14: **ZREALIZOWANE w zakresie Phase 02-A** (wiele folderów, niedostępne dyski bez utraty wpisów, deduplikacja nakładających się folderów, indeksowanie tylko do odczytu; 0 zmian w plikach korpusu — LIB-15 PASS). REQ-SCL-04 (asynchroniczne miniatury, ograniczona równoległość, anulowanie po przewinięciu): **zrealizowane i zmierzone** (2 workery, kolejka ≤ 256, 849 zadań anulowanych w przewijaniu i skokach). Nowe pozycje do decyzji: **natywny wybór folderu**, **lokalizacja bazy** (`%LOCALAPPDATA%\MomentForge`), **zachowanie danych użytkownika po usunięciu folderu z indeksu**, **limit dysku miniatur 256 MiB**, **wydzielenie generatora miniatur do osobnego procesu** (L-52, ADR 0014/0016), „Pokaż w Eksploratorze”, tagi, grupowanie po dacie. Szczegóły: [raport](phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md), [KNOWN_ISSUES](KNOWN_ISSUES.md) L-50…L-55.

## Status po Task 011 (2026-12-02; Phase 03-A, lokalnie)

- **F-GG-META (pomysł, niezrealizowany):** opcjonalny, lokalny import znaczników z `STEELSERIES_META*` klipów GG (np. nazwa gry, zdarzenia) — **tylko po** ustaleniu formatu za osobną zgodą właściciela (RESEARCH, Task 011); nic nie jest czytane ani zapisywane; aplikacja nie może od tego zależeć.
- **F-HEVC (Phase 03-B, propozycja):** drugi backend dekodowania dla HEVC i innych formatów — [ADR 0022](adr/0022-second-decoder-backend-hevc-plan.md); wymaga osobnej zgody na zależność.
- **F-PLY-DEVICE-UI (pomysł):** wybór punktu końcowego audio w interfejsie (obecnie domyślny punkt końcowy; wyjście ciche przez `--no-audio`).

## Status po Task 012 (2026-12-02; Phase 03-A2/B, lokalnie, do przeglądu koordynatora)

**Priorytety właściciela dla edytora (przypomnienie; bez zmian, nic z tego nie jest jeszcze zaimplementowane):**

1. Zaznaczanie **wielu rozłącznych fragmentów** jednego filmu (REQ-EDT-08…10).
2. **Łączenie** wybranych fragmentów w jeden klip (REQ-EDT-11).
3. Zapis fragmentów jako **osobnych klipów** (REQ-EDT-11).
4. Szybkie **„Wytnij i zapisz”** obok oryginału (Tryb A, REQ-SAV-01/02).
5. Zachowanie **kontenera, kodeków i ścieżek audio** tam, gdzie jest to technicznie możliwe (REQ-SAV-*, REQ-EDT-12).
6. Osobna funkcja **eksportu** z wyborem parametrów i lokalizacji (Tryb B).
7. **Brak automatycznego usuwania lub nadpisywania oryginału** (REQ-SAF-*).

**Nie obiecujemy dokładnego cięcia bez rekompresji niezależnie od struktury GOP:** cięcie bez rekompresji jest możliwe tylko na klatkach kluczowych (granice przedziałów dokładne co do klatki wymagają ponownego kodowania krótkiego fragmentu przy granicy albo zgody na przesunięcie do klatki kluczowej — decyzja Phase 04/05).

**Kontrakt osi czasu (EDIT-PRE-01, [PHASE_03_B](phases/PHASE_03_B_HEVC_BACKEND.md)):** `Session` udostępnia długość, dokładną pozycję, rzeczywisty PTS (`SeekReport`), `timeline()` (czas źródła; stabilne identyfikatory ścieżek), seek dokładny (`ExactAtOrAfter` dla granicy początku, `ExactInEffect` dla „co widać w chwili t”), odczyt pojedynczej klatki w pauzie, niezależne wyciszenie/wzmocnienie ścieżek i unieważnianie starych seeków.

- **F-EDT-AUDIO-OFFSET (warunek wstępny edytora, otwarty):** API nie raportuje przesunięć startu ścieżek audio (`start_offset = None`); odtwarzacz je uwzględnia (HEVC-04, PLY-05), ale edytor będzie potrzebował jawnych wartości (REQ-EDT-12).
- **F-EDT-PRESENTATION-TIME (do projektu w Phase 04):** czas prezentacji = czas źródła przesunięty o listę przedziałów; model w `docs/ARCHITECTURE.md` §3.4; implementacja dopiero z edytorem.
- **F-HEVC:** zrealizowane lokalnie jako backend FFmpeg w tym samym modelu odtwarzacza ([ADR 0023](adr/0023-ffmpeg-backend-in-shared-player-model.md)); dystrybucja FFmpeg w produkcie **nierozstrzygnięta** (obowiązki LGPL). Okno biblioteki nadal otwiera tylko klipy obsługiwane przez Media Foundation, dopóki wybór backendu nie zostanie podłączony do interfejsu (decyzja koordynatora).

## Stan po Task 013 (Phase 04-A, 2026-12-03, lokalnie)

* **F-EDT-AUDIO-OFFSET — zamknięte dla edytora:** przesunięcia startu audio są jawnym stanem (`Known`/`Unknown`), skan kontenera dostarcza je edytorowi, testy 0/500/1500 ms (EDIT-09.5). Dla odtwarzacza MF nadal brak (L-76).
* **F-EDT-PRESENTATION-TIME — zrealizowane:** czas prezentacji = dokładny czas źródła przesunięty o listę zakresów (ADR 0024/0025).
* **Zrealizowane:** wiele zakresów, historia, podgląd połączony, ścieżki audio (podgląd/wyłączenie/wtopienie), zapis szybki (jeden plik / osobne pliki), protokół bezpiecznego zapisu, indeksowanie zapisanego klipu w bibliotece (nowa tożsamość, bez przeniesienia metadanych użytkownika), tryb eksperymentalny FFmpeg w oknie.
* **Task 014:** zrealizowano zapis dokładny H.264/AAC (ADR 0030), rejestr i odzyskiwanie niedokończonych zapisów (ADR 0032), proces pomocniczy kodowania (ADR 0031). **F-EDT-SMART-RENDER — zaplanowane, NIE zaimplementowane** (ADR 0033: kopiowanie środka GOP-ów i kodowanie wyłącznie krawędzi; warunki: zgodność parametrów strumienia, GOP otwarty, jawny trzeci tryb, odczyt zwrotny jak przy zapisie dokładnym). **F-EDT-ISOLATE-FFMPEG** (skan/remux/odtwarzacz w procesie pomocniczym) — projekt w ADR 0031. **F-EDT-EXACT-HEVC / 10-bit / CFR / limit rozmiaru** — poza zakresem Task 014.
* **Odroczone (Phase 04-B lub później; część zrealizowana w Task 014, patrz wyżej):** zapis dokładny H.264/AAC (wymaga enkodera: decyzja licencyjna), inteligentne renderowanie, miniatury osi czasu (opcjonalne, NOT RUN), przebiegi falowe, trwałość listy zakresów i odzyskiwanie sesji (REQ-EDT-06), lista niedokończonych zapisów `.part` (L-81), parser kontenera w `media-core` (L-76), `faststart` (L-80), automatyzacja interakcji myszą (L-84), osobny proces dla FFmpeg (zdjęcie statusu eksperymentalnego, ADR 0028).
* **Poza zakresem (jak dotąd):** pełny Export Engine, presety, kontrola limitu rozmiaru, nagrywanie, Instant Replay, instalator.

## Task 015 — pozycje dodane (wymagania właściciela z uzupełnienia; wyłącznie plan, bez implementacji)

Wykrywanie gier i adaptery launcherów (GDI), tryby wyboru źródła (SRC), profile i bezwzględna blacklista (PRF), przełączanie źródeł i tożsamość generacji Instant Replay (SWT), status nagrywania (STS), autostart/zasobnik (TRY), widoki biblioteki: foldery, drzewo, zapisane widoki, kolekcje wirtualne (LIB-24…27), plan testów kosztu (PERF-06). Szczegóły: [REQUIREMENTS §U](REQUIREMENTS.md), [ADR 0039](adr/0039-game-discovery-and-source-selection-plan.md). Z eksportu nie zrealizowano: kolejka eksportów, HEVC/MKV (po weryfikacji), presety (1080p60, 1080p30, 720p30, kompaktowy), kalibracja modelu narzutu na więcej scen, wybór kodera Media Foundation w panelu.

## Task 016 — pozycje

Zrealizowane lokalnie (do przeglądu): presety eksportu, tryby audio, kolejka, tabela możliwości z rozstrzyganiem w czasie działania. **Zaplanowane, nierozpoczęte:** „Library & Editor UX — Practical Desktop Workflow” (po fazie 05, osobne zadanie), smart rendering (ADR 0033), Game Discovery / wybór źródła (REQUIREMENTS §U), nagrywanie, Instant Replay, instalator.

## Task 017-S — pozycje backlogu z konkretnymi kryteriami akceptacji
- **Pełna obsługa źródeł VFR i HEVC w eksporcie (L-110/L-115):** kryteria w KNOWN_ISSUES L-115 (≥ 5 niezależnych materiałów VFR, zgodność numerów i czasów obrazów, audio ≤ 30 ms, pełne dekodowanie = plan; HEVC: próbki NVDEC/programowe, B-klatki piramidalne, 10 bit/HDR odrzucane do czasu dowodu). Do tego czasu niezweryfikowane warianty są odrzucane przed kodowaniem.
- **Zapis szybki z otwartym GOP (L-114):** kryterium: cięcie na klatce kluczowej odzyskiwania z pominięciem obrazów wiodących (lub przejście na zapis dokładny z jawną zgodą) tak, by obrazy zdekodowane = pakiety dla `film_opengop.mp4` bez komunikatów dekodera.
- **Zapis z poziomu pytania o niezapisane zmiany (L-116):** dopiero razem z modelem projektów/autosave (poza zakresem).
## Task 019 — pozycje backlogu z kryteriami akceptacji
- **Smart rendering (kopia wnętrza + kodowanie granic):** warunki i kryteria w [SMART_RENDERING_PLAN](research/SMART_RENDERING_PLAN.md) (pomiar GOP źródeł, PoC syntetyczny, potem R01–R05; zysk ≤ 70 % rozmiaru lub ≤ 50 % czasu przy zachowaniu integralności i wszystkich ścieżek audio).
- **Inteligentne kolekcje (inspiracja: widoki „Bases”):** **zrealizowane w Task 023** (typowane reguły AND/OR/NOT, widoki zapisane w formacie v2, grupowanie gra/miesiąc/folder, SQLite jako jedyny magazyn; [raport](phases/ADVANCED_LIBRARY_ORGANIZATION.md)). Odroczone: grupowanie po tagu (L-160), niestandardowe kolumny i widok tabeli, kolekcje zagnieżdżone, eksport/import reguł, normalizacja Unicode i zgodność diakrytyków (L-162), strefy IANA (L-161), testy edytora reguł w prawdziwym oknie (L-165), zbiorcze usuwanie fizycznych nagrań (wymaga osobnej decyzji właściciela), przeciąganie klipów na tag/kolekcję.
- **Raporty generowane z danych strukturalnych:** tabele stanu/wyników z JSON do dokumentów, by zmniejszyć rozbieżności; kryterium: `check-docs` wykrywa różnicę wygenerowanej i zapisanej tabeli.
- **Weryfikacja synchronizacji A/V wyniku przez korelację audio** (backlog, źródło: ffmpeg-skill); **HDR/kolor** (przed jakąkolwiek obsługą HDR: wymóg i test).
- **Profil zapisu dokładnego „nie większy niż źródło”:** wymaga nowych kryteriów jakości (F1 pokazał, że obecne progi są niespełnialne przez profile oszczędne); L-138/D-114.
- **Seek na materiałach o długim GOP i wysokim bitrate (R04, L-142):** przyczyna ustalona w Task 020 (struktura GOP); dalszy zysk wymaga indeksu GOP w bibliotece (dowód „bez odstępu” także dla MP4 z B-ramkami) i/lub pamięci podręcznej klatek (odrzucona w zadaniu — wymaga osobnej decyzji).
- **Smart rendering (eksperymentalny moduł Rust/CLI):** wzmocniony weryfikator (L-147), odmowy R1, lekka weryfikacja produktowa (skrzyżowania + próbki), obsługa HEVC jako źródła edycji, VFR, Main10/HDR, 4K i bardzo długich nagrań; nie obiecywać w UI/README do czasu zaliczenia.
- **Inteligentne kolekcje w stylu „Obsidian Bases” (pomysł, bez kodu zewnętrznego):** część podstawowa zrealizowana w Task 023 (zapisane zapytania nad metadanymi jako siatka/lista); pozostaje widok tabeli z własnymi kolumnami (backlog).
- **Lokalne `.claude/skills`** (media, wydajność, testy, UI/marka, publikacja): po zweryfikowaniu sposobu ładowania; reguły bezpieczeństwa pozostają w CLAUDE.md/AGENTS.md.

**Task 022 (2026-12-07):** smart rendering — rekomendacja B (eksperyment): oszczędność rozmiaru ≈ 41 % na długich zakresach, ale całość 1,5–1,9× zapisu dokładnego; kandydat do osobnego zadania: tańsza walidacja w Rust (L-155). Bez zmian zachowane wymagania: inteligentne kolekcje, tagi, notatki, grupowanie, zaawansowane filtrowanie.

- **Zgodność mediów po Task 024 (kandydaci, osobne zadania):** pomiar odtwarzania, seeku i UX klipów HEVC w oknie; zapis dokładny z HEVC (wymaga dowodu i NVENC); dowód punktów dostępu dla Matroska; ostrzeżenie o VFR przed zapisem; rzeczywiste nagrania HEVC za zgodą właściciela; Main10/HDR (konwersja tylko jawna); wykrywanie błędu dekodera źródła w eksporcie (L-170); automatyzacja edytora reguł w oknie (L-165).
