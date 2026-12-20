# Task 047 — potok medialny Instant Replay: pomiary na zakodowanych segmentach (raport fazy)

Data: 2026-12-20. Polecenie koordynatora „Tasks 045–048”, D-302/D-303. Budżet `work` 12 000 s, `final` 7 000 s, księga `task047`. Decyzja: D-309. [ADR 0075](../adr/0075-instant-replay-media-pipeline.md) (PROPONOWANY). Eksperymenty i surowe wyniki: [poc/instant-replay-media](../../poc/instant-replay-media/README.md). Plan zamrożony przed pierwszym uruchomieniem: `poc/instant-replay-media/PLAN.md` (z jedną poprawką po teście dymnym, opisaną w pliku).

**Źródła wyłącznie syntetyczne** (wzór `testsrc2` 1080p60 z 16 polami identyfikatora obrazu = numer klatki w zapisie binarnym; trzy ścieżki audio z impulsem 20 ms w oknie 0–20 / 33–53 / 66–86 ms każdego slotu 100 ms, częstotliwość impulsu koduje numer slotu). Żadnego przechwytywania okien, pulpitu, mikrofonu, dźwięku systemu ani gier; żadnych zmian ustawień Windows/GPU; bez obciążenia ekstremalnego.

**Limit wywołań FFmpeg/ffprobe: 180; wykorzystano 161** (jawny licznik `results/calls.log`; do 161 wliczone są dwa nieudane wywołania testu dymnego, jedno ręczne sondowanie ffprobe i 5 wywołań, które zakończyły się błędem zasobów hosta — patrz sekcja 8).

## 1. Najważniejszy wynik (zmienił projekt)

Pierwsza implementacja (ffmpeg `-f segment`: niezależne pliki MP4 po 1 s, sklejanie demuxerem `concat` z kopiowaniem strumienia) **daje skumulowany dryf A/V**: ok. **8,7 ms na sekundę klipu** (klip 15 s: do +90…+130 ms, 60 s: do +520 ms, 5 min: od −1917 do +1974 ms względem obrazu) oraz skoki znaczników czasu obrazu ok. 18 ms na szwie. Przyczyna zmierzona wprost: audio każdego pliku jest dłuższe niż obraz (`ffprobe`: obraz 1,000000 s, audio 1,013313 s i 1,015979 s w dwóch kolejnych plikach), więc `concat` wydłuża oś o czas dłuższego strumienia, a dźwięk powtarza ~13–16 ms na każdym szwie. Obrazy (identyfikatory, liczba, kolejność) były przy tym poprawne — błąd jest wyłącznie w osi czasu audio względem obrazu.

**Jeden ciągły multiplekser fMP4** (ffmpeg `-f hls -hls_segment_type fmp4`: `init.mp4` + fragmenty 1 s `seg_NNNNN.m4s` na wspólnej osi czasu, obraz i audio cięte na tej samej granicy) **nie ma tego błędu**: zapis klipu = zwykłe sklejenie bajtów `init.mp4` + całych fragmentów (bez wywołania FFmpeg, bez remuksowania), 15 s / 30 s / 60 s / 5 min: **dokładna liczba klatek, identyfikatory ciągłe, błąd kroku PTS 0,001 ms, offset A/V 0 (±1 ms), 0 impulsów poza synchronizacją**. Wniosek projektowy: nośnikiem bufora jest ciągły strumień fMP4 z fragmentami, nie niezależne pliki sklejane `concat` (ADR 0075).

## 2. Co zmierzono i jak (zakres §5.1–5.5)

### 2.1 Segmenty i zapis bez restartu kodera (§5.1)

