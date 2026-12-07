# Task 018 — Practical Media Validation & Owner Acceptance

**Data:** 2026-12-07 · **Autor:** Claude Code · **Status:** wykonane lokalnie, **niezacommitowane**, do przeglądu koordynatora. Task 018 jest zadaniem **walidacyjnym**: nie zmieniono kodu produktu poza wdrożeniem oficjalnej ikony i tytułu okna (część brandingowa, zlecona w wiadomości wznawiającej) i nie dodano kodeków, backendów ani funkcji nagrywania. To **nie** jest deklaracja gotowości produkcyjnej.

Zasady prywatności tego raportu: nagrania występują jako **R01…R05**; w dokumentacji są wyłącznie zanonimizowane parametry techniczne i liczby. Nazwy plików i folderów, hashe źródeł, obrazy, dźwięk, zrzuty, bazy i logi prywatne leżą w `perf-results/task018/private/` (poza Git). Nic nie wysyłano poza maszynę; klatek, dźwięku ani zrzutów okien z treścią nagrań **nie wczytywano do kontekstu modelu** (analiza lokalna narzędziami; na ekran/do kontekstu trafiały tylko liczby).

## A. Stan Git i rozliczenie dokumentacji po publikacji

- Start: `HEAD` = `origin/main` = `0b20bedc25fa714fd87dee6c34f01f508fd59d2e` (commit 15), drzewo czyste, migawka `chk-task017v-final-20261206` (410 plików, `06ae59604b7e`) Verify i DiffLive PASS; migawka startowa `chk-task018-start-20261207` (to samo drzewo); logo: skrót zgodny z BRANDING.md; brak procesów `mf-*`; wolne ≈ 214 GiB.
- Opis commita 15 jako „planowanego/niezacommitowanego” poprawiono w aktualnych opisach: `CLAUDE.md`, `README.md`, `PROJECT_STATE.md`, `HANDOFF.md`, `ROADMAP.md`, `CHANGELOG.md`, `DECISIONS.md` (D-108), `KNOWN_ISSUES.md`. Nagłówki starszych wpisów CHANGELOG z etykietą „LOKALNIE, niezacommitowane” opisują stan w dniu wpisu; dodano mapę publikacji (commit 13 = `a1f76a6`: Task 013–015; commit 14 = `e90a2f9`: Task 016, 017, 017-R, 017-S, 017-T A; commit 15 = `0b20bed`: Task 017-T B/C, 017-U, 017-V). Historii Git nie przepisywano. Osobnego commita na poprawki dokumentacji nie tworzono (decyzja koordynatora).
- Polityka właściciela D-109 (samodzielność, brak ręcznych zatwierdzeń publikacji) zapisana w `CLAUDE.md`, `AGENTS.md`, `DECISIONS.md`; dostosowanie `check-publication.ps1` i testów — **L-134** (nie zmieniano skryptu w tym zadaniu; rekordów zgody nie fałszowano).

## B. Zanonimizowana charakterystyka korpusu (R01…R05)

Folder źródłowy zawierał 59 plików MP4 (≈ 12,5 GiB), wszystkie H.264 1080p, AAC; wybór 5 po parametrach technicznych (zgoda D-110): najdłuższy i 60 FPS (R01), największy (R02), najniższy bitrate (R03), najwyższy bitrate i krótki, profil High, start wideo 22 ms po audio (R04), jedna ścieżka audio (R05). Kopie z weryfikacją SHA-256 źródła i kopii; **atrybuty, rozmiar i data oryginałów bez zmian** (przed/po każdym kopiowaniu i na końcu).

| Id | Kontener | Wideo | Rozdz. / głębia | FPS deklarowane / zmierzone | CFR | Czas | Rozmiar | Śr. bitrate | Audio |
|---|---|---|---|---|---|---|---|---|---|
| R01 | MP4 | H.264 Main, yuv420p | 1920×1080 / 8 bit | 60 / 59,998 | tak (jedna delta PTS) | 302,06 s | 409 MiB | 11,35 Mb/s | 3× AAC-LC 2 ch 48 kHz, 192 kb/s |
| R02 | MP4 | H.264 Main | 1920×1080 / 8 bit | 30 / 30,0 | tak | 179,47 s | 1068 MiB | 49,9 Mb/s | 3× AAC 2 ch 48 kHz |
| R03 | MP4 | H.264 Main | 1920×1080 / 8 bit | 30 / 30,0 | tak | 180,07 s | 61 MiB | 2,82 Mb/s | 3× AAC |
| R04 | MP4 | H.264 High | 1920×1080 / 8 bit | 30 / 29,963 | tak (jedna delta PTS) | 17,99 s | 192 MiB | 89,3 Mb/s | 3× AAC (131/41/128 kb/s) |
| R05 | MP4 | H.264 High | 1920×1080 / 8 bit | 30 / 30,001 | tak | 13,93 s | 16 MiB | 9,5 Mb/s | 1× AAC |

Przesunięcia startu ścieżek audio: 0 we wszystkich; start wideo R04 = 22 ms (inne: 0). Nazwy ścieżek w R01–R04 pochodzą z metadanych kontenera (`handler_name`: „Game”, „Chat”, „Mic”); w R05 tylko ogólna nazwa „SoundHandler” — nie przypisywano ścieżkom znaczeń spoza metadanych. **Sygnał (volumedetect):** R01 — tylko ścieżka 1 ma sygnał (średnio −47,5 dB), ścieżki 2 i 3 to **cyfrowa cisza** (−91 dB) zapisana w źródle; R02, R03, R04 — wszystkie trzy ścieżki z sygnałem; R05 — jedna ścieżka z sygnałem. Cisza w źródle nie jest błędem odtwarzacza.
**Czego korpus NIE obejmuje:** HEVC, Main10/HDR, VFR (żaden klip nie miał wielu delt PTS), 4K, godzinne nagrania, inne kontenery, inne rozdzielczości. Te przypadki pozostają **NOT RUN** (korpus jest jednorodny: jedna konfiguracja kamery/rejestratora).
Macierz operacji (wszystkie R01–R05 obsługiwane przez tę wersję): skan/metadane, miniatury, odtwarzanie, edycja wielu zakresów, zapis szybki, zapis dokładny, eksport z limitem.

