# Phase 05-B — Export Completion, Capability Verification & Publication (Task 016)

> Status: **w toku (lokalnie, niezacommitowane)**. Kryteria scenariuszy poniżej (§3) zostały zapisane **przed** pierwszym pomiarem oficjalnym; eksperymenty
> deweloperskie (zliczane w budżecie jako `dev`/`diag`) poprzedzały zapis i są opisane w §2. Statusy: wyłącznie PASS / FAIL / BLOCKED / NOT RUN / N/A.
> Dokument jest uzupełniany w trakcie zadania; sekcje „Wyniki” wypełnia się dopiero po oficjalnym przebiegu.

## 1. Decyzje wejściowe (koordynator / właściciel)

- Silnik eksportu z Task 015 zaakceptowany **w zakresie generacji `task015-g3`**; historyczny FAIL EXP-14 z g2 pozostaje udokumentowany; **brak deklaracji pełnej
  gotowości eksportu w głównym oknie**; przekroczenie budżetu w Task 015 i utrata rozróżnialności checkpointów nie są akceptowane (L-97, L-94, L-96).
- Faza 05-B: bez nagrywania, Instant Replay, smart renderingu, Game Discovery. Po fazie 05 priorytet: „Library & Editor UX — Practical Desktop Workflow”
  (tylko planowanie — `docs/ROADMAP.md`).
- Zgody właściciela (Task 016): snapshot checkpointu Task 015 + przygotowanie wspólnego zakresu publikacji (bez zgody na commit/push — ta wymaga interaktywnego
  `check-publication.ps1 -Action Approve`), Phase 05-B, istniejący FFmpeg LGPL i jego kodery, dane syntetyczne, kontrolowane procesy pomocnicze i testy
  awarii, automatyzacja **własnego** okna `mf-library` na syntetycznej bibliotece, budżet 40 + 35 min.

## 2. Eksperymenty deweloperskie (przed zapisem kryteriów oficjalnych; budżet: `formats`/`diag`)

| Co | Wynik | Wniosek |
| --- | --- | --- |
| Sonda kodera w wersji CLI: `h264_nvenc`, `hevc_nvenc`, `h264_mf` | kodują do MP4 i MKV; `hevc_mf` NIE startuje na tym komputerze („could not find any MFT”) | zależność od sprzętu → wykrywanie w czasie działania (§4) |
| Lista kodera w „LGPL” buildzie n8.1.3 | zawiera m.in. `libaom-av1`, `libsvtav1`, `av1_nvenc`, `libvpx-vp9`, `libopus`, `aac_mf` | stare teksty „ten build nie ma kodera AV1/Opus” były **nieprawdziwe**; zastąpione „niezweryfikowane w MomentForge” |
| Macierz 4 par (MP4/MKV × H.264/HEVC) × (jakość, limit 6 MB) przez `--experimental-capabilities` | 8/8 `ok`, pliki dekodują się bez błędów, 300 klatek, tagi `avc1`/`hvc1` w MP4 | kandydaci do tabeli; **potwierdzenie dopiero przez ścieżkę zwykłą** (EXP-FMT-01) |
| Tryby audio (osobne / miks / brak) | miks: 1 strumień z trzema tonami; brak: 0 strumieni po poprawce grafu (`anullsink`); osobne: 3 strumienie, każdy ze swoim tonem | poprawka grafu dla `AudioMode::None` |
| L-92 (diagnoza, §6) | patrz §6 | przyczyna: `interleave` nie ustala częstotliwości klatek strumienia |

## 3. Kryteria scenariuszy (zarejestrowane PRZED pomiarem oficjalnym)

Wspólne: dane wyłącznie syntetyczne (`perf-results/task013/media`, `task015/media`, `task016/media`); każdy plik wynikowy weryfikowany **niezależnym** `ffprobe`/`ffmpeg`
przypiętego buildu (nie samym edytorem); oficjalne przebiegi wyłącznie zamrożonymi binariami generacji `task016-g1` przez ścieżkę zwykłą (bez
`--experimental-capabilities`); wolne miejsce ≥ 25 GiB; brak sprawdzeń „po tytule okna”.