| Pytanie | Wynik | Dowód |
|---|---|---|
| Kodowanie | H.264 NVENC (RTX 3060 Laptop), CBR 20 Mb/s (maxrate 22 Mb/s), bez B-klatek, GOP 60 = 1 s, wymuszone IDR co 1 s, AAC 96 kb/s ×3 ścieżki | PASS (pliki wynikowe odczytane) |
| Czy fragment jest niezależnie dekodowalny | **Tak, razem z `init.mp4`**: klip zaczynający się od dowolnego fragmentu (100, 40, 70, 20) dekoduje się od pierwszej klatki i ma pierwszy obraz = pierwszy obraz fragmentu | `fmp4.jsonl` F15/F30/F60/F300 |
| Zapis bez restartu kodera | **PASS**: polecenie w t = 38,0 s przebiegu D, klip 15 s (fragmenty 23…37) gotowy po **26–39 ms** (kopia 37,9 MB), kodowanie dalej bez przerwy (rc=0, odstęp zamknięcia kolejnych fragmentów 0,96–1,01 s, także w trakcie zapisu); klip D1 odczytany: 900 klatek, id 1380…2279 bez braków i nadmiarów, A/V 0 | `perf.jsonl`, `D1_clip_verify.json` |
| Granica fragmentu | zamknięty fragment = wszystkie numery poniżej najwyższego pliku (rotacja usuwa najstarsze) | `perf47.py` |
| Rotacja | 20 fragmentów w pierścieniu: pliki usuwane przez oddzielny wątek, 39–40 usuniętych w 60 s, przy 20–21 pozostawionych | `perf.jsonl` |
| Indeksowanie / odzyskiwanie / uszkodzony fragment / awaria kodera / brak miejsca na rzeczywistym potoku | **NOT RUN** (model: Task 046; rzeczywisty potok: patrz L-320) | — |
| Plik indeksu `index.m3u8` | tworzony przez multiplekser; produkt będzie miał własny indeks wersjonowany (model `replay-buffer`), nie polega na nim | — |

### 2.2 Dokładność klipu: 15 s / 30 s / 60 s / 5 min (§5.2)

Pełna tabela 44 wierszy: [ACCURACY_TABLE.md](../../poc/instant-replay-media/results/ACCURACY_TABLE.md). Polecenie w chwili E = 300 s + {0, −1, +1, +30 klatek} względem granicy GOP; klip = ostatnie X przed E. Weryfikacja z zdekodowanych klatek (identyfikatory) i zdekodowanego audio (impulsy), nie z metadanych kontenera; dla klipów z listą edycji dodatkowo odczyt fizyczny (`-ignore_editlist 1`).

**Podstawa: niezależne pliki + `concat` (warianty A1/A2/A3/B/C/D).** Wyniki obrazu są ważne, wyniki audio ujawniają dryf z sekcji 1:

| Wariant | Początek | Koniec | Obrazy dodatkowe | Uwagi |
|---|---|---|---|---|
| A1 (kopia, granice GOP do wewnątrz) | najbliższa granica GOP **po** żądanym początku (do 1 s krócej) | ostatnia granica GOP **przed** E (do 1 s krócej) | 0 (fizycznie też 0) | klip krótszy o ≤ 2 s; zgodne z kontraktem „jawnie krótszy”; dryf audio jak wyżej |
| A2 (`-ss` na wejściu `concat` + kopia) | **następna** klatka kluczowa (nie wcześniejsza) | niedokładny (`-t`), brakuje 7…66 klatek | 0 — **brak ukrytych obrazów** | nie osiąga żądanego początku |
| A3 (kopia pokrywająca + `-ss` na pojedynczym mp4, lista edycji) | dokładny | niedokładny (brakuje 7…32 klatek) | **fizycznie obecne: 30 dodatkowych obrazów przed początkiem** (60 s: też 30), ukryte tylko listą edycji | potwierdza obserwację Task 043 (ukryty pre-roll); wymaga ignorowania listy edycji, by go zobaczyć |
| B (przekodowany tylko pierwszy GOP) | **dokładny** (np. 17130 przy żądanym 17130) | granica GOP w dół (≤ 1 s krócej) | 0 fizycznie | kompromis początek/koniec |
| C (przekodowane oba fragmenty graniczne) | **dokładny** | **dokładny** (900 z 900 klatek we wszystkich scenariuszach, w których wykonano) | 0 | wymaga dwóch przekodowań ≤ 1 s materiału |
| D (pełne przekodowanie, odniesienie) | dokładny | brakuje 8…32 klatek na końcu (oś obrazu z przerwami na szwach źródła) | 0 | przekodowanie dziedziczy błędną oś czasu wejścia |