## C. Bezpieczeństwo i izolacja (REAL-SAFE-01)

| Kontrola | Wynik |
|---|---|
| Zgody (dialog 2026-12-07): zakres pełny, jeden wskazany folder, automatyzacja okna, rzeczywiste audio, diagnostyka zasobów, 90 min (potem +300 s UI, razem 95 min) | zapisane (D-110) |
| Odseparowane środowisko: kopie, wyniki, dane aplikacji, osobna baza SQLite, cache, pliki tymczasowe — wszystko pod `perf-results/task018/private/` (poza Git); watcher obserwował wyłącznie ten folder | PASS |
| SHA-256 źródło = kopia (5/5); kopie bez zmian po wszystkich etapach | PASS (etap `safe-end`, zob. M) |
| Oryginały: rozmiar/data/atrybuty bez zmian; żaden plik w folderze źródłowym nie zmodyfikowany | PASS (zob. M) |
| Łączny rozmiar korpusu + wyników ≤ 8 GiB; zapas dysku ≥ 25 GiB | PASS (patrz M) |
| Brak wysyłania danych, brak zrzutów z treścią w kontekście modelu, brak prywatnych nazw w dokumentacji | PASS (samoocena) |
| Nie użyto właściwej bazy biblioteki właściciela; żadnego procesu gier/GG | PASS |

## D. Biblioteka (REAL-LIB-01; zamrożony build `task018-g1`)

| Id | Wynik |
|---|---|
| LIB-1 pięć klipów w widoku | **PASS** — okno widoczne po 1,35 s, pięć klipów po **4,8 s** od startu procesu (folder podany przy starcie; natywne okno wyboru folderu nie jest automatyzowane) |
| LIB-2 miniatury | **PASS** — 5 plików cache po **5,9 s** od startu (kolejność kafelków na ekranie nieobserwowana) |
| LIB-3 baza = ffprobe (rozmiar, czas, rozdzielczość, FPS, liczba ścieżek, kodek) | **PASS** — 5/5; różnica czasu ≤ 1 ms (R05: 13934 vs 13933 ms) |
| LIB-4 filtr tekstowy | **PASS** — „R03” → 1 klip, po wyczyszczeniu 5 |
| LIB-5 filtr „tylko ulubione” (pusty zbiór) | **PASS** — 0, po wyłączeniu 5 |
| LIB-6 kopie bez zmian po sesji okna (biblioteka niczego nie zapisuje do folderu) | **PASS** |
| Sortowanie, ustawienie ulubionego na kafelku, zapisane widoki | **NOT RUN** na kopiach (pokryte syntetycznie w Task 017: LIB-UI-01…10) |
| Aktualizacja po pojawieniu się pliku wynikowego | **PASS** — nowy klip widoczny po ≈ 4,3 s od końca kopiowania (S3) oraz wynik eksportu w ≈ 40 ms po sprawdzeniu (S11b) |

Koszt: pamięć prywatna okna ≈ 754 MiB podczas indeksowania i miniatur, ≈ 487 MiB po 5 s bezczynności; odczyty logiczne 107,6 MiB (start); uchwyty 1536 → 1356. **Granica:** to test **pięciu** plików; **nie** wnioskujemy o bibliotece z tysiącami rzeczywistych klipów (osobno: syntetyczne LIB-VIEW-05, 50 000 rekordów).

## E. Odtwarzanie i seek (REAL-PLY-01)

Częściowo zweryfikowane **w prawdziwym oknie** (przepływ UX, zob. H): otwarcie klipu z biblioteki do edytora 2,2 s (z 0,9 s oczekiwania w skrypcie), podgląd połączony i odtwarzanie wyniku (zegar rośnie zgodnie z czasem rzeczywistym: 0,998 × w zakresie 1; po końcu zakresu 1 przeskok 57,7 → 245,5 s do zakresu 2, S6c-ponownie), odtworzenie wyniku eksportu (zegar 0:00 → 0:06 po ≈ 7 s skryptu), użycie GPU okna podczas odtwarzania wyniku 49 %, VRAM 293 MiB. **NOT RUN / nieprzeprowadzone na R01–R05 w tym zadaniu:** czas do pierwszej klatki, dokładny vs szybki seek na prawdziwych klipach, seek do początku/środka/końca, zmiana klipu bez zamykania odtwarzacza, niezależne wyciszenie/solo na prawdziwych ścieżkach przez rzeczywisty endpoint, czytelność informacji o formacie. Powód: budżet i brak narzędzia pomiarowego odtwarzacza gotowego dla prawdziwych klipów w oknie; poprzednie dowody (PLY-01…14, Task 011–012) dotyczą materiału syntetycznego i 5 klipów GG bez dźwięku. Nie przypisujemy PASS.
Użyto rzeczywistego urządzenia audio w przebiegu okna R01 (kilka sekund podglądu i wyniku, głośność systemowa nietknięta).

## F. Ścieżki audio i synchronizacja (REAL-AUD-01, L-118)