| ID | Co sprawdza | Kryterium PASS |
| --- | --- | --- |
| PUB-R03 | dokładny snapshot stanu; odtwarzalność | `mf-store -Action Verify` PASS; `test-store.ps1` wszystkie przypadki; Restore odtwarza oryginalny tekst skryptu; snapshot nie zawiera `target/`, nagrań, `library-data/` |
| FREEZE-R01 | zamrożenie generacji z kopiami skryptów/ewaluatorów/binariów | `test-freeze.ps1` (w tym brakujący skrypt, zmieniony skrypt, nadpisanie generacji) wszystkie PASS; `freeze-measurement -Action Check` PASS dla generacji z snapshotem |
| BUDGET-R01 | wspólny rejestr budżetu | `test-budget.ps1` wszystkie PASS; stan rejestru (`-Action Status`) zgodny z raportem końcowym |
| FFI-R02 | utwardzenie uruchomienia `mf-mediahelper` / ładowania bibliotek (L-95) | patrz §7: zmieniony/zastąpiony/nieobecny/dowiązanie-reparse helper → odmowa przed uruchomieniem, bez zawieszenia, z czytelnym błędem; poprawny zestaw artefaktów → uruchamia się |
| TIME-04 | L-92: czas trwania nagłówka vs PTS vs kontener | dla CFR (1, 3 zakresy, osobne pliki) `|stream_duration − span PTS| ≤ 1 ms`; liczba klatek dokładna; brak utraty klatek/przesunięcia audio (niezależny dekoder); VFR: opis + brak regresji liczby klatek |
| EXP-CAP-01 | tabela możliwości tylko z dowodem, rozstrzygana na tym komputerze | `caps`: wersja FFmpeg `n8.1.3*`; `h264_nvenc` i `hevc_nvenc` działają; dokładnie 4 pary (MP4/MKV × H.264/HEVC + AAC) „verified”, AV1/Opus/WebM-z-H.264 nie; żaden tekst nie twierdzi „brak kodera”; testy jednostkowe `resolve` (brak kodera, inny build) |
| EXP-FMT-01 | formaty przez ścieżkę zwykłą | dla każdej z 4 par × (jakość preferowana, limit): `ok`; kontener i kodek jak zażądano (bez cichej zmiany); dekodowanie bez błędów; klatki = oczekiwane; audio: liczba strumieni i długości ±1 klatka wideo; MP4+HEVC ma tag `hvc1`; GPU `VideoEncode` > 0 w ≥ 3 próbkach dla `h264_nvenc` i `hevc_nvenc` (dowód sprzętu); źródło HEVC / 10-bit / HDR → odmowa (N/A jako „niewspierane”, nie PASS) |
| EXP-SIZE-R | niezależna regresja limitu rozmiaru na NOWYCH danych | `reg1080p30` i `reg720_scene`, H.264 i HEVC, limity 5/10/25 MB: opublikowany plik **≤ limit** w każdym przypadku, ≤ 3 próby; limit nieosiągalny (300 KB dla 1080p/30 s): brak pliku, brak pozostałości, czytelne propozycje (niższa rozdzielczość/FPS, inny kodek, mniej ścieżek, wyższy limit); `--separate`: limit dotyczy KAŻDEGO pliku osobno (udokumentowane w komunikacie) |
| EXP-MIX-01 | tryby audio z rozróżnialnymi tonami | osobne: ton ścieżki k ≥ 12 dB nad każdym innym (pasmowo, niezależnie); miks: każdy z tonów w strumieniu miksu w granicach 6 dB, ton obcy ≥ 15 dB niżej; brak: 0 strumieni audio; 1/3/5 ścieżek (`--exclude`, `reg720_scene`, `film_5tracks`); przesunięcie 800 ms zachowane (ton 770 Hz cichy w pierwszych 0,8 s); głośny miks (3 spójne ścieżki, każda ze szczytem ok. −7 dBFS, suma ok. +2,5 dBFS): szczyt miksu < −0,1 dBFS, a pojedyncza ścieżka w trybie „osobne” zachowuje szczyt źródła ±1 dB (brak normalizacji i wzmocnienia); wyciszenie w podglądzie ≠ wyłączenie z eksportu |
| EXP-PRESET-01 | presety wypełniają formularz; nigdy nie podnoszą FPS/rozdzielczości | testy modelu: wszystkie 5 presetów + własne; plan eksportu dla źródła 720p30: szerokość/wysokość ≤ źródła i FPS ≤ źródła dla każdego presetu; przyciski 10/25/50/100 MB działają jak dotąd; brak presetów platform (brak oficjalnie zweryfikowanych, datowanych limitów) |
| EXP-QUEUE-01 | ograniczona kolejka eksportu | testy modelu: statusy pending/active/done/cancelled/failed; limit długości; dokładnie jedno aktywne kodowanie; anulowanie oczekującego i aktywnego; walidacja źródła przed startem (zniknięcie pliku → failed, bez plików tymczasowych); zamknięcie aplikacji bez osieroconych plików/procesów |
| EXP-UI-R | prawdziwa interakcja z oknem eksportu | patrz §9: sterowanie własnym oknem na syntetycznej bibliotece (UI Automation); inaczej NOT RUN + lista kontrolna |
| EXP-RES-R | koszty zasobów, metodyka | patrz §8: jednoczesne próbki drzewa procesów (private, working set, peak WS), VRAM dedykowana/współdzielona, CPU, GPU Video Encode, I/O, czas powrotu zasobów; bez sumowania maksimów z różnych chwil |
| EXP-SAFE-R | bezpieczeństwo pliku/źródła/wyniku | źródło niezmienione (SHA-256 przed/po); brak nadpisania istniejącego pliku wynikowego; anulowanie: brak plików tymczasowych i procesów; niedokończony plik nigdy opublikowany; nieosiągalny limit nie zostawia pliku |