Scenariusz 5 min na podstawie niezależnych plików: A1 wykonany (17 940 klatek id 60…17999, bez braków, audio dryfuje do ±1,9 s); **A2/A3/B/C/D — FAIL (środowiskowy)**: A2 zakończył się kodem 1 po 18,7 s, kolejne cztery wywołania kodem 0xC0000142 w 0,01 s (host bez zasobów, patrz sekcja 8) — nie powtarzano ich, bo podstawa została zastąpiona (sekcja 1).

**Podstawa: ciągły fMP4 (zapis przez sklejenie bajtów).**

| Klip | Klatek (oczekiwane) | id pierwszy…ostatni | Dodatkowe / brakujące | Krok PTS [ms] | Offset A/V min…maks [ms] | Impulsy poza synchronizacją |
|---|---|---|---|---|---|---|
| F15 (15 s) | 900 (900) | 6000…6899 | 0 / 0 | 0,001 | 0 … 0 | 0 |
| F30 (30 s) | 1800 (1800) | 4200…5999 | 0 / 0 | 0,001 | 0 … 0 | 0 |
| F60 (60 s) | 3600 (3600) | 2400…5999 | 0 / 0 | 0,001 | −1 … 0 | 0 |
| F300 (5 min) | 18 000 (18 000) | 1200…19199 | 0 / 0 | 0,001 | 0 … 0 | 0 |
| F15 po remuksie do osi zerowej (kopia) | 900 | 6000…6899 | 0 / 0 | 0,001 | −1 … −1 | 0 |
| **CF2** (przekodowane tylko 1. i ostatnie ≤ 1 s, środek kopiowany po remuksie do zera; żądany zakres 6030…6929 = „w środku GOP” z obu stron) | **900 (900)** | **6030…6929** | 0 / 0 | **7,7** | −2 … **+20** | 0 (próg 20 ms) |
| DF (pełne przekodowanie, odniesienie) | 900 (900) | 6030…6929 | 0 / 0 | 0,001 | 0 … 0 | 0 |

Wniosek: **bez przekodowania** zapis jest dokładny co do granicy fragmentu (GOP 1 s): początek zaokrąglony do następnej, koniec do poprzedniej granicy (w modelu: `head_shortfall`/`tail_shortfall` ≤ 1 s, jawnie krótszy klip). **Dokładność co do klatki** daje wariant C (przekodowanie dwóch krótkich fragmentów granicznych) kosztem: błąd A/V do 20 ms na szwach i ok. 61 ms dodatkowego audio na końcu (15,061 s dla 15,000 s obrazu) — wartości na granicy użyteczności, niezweryfikowane w edytorach. Jest dozwolone wyłącznie dla klipów Instant Replay (limity D-120/D-125 dla zwykłego edytora i eksportu pozostają), **nie jest w domyślnej ścieżce produktu** (D-309; decyzja dla właściciela, sekcja 11).

Nie zmierzono: polecenie **wewnątrz niezakończonego fragmentu** na rzeczywistym zapisie na dysk (**NOT RUN**; produkt: albo czekanie do zamknięcia fragmentu ≤ 1 s, albo wymuszone zamknięcie — to musi wejść do implementacji i testu), scenariusze `±1 klatka` i `w GOP` na podstawie ciągłej (wykonano tylko „w GOP” dla C/D, „na granicy” dla F), GOP 30 (E30: **NOT RUN**).

### 2.3 Trzy niezależne ścieżki audio (§5.3)

Sesja 150 s na ciągłym fMP4, ścieżka „messenger” cichnie od 100 s (utrata źródła), klip 60…140 s (80 s) zapisany sklejeniem bajtów.