Niezależny pomiar: dekoder FFmpeg (LGPL, nie odtwarzacz MomentForge), korelacja krzyżowa mono 8 kHz, ±120 ms, rozdzielczość 0,125 ms; kryterium PASS: |opóźnienie| ≤ 2 ms **i** szczyt znormalizowany ≥ 0,9, tylko dla ścieżek z sygnałem (RMS > −60 dBFS w oknie); inaczej **NIEROZSTRZYGNIĘTE** (nie PASS). Uwzględnia cięcia (okna źródła i wyniku wyrównane wg planu), gain 1, kodowanie AAC (opóźnienie kodera zawarte w dekodowaniu).

| Przypadek | Ścieżki z sygnałem: opóźnienie / szczyt | Nierozstrzygnięte |
|---|---|---|
| Zapis dokładny R01 (60 FPS, 2 zakresy, 2 okna po 20 s) | ścieżka 1: 0,0 / 0,0 ms; szczyt 0,999 | ścieżki 2 i 3 (cisza w źródle) |
| Zapis dokładny R03 (2 zakresy) | wszystkie 3: 0,0 i 0,5 ms (okno 1 / 2); szczyt ≥ 0,9987 | — |
| Eksport R04 (limit 25 MB, osobne) | 3/3: 0,0 ms; szczyt ≥ 0,999 | — |
| Eksport R02 (jakość, 20 s) | 2/3: 0,0 ms | ścieżka 2 (cisza w oknie) |
| Eksport R03 (limit 25 MB, bez ścieżki 3) | 2/2: 0,0 ms | — |
| Eksport R01 (miks do jednej ścieżki) | **NOT RUN** (miks vs ścieżki źródłowe nie mierzony) | — |

Uwaga o konwencji (znaleziona w próbnym przebiegu, nie defekt produktu): eksport zaczyna się od pierwszej klatki wideo; w R04 wideo startuje 22 ms po audio, więc porównanie okien od t = 0 daje pozorne −22 ms; kryteria przyjęły początek nośnika = pierwszy PTS wideo (zapisano w nagłówku skryptu przed przebiegiem oficjalnym). **L-118 (ograniczenie walidatora produkcyjnego) pozostaje otwarte;** niniejszy niezależny pomiar nie zastępuje walidatora i dotyczy 5 klipów jednego źródła. Zgodne PTS i liczba pakietów nie były traktowane jako dowód synchronizacji.

## G. Miniatury, waveformy, oś czasu (REAL-TL-01)

Na R01 w prawdziwym oknie: pierwsze elementy widoczne po **2,1 s**, komplet po **4,0 s** od otwarcia edytora (liczenie pikseli miniatur 5258 i waveformu 2839 — test **obecności**, nie poprawności); poprzedni pomiar na R05: 2,1 s. Zgodność miniatur z obszarami osi, zoom/przewijanie, szybkie przełączanie filmów, anulowanie nieaktualnej pracy i zwalnianie zasobów: **NOT RUN** na prawdziwych klipach (pokryte syntetycznie: EDT-THUMB-01/02, EDT-WAVE). Generowanie nie zablokowało edytora w przebiegu (kolejne kroki wykonywały się bez opóźnień), brak pomiaru opóźnień klatek. Dokładności cięcia nie wnioskowano z miniatur.

## H. Edycja wielu zakresów i autosave (REAL-EDIT-01 / REAL-UX-01), R01 (302 s), zamrożony `task018-g1`

| Krok | Wynik |
|---|---|
| S3 nowy klip pojawia się bez skanowania | PASS, 4,3 s po końcu kopiowania |
| S4 edytor otwarty | PASS, 2,2 s |
| S5 miniatury i waveformy | PASS (zob. G) |
| **S6** pierwsza i ostatnia minuta myszą (suma ≈ 120 s ± 3 s) | **FAIL (historyczny, zachowany):** zakresy #1 0:07,08–0:59,93 i #2 4:07,53–5:00,38, suma **105,7 s** (oczekiwane 120 ± 3 s) |
| S6b cofnij/ponów | PASS (1 → 2 zakresy, te same teksty) |
| **S6c** podgląd połączony — zegar rośnie | **FAIL (historyczny, zachowany):** zegar 5:00,3 → 5:00,3 po 4 s |
| S7 zmiana ustawienia ścieżki (wyciszenie) | PASS |
| S8 zabicie procesu, S9 oferta wznowienia, S10 odzyskanie | PASS — te same zakresy i ustawienia (autosave) |
| S11 eksport z limitem 100 MB | PASS (96 655 837 B) — zob. J |
| S11b wynik w bibliotece (watcher), S12 otwarcie i odtworzenie wyniku, S12b dekodowanie poza programem | PASS (czas wyniku 105,716 s = pokazana suma 105,7 s; 3 ścieżki audio AAC) |
| S13 integralność kopii | PASS |