### 3.1 Zmiany kryteriów EXP-03/06/09 w Task 015 (rozliczenie wymagane przez Task 016 §10)

Patrz `docs/phases/PHASE_05_A_EXPORT_ENGINE.md`; rozliczenie (kryterium pierwotne, nowe, powód, moment, wpływ) — §10 poniżej. Niezależna regresja EXP-SIZE-R na nowych
danych (§3) jest odpowiedzią na ryzyko dopasowania kryteriów do danych strojenia.

## 4. Model możliwości (Task 016 §11–§12)

- Tabela `Capabilities::builtin()` mówi, co **wykazano** na komputerze dowodowym i buildzie `n8.1.3`; nie jest obietnicą dla każdego GPU.
- `Capabilities::resolve(&Environment)` wycofuje wpisy kodera, którego nie ma w buildzie lub który nie startuje na tym komputerze (krótkie próbne kodowanie 0,1 s,
  limit 3 s na koder), oraz degraduje „verified” → „not verified” przy innej wersji FFmpeg niż dowodowa. Okno i narzędzie CLI używają tej samej ścieżki.
- Nie twierdzimy: Main10, HDR, AV1, WebM, Media Foundation HEVC (`hevc_mf` nie startuje tu), brak niejawnej konwersji HDR→SDR, brak cichej zmiany kodeka/kontenera.
- Zmiana tabeli wymaga nowej generacji pomiarowej i regresji ścieżki zwykłej (zasada Task 016 §11).

## 5. Presety, tryby audio, limit rozmiaru (Task 016 §13–§15)

- Presety: preferowana jakość, kompaktowy, 1080p60, 1080p30, 720p30, **własne** (ręczna zmiana formularza); presety tylko wypełniają formularz, eksport startuje wyłącznie
  przyciskiem; nigdy nie podnoszą FPS/rozdzielczości (plan przycina do źródła). Presety platform (Discord/…): **nie dodane** — brak oficjalnie zweryfikowanych, datowanych limitów.
- Audio: `AudioMode::{Separate (domyślnie), Mix, None}`; miks: każda ścieżka → `aformat` 48 kHz stereo fltp → `amix normalize=0` → `alimiter limit=0.95` (zapas ok. 0,45 dB na naddatek kodeka AAC) (bez normalizacji
  i automatycznego wzmocnienia; przesunięcia, wzmocnienia i wyciszenia z edycji zachowane); budżet rozmiaru liczy dokładnie istniejące strumienie.