| Kryterium | Wynik |
|---|---|
| Separacja i przesłuch | energia (RMS) własnego okna ścieżki 6 897 / 13 774 / 13 775; energia w oknach cudzych ścieżek ≤ 0,34 (> 86 dB poniżej) — **PASS** |
| Wspólna oś czasu | 800 / 400 / 800 impulsów; ostatni impuls „game” = slot 2 (80,0 s), „microphone” slot 39 (79,97 s); offsety do obrazu 0 (±1 ms) — **PASS** |
| Długość każdej ścieżki | 80,011 s dla wszystkich trzech (obraz 80,000 s) — **PASS** |
| Utrata jednego źródła | ścieżka „messenger” zachowała długość i miejsce w pliku (cisza po 100 s: 400 impulsów z 800) bez przesunięcia pozostałych — **PASS** |
| Wyłączenie jednej ścieżki | `-map` bez ścieżki 1, kopia strumieni: 2 pozostałe ścieżki z tą samą liczbą impulsów, długością 80,010 s i energią; wartości PCM nie są bitowo identyczne z klipem pełnym (inne zaokrąglenie startu) — **PASS** dla treści, bitowa identyczność **nie** twierdzona |
| Brak automatycznego miksowania | trzy osobne strumienie AAC w pliku, każdy z własnym sygnałem — **PASS** |
| Stabilna identyfikacja | `handler_name` = `mf-track-game|messenger|microphone` w pliku klipu; indeks strumienia stabilny w obu plikach; w produkcie tożsamość ścieżki = identyfikator źródła, nie indeks — **PASS** na syntetyce |
| Limit liczby ścieżek | brak po stronie modelu i rejestru; test objął 3 ścieżki (nie dowód dla 8) |
| Rzeczywiste źródła (gra, komunikator, mikrofon) | **NOT RUN** (brak autoryzacji) |

### 2.4 Koszt zasobów (§5.4)

Własne źródło (`testsrc2` + nakładki na CPU + 3 generatory audio, czas rzeczywisty), 60 s na warunek, 2 powtórzenia w kolejności A B C D A B C D; licznik jednej sekundy dla procesu `ffmpeg`, okno 5…55 s. Przyrząd zwalidowany: palnik CPU (licznik 93–103 % rdzenia w próbkach vs 96,2 % bezpośrednio, ±10 pp) i silnik VideoEncode = 0 w A / ≈ 39 % w B–D. Źródło generuje się w tym samym procesie, więc **A** to koszt generowania obrazu bez kodowania.

| Warunek | CPU procesu [% jednego rdzenia] (powt. 1 / 2) | Pamięć prywatna [MB] | Zapis procesu [MB/s] | GPU VideoEncode procesu [%] | VRAM dedykowana procesu [MB] | Zapis dysku (system) [MB/s] |
|---|---|---|---|---|---|---|
| A źródło bez przechwytywania | 3,2 / 2,6 | 42 / 45 | 0 | 0 | — | 0,19 / 0,05 |
| B nagrywanie (jeden MP4) | 13,3 / 13,4 | 211 / 207 | 2,46 / 2,50 | 39,0 / 38,8 | 146 | 2,53 / 2,52 |
| C Instant Replay (pierścień 20 × 1 s) | 12,0 / 13,1 | 208 / 208 | 2,46 / 2,51 | 38,8 / 38,7 | 146 | 2,69 / 2,62 |
| D Instant Replay podczas zapisu klipu 15 s | 12,1 / 12,2 | 208 / 208 | 2,40 / 2,39 | 38,5 / 39,0 | 146 | 2,46 / 2,79 |

Odczyt: różnice B/C/D (CPU 12,0–13,4 %, rozrzut między powtórzeniami do 1,1 pp) **mieszczą się w szumie przy dwóch powtórzeniach** — **nie wykazano** dodatkowego kosztu pierścienia ani zapisu klipu w tej skali; nie dowodzi to ich braku. Zapis na dysk ≈ 2,5–2,7 MB/s (≈ 9 GB/h, zgodnie z ADR 0074). Zapis klipu 15 s to kopia 37,9 MB w 26–39 ms. Zmierzone **dodatkowo i niewyjaśnione**: silnik 3D procesu D = 2,5 / 1,8 % (A–C ≈ 0,06 %) — z dwóch powtórzeń nie rozstrzygnięto, czy to efekt zapisu, czy artefakt licznika (L-320). RAM bufora w tej wersji nie dotyczy (bufor na dysku; 20 s ≈ 50 MB, 5 min ≈ 750 MB na dysku). Nie mierzono: wpływu na grę ani na własną aplikację (nie ma integracji), czasu procesora aplikacji, temperatur, pamięci współdzielonej GPU; brak testów podczas aktywnej gry użytkownika (zabronione).