**Rozliczenie S6 i S6c (przyczyna ustalona; testy powtórzone na tym samym zamrożonym buildzie, generacje `task018-g1b`, `task018-g1c`; hipotezy zapisane przed uruchomieniem):**
- **S6 — HIPOTEZA POTWIERDZONA: przyczyna = zachowanie aplikacji wzmocnione zbyt grubymi krokami automatyzacji.** W `editor_ui.rs` nowy zakres zaczyna się w pozycji wskaźnika w chwili **rozpoznania przeciągnięcia** (`drag_started` + `interact_pointer_pos`), a nie w punkcie wciśnięcia przycisku. Oś 800 px = 0,378 s/px; wciśnięcie na +4 px = 1,5 s; gruby przebieg (jak w oficjalnym) → początek 7,08 s (**14,8 px** po wciśnięciu); drobny przebieg (1 px na krok) → 4,43 s (**7,7 px**, ≈ próg przeciągnięcia egui). Z drobnym przeciąganiem dwa zakresy: #1 4,43–60,30 s, #2 244,52–301,13 s (suma 112,5 s, więc koniec w granicach ≈ 4 px od brzegu; nadal poniżej 120 s ± 3 — **kryterium nie osłabiono**, wynik oficjalny pozostaje FAIL). Wniosek produktowy **P2**: początek zakresu odbiega od punktu kliknięcia o próg przeciągnięcia (przy 5-minutowym klipie ≈ 2–3 s); użytkownik może poprawić uchwytami; sugerowana poprawka (kotwica = `press_origin`) — **nie wprowadzona** (poza zakresem walidacji).
- **S6c — przyczyna: stan odtwarzacza + automatyzacja, nie błąd podglądu.** Po narysowaniu drugiego zakresu głowica odtwarzania stoi na końcu klipu (przewijanie podczas rysowania); „Odtwarzaj” na końcu **nie restartuje** (zegar bez zmian: 5:01,1 → 5:01,1) — zachowanie aplikacji (**P2**: brak powrotu na początek po naciśnięciu Odtwarzaj na końcu); w poprawnym stanie (Stop = głowica na 0:00; Odtwarzaj) **podgląd połączony działa:** start od początku zakresu 1 (4,4 s), zegar 0,998 × czas rzeczywisty (mierzone co 3,6 s przez 53 s), przeskok z 57,7 do 245,5 s (pominięta środkowa część), dalej 1× czas rzeczywisty (H-PREVIEW CONFIRMED). Pierwsza próba kliknięcia linijki osi czasu nie przesunęła głowicy (automatyzacja — nie wykorzystano).

## I. Zapis szybki i dokładny (REAL-FAST-01, REAL-EXACT-01)

**Zapis szybki** (kopiowanie pakietów; nowy plik; oryginał nietknięty):

| Przypadek | Wynik |
|---|---|
| FAST-A R01, zakresy wyrównane do klatek kluczowych (0–60 s, 241,667–302,05 s) | **PASS**: 10,1 s, 231 147 987 B (źródło 428 693 885 B), 7223 klatki = plan, **pakiety wideo (3600 + 3623) i audio (3 × (2813 + 2830)) bajt w bajt identyczne** (SHA-256 pakietów), dekodowanie bez błędów, kontener/kodeki/liczba i nazwy ścieżek zachowane; pominięte przez narzędzie (zgłoszone w wyniku): znaczniki producenta, `encoder`, marki kontenera |
| FAST-B R01, zakres 242,0 s (niewyrównany) **bez zgody na cięcie niedokładne** | **PASS (bezpieczna odmowa):** kod 1, brak pliku, komunikat „cięcie nie jest dokładne” oraz plan różnic (20 klatek wcześniej); **brak automatycznego ponownego kodowania** |
| FAST-C to samo **ze zgodą** | **PASS**: plik zapisany; rzeczywisty pierwszy obraz 333 ms (20 klatek) wcześniej niż wybrano — dokładnie jak zapowiedział plan; pakiety identyczne |
| FAST-D R03 (2 zakresy wyrównane, 30 FPS) | **PASS**: 3,7 s, 17,4 MB (źródło 63,5 MB), 1800 klatek, pakiety identyczne |
| FAST-E R05 (1 ścieżka, ze zgodą) | **PASS**: 2,8 s, 321 klatek, wcześniejszy start o 30/20 klatek (rzadkie klatki kluczowe), pakiety identyczne |
Zachowanie niezależnych ścieżek: tak (liczba i kolejność). Granica: audio przy cięciu jest o 8–19 ms szersze niż wideo (pakiety nie są cięte) — plan to podaje.

**Zapis dokładny** (przekodowanie H.264 NVENC + AAC; dwa rozłączne zakresy):

| Przypadek | Wynik |
|---|---|
| EXACT-A R01 (0–60 s i 242–302,05 s) | **PASS**: 44,4 s (koder 31,2 s), **369 269 464 B**, **7203 klatki = plan**, dekodowanie bez błędów; pierwsze 5 s każdego zakresu i ostatnie 4,5 s zgodne ze źródłem (16×9 luma, średnia różnica ≤ 0,11, najlepsze przesunięcie 0 klatek), kontrola negatywna (źródło za cięciem) 16,4 — pominięta część naprawdę pominięta; pierwszy PTS 0 |
| EXACT-B R03 (0–20 s i 160–180 s) | **PASS**: 8,8 s, 22,6 MB, 1200 klatek, różnica ≤ 0,08, kontrola negatywna 7,07 |
Porównanie klatek: sygnatury luma zdekodowane niezależnie, **podobieństwo, nie równość** (stratne kodowanie; nie porównywano hashy klatek). **Poprawka kryterium przed oficjalnym przebiegiem:** stała próg kontroli negatywnej 10 (zależna od treści) zawiodła w próbnym przebiegu na nagraniu o małym ruchu (R03: 7,07); zastąpiono ją `max(2,0; 10 × największa różnica okien dopasowanych)` i zapisano w nagłówku skryptu; w oficjalnym przebiegu kryterium nie zmieniano.
**Różnica rozmiaru 369 MB vs 231 MB (R01, te same zakresy):** zapis szybki kopiuje pakiety źródłowe (11,35 Mb/s średnio), zapis dokładny przekodowuje domyślnym profilem jakościowym NVENC (docelowa jakość 21, do 40 Mb/s) — plik większy o ≈ 60 %. **Większy plik nie oznacza wyższej jakości:** wobec źródła (pierwsze 10 s, FFmpeg) przekodowanie ma PSNR **46,0 dB** i SSIM **0,989**, a kopia pakietów jest identyczna (PSNR ∞, SSIM 1,0). Przekodowanie nie może przewyższyć źródła; większy rozmiar to koszt domyślnego profilu (**P2**, kandydat do dyskusji o domyślnym profilu zapisu dokładnego). Nie porównywano jakości różnych koderów po rozmiarze pliku.