- Limit rozmiaru: twardy limit w bajtach, mierzony na zamkniętym pliku; minimum kodera obserwowane w Task 015 nie jest traktowane jako uniwersalne — odmowa wynika z pomiaru, nie z
  tabeli; semantyka dla wielu plików: limit dotyczy **każdego pliku osobno**.

## 6. L-92 — czas trwania nagłówka vs PTS (Task 016 §16)

**Przyczyna (zweryfikowana niezależnym dekoderem i `ffprobe`):** po scaleniu zakresów filtrem `interleave` strumień obrazu nie ma własnej częstotliwości klatek;
koder (`h264_nvenc`, `hevc_nvenc`, `h264_mf`) nadaje wtedy ostatniemu pakietowi w kolejności dekodowania czas trwania kilku tyknięć (8/15360 s zamiast 512/15360 s),
a muksnier MP4 liczy z niego koniec ścieżki i listę edycji: 5,967 s przy 6,000 s obrazu (180 klatek, PTS ciągłe 0…5,9667, kroki równe, niezależny dekoder: 180 klatek).
Jeden zakres, `concat` i `fps=…:eof_action=pass` dają 6,000 s. Efekt: odtwarzacz honorujący listę edycji pokazuje ostatnią klatkę przez ułamek milisekundy zamiast 33 ms;
**żadna klatka nie ginie, audio się nie przesuwa**. Obecne także w zapisie dokładnym z Task 014.
**Poprawka (wspólna ścieżka `editor::exact::filter_graph`):** gdy źródło ma **dokładnie** równe odstępy klatek (w tyknięciach), po `interleave` dodawany jest
`fps=<num>/<den>:eof_action=pass` (etykieta częstotliwości; żadna klatka nie jest dodawana/usuwana/przesuwana — liczba klatek jest weryfikowana po zapisie). Dla VFR i źródeł
z czasami zaokrąglonymi do ms (nierówne odstępy) częstotliwość nie jest zgadywana; zachowanie bez zmian.
**Odrzucone eksperymenty:** `fps=…` z domyślnym `eof_action` (gubi jedną klatkę: 179), `setts` BSF (psuje kolejność PTS/DTS), `-enc_time_base 1:30` (liczba klatek OK, ale
koniec 5,9667 s), `settb`, `-r`.

## 7. Utwardzenie uruchamiania `mf-mediahelper` (L-95, Task 016 §18)

Wdrożone (`crates/editor/src/helperguard.rs`, `isolated.rs`, `proc-job`, `scripts/write-artifact-manifest.ps1`):

- **Zestaw artefaktów na build:** obok plików leży `mf-artifacts.txt` (`set: <id>` + `SHA256  nazwa` dla `mf-mediahelper.exe`, `mf-library.exe`, `mf-edittool.exe`);
  skrót zmienia się z każdym buildem, więc nie ma „jednego skrótu na zawsze”. Skrypt zapisujący manifest uruchamiają `launch-editor-demo.ps1` i `freeze-measurement.ps1`;
  po ręcznym `cargo build` trzeba go uruchomić ponownie (okno odmawia z czytelnym komunikatem — zachowanie zamierzone).
- **Tożsamość faktycznie uruchomionego pliku:** plik helpera jest otwierany raz z `FILE_SHARE_READ` (bez prawa zapisu dla innych), hashowany przez ten uchwyt i
  **trzymany otwarty** do końca życia `VerifiedHelper` — zamyka to okno TOCTOU między sprawdzeniem a uruchomieniem dla zapisu/podmiany pliku. Ścieżka musi być bezwzględna,
  bez składowych ze znacznikiem reparse point (dowiązania/junction), helper musi być wpisany w manifeście.
- **Katalog roboczy** helpera = katalog pliku (nie bieżący katalog użytkownika); biblioteki FFmpeg weryfikuje `verify_pinned` jak dotąd (przypięte skróty, jeden raz otwarte).
- **Niezmienione i jawnie nierozwiązane:** manifest to **powiązanie integralności z buildem, nie podpis**. Nie broni przed kimś, kto może zapisywać w katalogu aplikacji
  (może podmienić także manifest). Obiekt Job Object (kill-on-close, limity) **nie jest piaskownicą**; helper działa z uprawnieniami użytkownika, bez administratora.
  Pełne rozstrzygnięcie dopiero przy instalatorze (podpisane binaria, niezapisywalny katalog) — L-95 pozostaje otwarte w tej części.