Powtórzone D (2 przebiegi): pierwsze podejście D (`D1_failed_harness_run`, `D2_failed_harness_run`) zakończyło się błędem **mojego przyrządu** („timeout waiting for the segment” — licznik zamkniętych fragmentów liczył pliki, a pierścień trzyma 20); poprawiono i powtórzono D dwukrotnie; pliki z nieudanych przebiegów zachowane. Oba wywołania wliczone do licznika.

### 2.5 Zgodność odtwarzaczy i edytorów (§2 rozkazu)

| Środowisko | Wynik |
|---|---|
| VLC (zainstalowany) | **PASS ograniczone**: otwarcie i odtworzenie 6 s bez interfejsu (`vlc -I dummy`) klipów F15, F15 po remuksie do zera i CF2; wybrane dekodery h264 i mp4a, wyjście 0, brak błędów demuxera/dekodera w logu (komunikaty o mieszaniu nakładki YUVA→DX11 dotyczą OSD, nie strumienia). **Synchronizacji A/V w odtwarzaczu nie oceniano.** |
| Windows Media Player (`wmplayer.exe`) | **NOT RUN** (brak sterowalnego trybu bez interfejsu; nie automatyzowano GUI) |
| mpv | **NOT RUN** (nie zainstalowany; zakazano instalowania) |
| DaVinci Resolve (zainstalowany) | **NOT RUN** (otwarcie wymaga bazy projektów użytkownika; zakaz otwierania prywatnych projektów) |
| Adobe Premiere Pro | **NOT RUN** (nie zainstalowany) |
| Własny edytor MomentForge | **NOT RUN** (brak integracji klipu IR z biblioteką; Task 048) |

Brak zgodności jest dowodzony tylko tam, gdzie sprawdzono; „NOT RUN” ≠ PASS.

## 3. Model a rzeczywiste fragmenty

Kontrakt `[T − X, T)` z modelu (Task 046) mapuje się na rzeczywisty potok tak: segment modelu = fragment fMP4 (≈ 1 s, granica = IDR); `head_shortfall`/`tail_shortfall` = zaokrąglenie do granicy fragmentu (≤ 1 s, jawne); zapis = sklejenie `init.mp4` + zamkniętych fragmentów pinowanych biletem (model zabezpiecza przed rotacją). Test „liczba plików = liczba segmentów” z L-318(3) wykonuje model plików symulatora; **powiązanie z rzeczywistym katalogiem fragmentów w kodzie produktu: NOT RUN** (kod produktu nie powstał w Task 047; poc nie ma `Buffer`).

## 4. Co NIE jest zrobione w Task 047 (zakres kodu)

Task 047 dostarcza **pomiary, decyzję i ADR**, nie kod produktu: crate pisarza segmentów (`replay-media`) z własnym multiplekserem lub procesem FFmpeg wymaga osobnego ADR (proces zewnętrzny / FFI — reguły CLAUDE.md) i nie został napisany. Eksperymenty używają FFmpeg LGPL z `tools/` (bez libx264, `h264_nvenc` + `aac`), uruchamianego z Pythona **poza produktem**.

## 5. Plan testu 8 h

Bez zmian względem [INSTANT_REPLAY_STABILITY_8H.md](../procedures/INSTANT_REPLAY_STABILITY_8H.md); **NOT RUN**. Poprawka wynikająca z Task 047: pomiar „ciągłość zapisu fragmentów” (odstęp 0,96–1,01 s) i licznik „pliki = fragmenty” wchodzą do instrumentacji; oś czasu klipu liczona od `init.mp4` + fragmentów, nie `concat`.

## 6. Bramki

Zakres tego commita (dokumentacja i `poc/instant-replay-media`, bez zmian kodu produktu) przechodzi pełny łańcuch (`quality quick`, `test-publication`, `test-gates`, `quality full -Strict`, `check-docs`) na końcowym drzewie; dowody — `perf-results/task047/final/` (poza repozytorium, ignorowane) i rekord publikacji związany ze skrótem drzewa. Wyniki każdego kroku są wpisywane do opisu publikacji i do `PROJECT_STATE.md` po przebiegu; ewentualne FAIL i ponowienia zostaną opisane w KNOWN_ISSUES.