## J. Eksport z limitem rozmiaru (REAL-EXP-01)

Limit liczony w bajtach z rzeczywistego pliku (25 MB = 25 000 000 B).

| Przypadek | Wynik |
|---|---|
| EXP-A R04, całość 18 s, limit 25 MB, 3 ścieżki osobno | **PASS**: **22 815 967 B**, 539 klatek = plan, 1920×1080 i 30 FPS jak w źródle (bez cichej zmiany), 10 313 kb/s wideo, 1 próba, 8,7 s; dekodowanie bez błędów; audio 3/3 opóźnienie 0 ms |
| EXP-B R02, 20 s, preset „jakość” | **PASS**: 54 855 791 B, 600 klatek, 14,8 s, różnica 0,33 |
| EXP-C R01, 30 s, limit 25 MB, miks do jednej ścieżki | **PASS** rozmiaru/dekodowania: 22 625 955 B, 1800 klatek 60 FPS, jedna ścieżka audio, 6298 kb/s; synchronizacja miksu **NOT RUN** |
| EXP-D R04, limit 1 MB (nieosiągalny) | **PASS (bezpieczna odmowa):** kod 1, brak pliku; komunikat: same ścieżki audio i kontener potrzebują 1 120 108 B, a limit to 1 000 000 B („zwiększ limit, skróć film, obniż bitrate audio lub wyłącz ścieżki”) |
| EXP-E R03, 30 s, limit 25 MB, bez ścieżki 3 | **PASS**: 24 410 884 B, 900 klatek, 2 ścieżki, opóźnienie 0 ms |
| UI: eksport 100 MB z okna (R01, 2 zakresy, ścieżka 2 wyciszona) | **PASS**: 96 655 837 B, 70,5 s, wynik w bibliotece (watcher), otwarty i odtworzony, dekodowanie bez błędów |
Przypadek 10/25 MB z okna na R01 nie był wykonany (zakres 2 min wymagałby ≈ 1 Mb/s wideo; limit 25 MB sprawdzono w CLI na odpowiednio krótkich zaznaczeniach). Brak cichego obniżenia FPS/rozdzielczości w żadnym przypadku.

## K. Wydajność i zwalnianie zasobów (REAL-RES-01)

Przepływ na R01 w oknie (jeden proces okna + proces pomocniczy tylko podczas zapisu/eksportu); odczyty **logiczne** (nie fizyczne dyski), VRAM = pamięć dedykowana procesu okna.

| Punkt | Pamięć prywatna okna | Working set | Uchwyty | Wątki | VRAM |
|---|---|---|---|---|---|
| bezczynność, pusta biblioteka | 473 MiB | 274 MiB | 1183 | 56 | 279 MiB |
| klip zaindeksowany | 478 | 279 | 1261 | 60 | 283 |
| edytor otwarty | 824 | 456 | 1732 | 73 | 285 |
| miniatury i waveformy gotowe | 744 | 463 | 1791 | 81 | 285 |
| dwa zakresy narysowane | 680 | 402 | 1793 | 83 | 285 |
| podgląd odtwarzany | 681 | 403 | 1789 | 79 | 285 (GPU 1,6 %) |
| po odzyskaniu (nowy proces + pomocniczy) | 736 (drzewo 781) | 441 | 2449 | 130 | 293 |
| eksport zakończony | 775 | 475 | 1847 | 66 | 293 |
| wynik odtwarzany | 884 | 547 | 1866 | 74 | 293 (GPU 49 %) |
| po zamknięciu edytora/odtwarzacza: +1 s / +5 s / +15 s | 758 / 707 / **648** | 459 / 459 / 400 | 1704 / 1702 / 1686 | 66 / 65 / 57 | 293 |

Łącznie odczyty logiczne 1257 MiB w całym przepływie (R01 409 MiB; edytor 190 MiB przy otwarciu); CPU okna ≈ 9,7 s (eksport 2,8 s). **Szczyt podczas eksportu: ≈ 1,5 GiB pamięci prywatnej drzewa procesów (1506 MiB, 2 procesy; próbkowanie co 1,5 s)** — wzrost o ≈ 750 MiB ponad stan przed eksportem (okno ≈ 750 MiB); w tym przebiegu i w próbnym na R05 (1443 MiB) szczyt był podobny, więc nie zależy od długości klipu. **Nie zbadano**, który komponent (dekoder walidacji, koder, bufory) odpowiada za wzrost — **P1, do diagnostyki**. Czas odzyskania: po zamknięciu pamięć okna spadła do 648 MiB w 15 s (stan początkowy 473 MiB; różnica +175 MiB), uchwyty i wątki nie wróciły całkowicie (1686 vs 1183; 57 vs 56). To nie jest dowód wycieku ani jego braku (zob. L).
Rozróżnienie: okno aplikacji (kolumny wyżej) vs drzewo procesów (okno + `mf-mediahelper`); GPU: tylko użycie procesu okna.