- **Dowód:** testy `helperguard` (6), test integracyjny `a_verified_helper_launches_and_a_swapped_or_unlisted_one_never_does`, scenariusz FFI-R02 (§12).

## 8. Metodyka kosztów zasobów (EXP-RES-R, Task 016 §19–§20)

- Metodyka: jedno kodowanie ograniczone rozmiarem przez ścieżkę zwykłą (`mf-edittool export`); co 300 ms **w jednej chwili** odczyt całego drzewa procesów (potomkowie
  uruchomionego narzędzia): pamięć prywatna i working set **sumowane w obrębie próbki**, a maksimum brane z tych sum (`max_tree_*_same_instant`); osobno — dla porównania
  z Task 015 — suma szczytowych working setów poszczególnych procesów (`sum_of_per_process_peak_ws…`, **nie** z jednej chwili, zawyżona). VRAM dedykowana/współdzielona i
  GPU Video Encode z liczników systemu co 4. próbkę (odczyt ok. 0,7 s); CPU = suma czasu procesora procesów drzewa; I/O = suma odczytów i zapisów; czas powrotu = sekundy
  do powrotu wolnej pamięci fizycznej w granicę 5 % poziomu sprzed (limit 30 s).
- Wyniki (generacja `task016-g3`, §12): scenariusz EXP-14 z Task 015 (1080p60, 60 s, H.264, limit 25 MB): 22,8 s, szczyt drzewa 863 MiB pamięci prywatnej / 661 MiB working
  set w jednej chwili; suma szczytów procesów 1035 MiB (nie z jednej chwili); VRAM dedykowana do 207 MiB; GPU Video Encode niezerowy w 5 próbkach; CPU 78,9 s (346 % jednego rdzenia);
  I/O 363 MiB; wynik 23,4 MB (≤ 25 MB); procesów pozostawionych 0; powrót pamięci 0 s.
- **Porównanie z Task 015:** liczba „833 MiB” dotyczyła **jednego procesu kodującego** (szczyt), a nie drzewa; w jednej chwili drzewo osiąga 863 MiB prywatnej pamięci — rząd
  wielkości potwierdzony, ale to **inne wielkości**, nie powtórzenie. CPU 32,5 s (Task 015, proces kodujący) vs 78,9 s (drzewo): **różnicy nie wyjaśniono** (inne zakresy pomiaru;
  nie badano dalej) — nie wolno traktować jej jako regresji ani poprawy.
- **„19 MiB” (proces okna):** **NOT RUN** w tym zadaniu — scenariusz zasobów używa narzędzia CLI, nie okna; scenariusz UI nie mierzył pamięci okna. Liczba z Task 015 pozostaje
  historycznym pomiarem, bez ponownej weryfikacji.
- Pomiar na jednym komputerze; liczby nie są budżetem ani gwarancją.

## 9. Interakcja z oknem (EXP-UI-R, Task 016 §21–§22)

- Metoda: własne okno `mf-library` (zamrożone binaria g2/g3) na **syntetycznej** bibliotece w katalogu tymczasowym; UI Automation (`System.Windows.Automation`, funkcje
  `accesskit` eframe) do odczytu drzewa i `Invoke` przycisków, kliknięcia myszą (`SetCursorPos`/`mouse_event` z PowerShell, tylko współrzędne **własnego** okna) dla siatki
  i osi czasu (to panele `Custom`). Bez zmian w kodzie produktu pod testy, bez `unsafe`, bez nowych narzędzi; sprawdzenie „po tytule okna” nie jest zaliczeniem.