## 7. Autonomiczne decyzje

1. Zmiana podstawy z `-f segment` + `concat` na ciągły fMP4 po wykryciu dryfu (D-309) — po jednym pomiarze ffprobe i pełnym teście na 15 s…5 min.
2. Dodanie wariantu A3 (lista edycji) do 4 scenariuszy, by sprawdzić fizyczną obecność ukrytych obrazów (rozkaz §2); zmiana opisana w PLAN.md i skrótach.
3. Ponowienie warunku D dwukrotnie po błędzie własnego przyrządu (nie bramka; wynik pierwszego podejścia zachowany).
4. Rezygnacja z E30 (GOP 30) i z A2…D dla 5 min na podstawie niezależnych plików — odpowiednio: NOT RUN (limit wywołań i podstawa porzucona) i FAIL środowiskowy bez powtórzeń.

## 8. Incydenty środowiskowe

- Dwukrotnie host (Claude Code) zatrzymał moje zadanie w tle z powodu niskiej pamięci systemu: łańcuch bramek Task 046 (po quick i test-publication; ponowiony bez zmiany drzewa, `test-gates` 167/0, Strict 19/0) oraz seria dokładności w scenariuszu 5 min. W obu przypadkach wolne było ok. 19–20 GB z 32 GB; przyczyna po stronie hosta nie ustalona. Pięć wywołań FFmpeg w serii 5 min zakończyło się błędem zasobów (0xC0000142) i zostało zapisanych jako FAIL; osierocony proces `ffmpeg` (PID własny) zakończono po PID.
- Zapisano w KNOWN_ISSUES jako L-321.

## 9. Odstępstwa od planu

Test dymny i pierwszy scenariusz wykonane przed poprawką planu (wyniki zachowane jako `accuracy_superseded_preliminary_1.jsonl`; analiza audio w nich była błędna). Nie wykonano: E30, A2…D dla 5 min na bazie niezależnych plików, polecenie w niezakończonym fragmencie, scenariusze ±1 klatka na bazie ciągłej, test w edytorach. Powód: odkrycie dryfu zmieniło podstawę badań, limit wywołań (161/180), host bez zasobów.

## 10. Retrospektywa

1. Metryka „offset w każdym impulsie” (nie tylko pierwszy/ostatni) wykryła dryf, który pierwsza wersja analizy zamaskowała niejednoznacznością slotu ±1.
2. Zliczanie wywołań FFmpeg w jednym miejscu uratowało budżet po błędach hosta.
3. Wnioski „kopiowanie strumienia jest dokładne” z Task 043 dotyczyły pojedynczego pliku — sklejanie niezależnych plików to inny przypadek; w kolejnych zadaniach testować tę samą ścieżkę, która trafi do produktu.
4. Cache wyników dekodowania pozwolił zmienić analizę bez nowych wywołań.
5. Zmiana kodu przyrządu (harness) po pierwszym uruchomieniu wymaga zapisu w planie — zrobiono.

## 11. Decyzje wymagające właściciela

1. **Dokładność początku/końca klipu:** domyślnie (A1 na ciągłym fMP4) klip jest krótszy o ≤ 1 s na każdym końcu względem `[T − X, T)` (jawnie raportowane); dokładność co do klatki (wariant C) wymaga przekodowania ≤ 1 s na każdym końcu, ma błąd A/V do 20 ms na szwach i nie jest zweryfikowana w edytorach. Rekomendacja: domyślnie A1; C jako osobna, opcjonalna funkcja po teście edytorów.
2. Macierz odtwarzaczy/edytorów (WMP, mpv, Resolve, Premiere, własny edytor): wymaga zgody na uruchamianie programów na syntetycznych plikach lub środowiska testowego.
3. Pozostałe z poprzednich raportów (autoryzacja przechwytywania pulpitu do oceny wyglądu podglądu, itd.).