### L-130 — cykle otwórz/zamknij jednego klipu (R03; zamrożony `task018-g1`; skrypt `task017v-mem-diag.ps1`; kryteria bez zmian)

- Przebieg 1 (3 rozgrzewka + 10 cykli): nachylenie **2,8 MiB/cykl**, średnia pierwszej/ostatniej trzeciny 637,4 / 656,8 MiB → werdykt **UNBOUNDED-GROWTH-SUSPECTED** (progi: > 2,0 MiB/cykl i > +10 MiB); uchwyty i wątki stabilne; zero procesów pomocniczych po cyklach. Krzywa ma skok o ≈ 30 MiB w cyklach 1–3 i plateau ≈ 652–658 MiB (nie jest monotoniczna), ale kryterium formalnie oznacza podejrzenie.
- Przebieg 2 (5 rozgrzewek + 30 cykli, po rozbilansowaniu budżetu — amendment_2): nachylenie **1,1 MiB/cykl**, średnie pierwszej/ostatniej trzeciny 646,4 / 669,7 MiB (**+23,3 MiB**), uchwyty −1, wątki −2, 0 procesów pomocniczych po cyklach, oryginał niezmieniony → werdykt **INCONCLUSIVE** (nachylenie poniżej progu 2,0 MiB/cykl, przyrost powyżej 10 MiB). Krzywa jest piłokształtna (626–682 MiB) z łagodnym trendem wzrostowym. Razem z przebiegiem 1 nie pozwala ani potwierdzić, ani wykluczyć nieograniczonego wzrostu — wniosek: L-130 pozostaje **otwarte (P1)**, zalecany dłuższy pomiar z profilowaniem (L-130a).
Historyczny UX-RES-01 FAIL i jego progi są zachowane; ten pomiar jest diagnostyką, nie bramką. Krótki pomiar nie dowodzi braku wycieku, a podejrzenie nie dowodzi wycieku.

## L. Znalezione defekty i obserwacje

**P0:** brak (żadnego uszkodzenia danych, błędnego cięcia ani niepoprawnego pliku; żadna ścieżka nie została przerwana).

| Id | Klasa | Opis | Dowód / uwagi |
|---|---|---|---|
| L-135 | P1 | Szczyt ≈ 1,5 GiB pamięci prywatnej drzewa procesów podczas eksportu (okno ≈ 0,75 GiB + proces pomocniczy), niezależny od długości klipu; źródło wzrostu nieustalone | K; kandydat do zadania diagnostycznego (nie przebudowa renderera/dekoderów) |
| L-130a | P1 (otwarte) | Cykle otwórz/zamknij na R03: 10 cykli UNBOUNDED-GROWTH-SUSPECTED, 30 cykli INCONCLUSIVE (1,1 MiB/cykl, +23 MiB); uchwyty/wątki stabilne | K |
| L-136 | P2 | Początek nowego zakresu = pozycja w chwili rozpoznania przeciągnięcia (≈ próg egui, 2–3 s na 5-min klipie); kotwica `press_origin` dałaby oczekiwane zachowanie | H, S6 rozliczone |
| L-137 | P2 | „Odtwarzaj” na końcu klipu/ostatniego zakresu nie wraca na początek | H, S6c rozliczone |
| L-138 | P2 | Zapis dokładny domyślnym profilem daje plik ≈ 60 % większy niż kopia pakietów (PSNR 46 dB wobec źródła); rozważyć domyślny profil/ostrzeżenie o rozmiarze | I |
| L-139 | informacja (NOT RUN) | Zakres niepokryty walidacją: HEVC/Main10/HDR, VFR, 4K, godzinne nagrania, inne kontenery, seek/pierwsza klatka na prawdziwych klipach, solo/wyciszenie na endpoint, synchronizacja miksu, sortowanie/zapisane widoki na kopiach, ocena człowieka | Q |
| — | P2 / informacja | Zapis szybki pomija znaczniki producenta i `encoder` (zgłaszane w wyniku narzędzia; czy okno to pokazuje — nie sprawdzono) | I |

Ograniczenia pomiarowe do zachowania: drobne różnice 0,5 ms w zapisie dokładnym R03 (okno 2) mieszczą się w kryterium ±2 ms; kryterium „piksele miniatur” to heurystyka obecności; sortowanie/ulubione/zapisane widoki na kopiach NOT RUN; klatki pierwsza/ostatnia zweryfikowano przez dopasowanie sygnatur, nie przez identyfikatory klatek.

## M. Bramki, generacje i dokładny budżet

**Bramki jakości na ostatecznym drzewie (kody wyjścia sprawdzone, nie „wydaje się”):**