- Sprawdzone (PASS, zamrożone binaria g2): otwarcie edytora z klipu w siatce; dodanie 3 zakresów (łącznie 15 s); wybór presetu 720p30 (wypełnia formularz, **nie** uruchamia
  zapisu), MKV, HEVC + AAC, tryb „maks. rozmiar”, przycisk 25 MB, miks audio; okno potwierdzenia z faktycznymi parametrami (3 ścieżki audio, MKV, HEVC `hevc_nvenc`); eksport
  (pasek postępu widoczny, wynik: MKV/HEVC, 450 klatek, 1 strumień audio, dekodowanie bez błędów, oryginał bez zmian); anulowanie w trakcie (brak pliku i katalogu tymczasowego);
  kolejka (zlecenie dodane w trakcie trwania innego, oba wyniki obecne, status „gotowe”); sprzątanie (0 procesów, źródło identyczne).
- **Ograniczenia (jawne):** (a) listy rozwijane (rozdzielczość, FPS) nie są widoczne w drzewie dostępności — wybór rozdzielczości/FPS sprawdzono **przyciskami presetów**, nie
  ręcznie z listy; (b) krok „ponowne otwarcie wyniku w bibliotece i odtwarzaczu” jest **NOT RUN**: biblioteka pokazuje 2 klipy w widoku, lecz wybór nowej karty kliknięciem
  nie dał się potwierdzić odczytem szczegółów (karty to panel `Custom` bez nazw) — wynik zweryfikowano niezależnym `ffprobe`, nie przez okno; (c) przebieg UI nie mierzył pamięci okna.
- Skrypt `scripts/launch-editor-demo.ps1` zachowany (zapisuje też manifest zestawu artefaktów).

## 10. Rozliczenie zmian kryteriów EXP-03/06/09 oraz przekroczenia budżetu Task 015

**Zmiany kryteriów w Task 015** (opisane w L-96 (d); tu rozliczenie wg Task 016 §10):

| Kryterium | Pierwotne | Nowe | Powód | Moment | Skutek / ocena |
| --- | --- | --- | --- | --- | --- |
| EXP-03 | czas trwania strumienia z nagłówka = rozpiętość PTS ± 1 ms | rozpiętość prezentacji z pakietów (dwie wartości podawane) | próby deweloperskie pokazały, że nagłówek różni się o 1 klatkę (L-92) | **po** próbach deweloperskich, **przed** przebiegiem oficjalnym | zmiana osłabiała kryterium; w Task 016 **przywrócono ostre kryterium** (TIME-04) i naprawiono przyczynę (§6) |
| EXP-06 | wynik ≤ limit na wszystkich scenach | dodano scenę 720p30 i oczekiwany brak publikacji poniżej możliwości kodera | trudna scena 1080p60 nie schodzi poniżej ok. 1,6 Mbit/s (L-93) | po próbach dev., przed oficjalnym | zakres zawężony do „twardy limit nigdy nie przekroczony”; w Task 016 osobna **niezależna regresja** EXP-SIZE-R na nowych danych (reg1080p30, reg720_scene) bez dopasowywania do danych strojenia |
| EXP-09 | porównanie z faktycznym wynikiem | porównanie z planem (liczba klatek, zakresy) | plan jest źródłem prawdy dla dokładności klatek | po próbach dev., przed oficjalnym | dopuszczalne, ale wzmocnione niezależnym dekoderem w TIME-04 |

Wszystkie trzy zmiany zapadły po eksperymentach na tych samych danych; ryzyko dopasowania kryteriów do wyników zostało ograniczone przez nowe, niezależne scenariusze (TIME-04, EXP-SIZE-R na nowych danych).

**Przekroczenie budżetu w Task 015** — to **naruszenie procesu** (nie wynik techniczny): zadanie przekroczyło przyznany budżet czasu bez uprzedniej zgody (KNOWN_ISSUES L-97).
W Task 016 wprowadzono wspólny rejestr budżetu (`scripts/budget-ledger.ps1`, 14/14 testów), który **odmawia** uruchomienia po wyczerpaniu kategorii i zapisuje każde polecenie.

## 11. Budżet (rejestr: `perf-results/task016/budget/ledger.jsonl`)