| Kontrola | Wynik |
|---|---|
| `quality.ps1 -Mode full -Strict`, przebieg 1 | **FAIL (zachowany):** Q-06 clippy (`build.rs`: `manual_is_multiple_of`, mój nowy plik) i Q-19 (kolizja wielkości liter `$okR`/`$okr` w `task018-real-ux.ps1`; zmienne w różnych fazach skryptu, bez wpływu na wyniki; `perf-results/task018/gate-quality-run1-FAIL.log`) |
| `quality.ps1 -Mode full -Strict`, przebieg 2 (po poprawkach `build.rs` i nazwy zmiennej) | **PASS 18, FAIL 0, BLOCKED 0, N/A 2** (Q-16, Q-18 nie należą do trybu `full`); Q-01/02 dokumentacja, Q-03 logo, Q-05 rustfmt, Q-06 clippy, Q-07/Q-10 testy 618/618 (debug i release), Q-11 unsafe 475 miejsc udokumentowanych, Q-12/13/14 zależności/audyt/deny, Q-19 skrypty, Q-20 brak Actions (`gate-quality-run2-PASS.log`) |
| `test-gates.ps1` | **PASS: 87 przypadków negatywnych, 0 niezgodnych z oczekiwaniem** |
| `check-no-workflows.ps1` | PASS |
| `freeze-measurement.ps1 -Action Check` | **PASS** — 128 artefaktów w 33 generacjach identyczne |
| `task018-verify-branding.ps1` (generacja `task018-g4`) | **PASS** B1–B5 (przebiegi g2 i g3 zachowane: B4c FAIL — niekalibrowana heurystyka „piksele pomarańczowe ≥ 3” dała 2; zastąpiona dopasowaniem wzorca ikony w pasku tytułu, różnica 0,8 wobec 103,3 dla kontroli; zmiana kryterium po pierwszym wyniku zapisana w nagłówku skryptu) |
| `task018-real-validate.ps1 -Stage safe-end` | **PASS** (6/6): 5 kopii i 5 źródeł zgodne z SHA-256 sprzed testów, atrybuty bez zmian, 0 plików zmodyfikowanych w folderze źródłowym |
| Migawka końcowa `chk-task018-final-20261207` | utworzona dokładna migawka drzewa (423 pliki, 7,0 MiB, skrót zawartości `b039d679d72f`, baza `0b20bed`; bez prywatnych danych — `perf-results/` jest ignorowany); `mf-store.ps1 -Action Verify` **PASS**, `-Action DiffLive` w chwili utworzenia: **identyczne**. Jedyna późniejsza zmiana w drzewie to wpisanie tego wiersza (placeholder → opis migawki) w niniejszym raporcie, więc kolejny `DiffLive` pokaże dokładnie jeden różniący się plik (ten raport) |
| `check-publication.ps1` | **NOT RUN** — Task 018 nie jest publikowany przed przeglądem koordynatora; mechanizm dostosowania do D-109: L-134 |

**Generacje zamrożone (nigdy nie nadpisywane):** `task018-g1` (oficjalne przebiegi CLI i okna), `g1b`/`g1c` (rozliczenie S6/S6c, te same pliki binarne co g1), `g2` (pierwsza kompilacja z ikoną), `g3` (kompilacja po poprawce clippy w `build.rs`), `g4` (te same binaria co g3 + poprawiony skrypt kontroli ikony i skrypt UX), `g5` (te same binaria; skrypt `safe-end` bez zapisanej w kodzie ścieżki folderu źródłowego — usunięto ją z repozytorium ze względu na prywatność, folder jest teraz brany z prywatnej mapy korpusu; powtórzony `safe-end` 6/6 PASS oraz demo `-SelfCheck` na `g5`; **to g5 jest generacją ostateczną dla komendy demo**). **Wyniki wydajnościowe (K) i walidacja (E–J) dotyczą `g1` (bez ikony, tytuł „Faza 03-A”); ikona i tytuł zostały dodane później w osobnej kompilacji (`g3/g4`) i objęte wyłącznie kontrolą ikony oraz bramkami — dodanie zasobu ikony nie zmieniało kodu przetwarzania mediów, lecz formalnie pomiary K nie były powtórzone na `g4`.**

**Budżet (95 min = 5700 s; limity: safety 300, real 1200, ui 1200, diag 900, build 2100):** zużycie według rejestru `perf-results/task018/budget/ledger.jsonl` (łącznie 3973 s ≈ 66 min): safety 90 s, real 843 s, ui 1035 s, diag 688 s, build+bramki 1317 s. Zmiany limitów zapisane przed operacjami: `amendment_1` (+300 s ui, razem 95 min), `amendment_2` (real 1500 → 1200, diag 600 → 900 na dłuższy pomiar L-130; pula funkcjonalna 3600 s bez zmian). **Odchylenie zachowane:** oficjalny przebieg fazy Edit (178 s) zaksięgowano w `diag` przed amendment_1 (zamiast `ui`); próbne przebiegi UI zużyły ≈ 600 s budżetu ui (pierwszy przebieg Edit zawiesił się > 400 s z nieustaloną przyczyną i został zatrzymany). **Nie zmieściło się w budżecie / nie wykonano:** pełne powtórzenie pomiarów K na `g4`; dalsze cykle L-130 z profilowaniem; seek/pierwsza klatka na prawdziwych klipach; test paska zadań z realnym przyciskiem (UIA go nie udostępnia).

## N. Jedna zweryfikowana komenda uruchomienia demo (na prywatnych kopiach, izolowana baza)

Zweryfikowana komenda (samokontrola `-SelfCheck`: okno żyje po 8 s, tytuł „MomentForge — Biblioteka i edytor”, brak procesów po teście; skrypt sprawdza skróty wszystkich zamrożonych plików generacji, tworzy kopie demonstracyjne zweryfikowane SHA-256 względem korpusu i uruchamia **zamrożony** `mf-library.exe` z izolowaną bazą w `perf-results/task018/private/demo/data`; biblioteka właściciela nie jest używana):

```powershell
pwsh -File scripts/task018-launch-real-demo.ps1 -Generation task018-g5
```

Zawartość: 5 prywatnych kopii (R01…R05) w katalogu ignorowanym przez Git. Zamknięcie okna kończy proces. Okno demonstruje również oficjalną ikonę i nowy tytuł. Zapisy z okna trafiają do `perf-results/task018/private/demo/clips` (kopie), nie do folderu oryginałów.

## O. Lista kontrolna dla właściciela (OCZEKUJE NA WYKONANIE — nie wymyślono odpowiedzi; automatyzacja okna nie jest oceną wygody)

1. Czy biblioteka jest wygodna? 2. Czy szybko znajdujesz interesujący film? 3. Czy odtwarzanie jest płynne (w tym 60 FPS, R01)? 4. Czy łatwo zaznaczyć kilka fragmentów (zwłaszcza początek i koniec; zob. L-136)? 5. Czy miniatury i waveformy są czytelne? 6. Czy niezależne ścieżki sterujesz wygodnie (R01–R04 mają 3 ścieżki: Game/Chat/Mic)? 7. Czy szybki zapis jest zrozumiały (plan różnic, odmowa bez zgody)? 8. Czy eksport z limitem rozmiaru odpowiada potrzebom (25/50/100 MB)? 9. Czy odzyskiwanie edycji (zabij proces → „Wznów”) jest intuicyjne? 10. Co najbardziej przeszkadza w porównaniu ze SteelSeries Moments? Dodatkowo: czy nowa ikona (pasek tytułu, pasek zadań, Eksplorator) i tytuł „MomentForge — Biblioteka i edytor” są zgodne z oczekiwaniami?

## P. Rekomendowany zakres kolejnych prac (z faktycznych problemów)

1. Diagnostyka P1: szczyt pamięci eksportu (L-135) i wzrost w cyklach otwórz/zamknij (L-130) — pomiar komponentów (walidacja, koder, dekoder podglądu), bez przebudowy.
2. Drobne poprawki ergonomii P2: kotwica nowego zakresu (L-136), Odtwarzaj na końcu (L-137), domyślny profil/komunikat o rozmiarze zapisu dokładnego (L-138).
3. Uzupełnienie korpusu o przypadki niewykonane: HEVC/Main10/HDR, VFR, 4K, godzinne nagrania, inne kontenery — wymaga materiałów od właściciela; test odtwarzacza (czas pierwszej klatki, seek, solo/wyciszenie) na prawdziwych klipach.
4. Ocena właściciela (O) i dopiero potem decyzje o Phase 06 / Game Discovery.
5. Dostosowanie `check-publication.ps1` i testów do D-109 (L-134).

## Q. Funkcje: zweryfikowane / częściowe / niewykonane

- **Zweryfikowane** na prawdziwych nagraniach R01–R05: metadane i indeksowanie biblioteki, filtry tekstowy i „ulubione” (pusty zbiór), zapis szybki (identyczne pakiety, odmowa bez zgody), zapis dokładny (liczba klatek, podobieństwo, pominięcie fragmentu, synchronizacja ścieżek z sygnałem), eksport z limitem (bajty, odmowa nieosiągalnego limitu), autosave i odzyskiwanie, undo/redo, podgląd połączony (po rozliczeniu S6c), izolacja i integralność źródeł, oficjalna ikona i tytuł okna.
- **Częściowe:** rysowanie zakresów myszą (S6 FAIL zachowany; P2), synchronizacja (tylko ścieżki z sygnałem; miks NOT RUN), wydajność (jeden przepływ, jedna maszyna, krótkie serie), miniatury/waveformy (obecność, nie poprawność).
- **Niewykonane (NOT RUN):** HEVC/Main10/HDR/VFR/4K/godzinne źródła, sortowanie/zapisane widoki/ulubiony kafelek na kopiach, dokładność seeku i czas pierwszej klatki na prawdziwych klipach, solo/wyciszenie na prawdziwym endpoint, ocena człowieka (O), zrzut paska zadań (przycisk niedostępny w drzewie UI Automation; ikona sprawdzona przez `WM_GETICON`).

## R. Wdrożenie oficjalnej ikony i tytułu okna (REQ-BRAND-01, D-111)

Wykonane po oficjalnych pomiarach, w osobnej kompilacji (`task018-g3/g4`), bez ingerencji w `task018-g1`. Źródło: `assets/branding/Logo MomentForge.png` (SHA-256 `DCB6871F…DBD9` przed i po — PASS; plik nie był modyfikowany). Pochodne (`assets/branding/derived/`): ICO 16/24/32/48/64/128/256 px (wpisy PNG, kanał alfa, narożniki przezroczyste — PASS), RGBA 256×256; wyłącznie skalowanie i konwersja formatu, bez zmiany kolorów i proporcji. `build.rs` osadza ikonę w `mf-library.exe` (bez nowych zależności), `main.rs` ustawia ikonę okna i paska zadań oraz tytuł.
**Zweryfikowane w prawdziwym oknie** (pusta, izolowana biblioteka — żadnych prywatnych nagrań): tytuł „MomentForge — Biblioteka i edytor” (bez „Faza 03-A”); `WM_GETICON` duża (40 px) i mała (20 px) ikona = oficjalna ikona (różnica 0); ikona pliku w powłoce zgodna z wpisem 32 px (różnica 4,1; kontrola innej aplikacji 61,7); ikona widoczna w pasku tytułu okna (dopasowanie wzorca 0,8 wobec 103,3). **Przycisk paska zadań nie jest widoczny w drzewie UI Automation tego systemu, więc jego pikseli nie sprawdzano ani nie przechwytywano** (system rysuje na nim dużą ikonę okna, zweryfikowaną przez `WM_GETICON`). Przypięte aplikacje i ustawienia Windows nie były zmieniane; skrót przypięty wcześniej może pokazywać starą ikonę do ponownego przypięcia (zachowanie systemu).
**Obserwacja wizualna (właściciel do oceny):** przy 16–20 px czytelny jest tylko pomarańczowo-ciemny symbol, wordmark nie jest czytelny; ewentualny uproszczony wariant ikony wymaga decyzji właściciela (BRANDING §5).