Limity: bezpieczeństwo 300 s, formaty 1500 s, UI 600 s (pula funkcjonalna 2400 s), kompilacje + bramki 2100 s; pojedyncze polecenie ≤ 1200 s. Stan **końcowy** (rejestr, 65 wpisów): bezpieczeństwo 32 / 300 s, formaty 1295 / 1500 s, UI 496 / 600 s (pula funkcjonalna 1823 / 2400 s ≈ 30 min z 40 min); kompilacje + bramki 1709 / 2100 s (≈ 28,5 min z 35 min). Żadna kategoria ani pula nie została przekroczona. Poza rejestrem (niezliczone): niewielkie odczyty/edycje plików i oczekiwanie na polecenia w tle.
**Przesunięcie kategorii:** scenariusz zasobów (Resources) w przebiegu oficjalnym g3 rozliczono w kategorii `formats` (nie `ui`, której pozostało 104 s) — wewnątrz tej samej
puli funkcjonalnej, bez przekroczenia puli; przekroczeń limitów nie było. Próby deweloperskie UI (6 przebiegów) zużyły większość kategorii `ui`.

## 12. Wyniki oficjalne (generacje `task016-g2` i `task016-g3`)

**Generacje (każda z własnym katalogiem zamrożonych artefaktów i snapshotem `gen-<id>`; żadna nie została nadpisana):**
`task016-g1` — nieudana próba zamrożenia (błąd przekazania listy plików do skryptu manifestu; katalog `frozen-task016-g1` zostaje, **nie jest zarejestrowany** ani używany);
`task016-g2` — pierwszy oficjalny przebieg; `task016-g3` — te same binaria (SHA-256 identyczne ze g2, sprawdzone), **poprawiony ewaluator** (błędy skryptu, nie produktu).
Błędy ewaluatora wykryte w g2: Safety — kopie zamrożonych (tylko do odczytu) plików nie były zapisywalne (FAIL skryptu przy teście podmiany helpera); Formats — sonda długości
strumienia nie obsługiwała pakietów bez czasu trwania i plików bez audio („N/A”); Resources — jeden scenariusz zamiast porównywalnego z Task 015. Wyniki g2 tych grup zostają
jako historia. Grupy Caps, Preset, Mix, Size i UI **nie zmieniły się merytorycznie** między g2 i g3 i **nie były powtarzane** (budżet); ich wyniki oficjalne pochodzą z g2
(te same binaria; w g3 zmieniono wyłącznie kod Safety, sondy strumieni i Resources).

| Scenariusz | Generacja | Status | Dowód (skrót) |
| --- | --- | --- | --- |
| EXP-CAP-01 | g2 | PASS | `n8.1.3`; działają `h264_nvenc`, `hevc_nvenc`, `h264_mf`; 4 pary zweryfikowane; WebM+H.264 niewspierane; brak twierdzeń „brak kodera” |
| EXP-PRESET-01 | g2 | PASS | 5 presetów → plan nie podnosi FPS/rozdzielczości (źródło 720p30); limit 25 MB → 25 000 000 B |
| EXP-FMT-01 | g3 | PASS | 8/8 (MP4/MKV × H.264/HEVC × jakość/limit): 300 klatek, 3 strumienie audio, tagi `avc1`/`hvc1`; sprzęt: GPU Video Encode niezerowy (H.264: 4, HEVC: 3 próbki); źródło HEVC odmówione |
| TIME-04 | g3 | PASS | 1/3/5 zakresów × H.264/HEVC: długość strumienia = rozpiętość PTS; niezależny dekoder: 180 obrazów, maks. odstęp 0,0333 s; VFR: opis, bez regresji liczby klatek |
| EXP-SIZE-R | g2 | PASS | limit twardy nigdy nie przekroczony; 11 z 12 przypadków osiągnięto w ≤ 2 próbach; 1080p H.264 5 MB nieosiągalny → brak pliku, czytelna odmowa (po 2 próbach); 0,3 MB: brak pliku, propozycje; `--separate`: 2,93/2,92 MB przy limicie 3 MB każdy |
| EXP-MIX-01 | g2 | PASS | osobne: marginesy 19,9/15,5/16,1 dB; miks: rozrzut 0,5 dB; brak: 0 strumieni; 1/3/5 ścieżek; offset zachowany; wyciszenie w podglądzie ≠ wykluczenie z eksportu; limiter: szczyt −0,16 dBFS, pojedyncza ścieżka bez zmian (−6,98 vs −7,03 dBFS) |
| EXP-SAFE-R | g3 | PASS | brak nadpisania istniejącego pliku; anulowanie po 0,9 s: 0 plików, 0 katalogów tymczasowych, 0 procesów; źródła identyczne |
| FFI-R02 | g3 | PASS | poprawny zestaw uruchamia się; helper podmieniony, bez manifestu i w folderze-junction odmowa; 0 procesów |
| EXP-RES-R | g3 | PASS (pomiar) | patrz §8: dwa scenariusze (1080p60 H.264 25 MB: 863 MiB drzewo; 1080p30 HEVC 10 MB: 671 MiB) |
| EXP-UI-R | g2 | 8 PASS, 1 NOT RUN | patrz §9; krok „ponowne otwarcie wyniku” NOT RUN |
| EXP-QUEUE-01 | testy modelu | PASS | `export-core` queue (7 testów) + integracja okna (scenariusz kolejki w EXP-UI-R) |
| PUB-R03 / FREEZE-R01 / BUDGET-R01 | testy skryptów | patrz raport końcowy | `test-store` 18/18, `test-freeze` 17/17, `test-budget` 14/14 (uruchamiane ponownie na końcu) |

Pełne wyniki: `perf-results/task016/g2/`, `perf-results/task016/g3-results-*.json` (poza Git); manifesty `manifest-task016-g2.json`, `manifest-task016-g3.json`.

## 13. Publikacja wspólnego checkpointu Task 013 + 014 + 015 (część A) i bramki końcowe

- **Drzewo publikacyjne** = dokładne odtworzenie migawki `chk-task015-final-20261205` w osobnym klonie (`perf-results/task016/pubtree`, poza Git), bez zmian funkcjonalnych Task 016; `mf-store DiffLive`: identyczne ze migawką. Zmiany tylko dokumentacyjne/publikacyjne: README (stan, checkpoint rozwojowy, fazy 04/05), CHANGELOG (wpis wspólnego checkpointu), ROADMAP (status 05-A, plan „Library & Editor UX”), poprawka literału testowego w `test-publication.ps1` (fałszywe trafienie reguły P11 na własnym przykładzie).
- **Pełna bramka Strict na tym drzewie:** przebieg 1 — **FAIL** (Q-10, flaky test poc — L-102), przebieg 2 i 3 — PASS (18 PASS, 0 FAIL, 524 testy debug i release); dowód związany ze skrótem treści (P14 PASS). `test-publication.ps1` 17/17.
- **`check-publication.ps1 -Action Check -Phase PreCommit` (zakres `joint-task013-015-c`, 128 plików):** P01–P06, P10–P14 PASS; **P15 (zgoda właściciela) czeka** — zatwierdza wyłącznie właściciel interaktywnie. Zakres `joint-task013-015` (280 plików) i `-b` (128) zostały przygotowane z błędami (pliki „zmodyfikowane” tylko w indeksie klona; zmiana literału testu) i **nie są używane** (zakresy są niezmienne; nie zatwierdzone).
- **Audyt:** `cargo audit` (1617 advisories) i `cargo deny` PASS; unsafe/FFI inwentarz 454 miejsc udokumentowanych (Q-11); zależności 351 zarejestrowane (Q-12); brak workflowów (Q-20); brak DLL/exe/baz/nagrań w zakresie (P10); brak danych prywatnych (P11).
- **Gałąź i tożsamość:** klon ma lokalnie `user.name=Czekosabe`, e-mail noreply; commit bez trailerów atrybucji (CLAUDE.md ma pierwszeństwo przed sugestią narzędzia).
- **Bramki drzewa Task 016 (główny katalog roboczy):** `quality quick -Strict` 13 PASS, 0 FAIL (543 testy); `check-docs -Mode All`, `check-no-workflows` — patrz raport końcowy. `test-gates.ps1` (82 przypadki, ok. 13 min) — **NOT RUN w Task 016** (budżet; skrypty bramek nie zmieniły się w Task 016).
