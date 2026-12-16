# Task 041 — Recording Startup and Readiness (L-261, L-275)

Status: **sesja 4 (2026-12-15): „ACCEPTANCE BLOCKED” — oficjalna regresja Window Picker na końcowych binariach (`rst-g1`): 18 × FAIL kryterium `states` (9 w PL, 9 w EN), spowodowane wyłącznie nowym, wymaganym przez zadanie stanem UI `encoder-init`, którego historyczne kryterium (dokładna sekwencja `starting>recording>…`) nie zna; brak autoryzowanego odstępstwa → zatrzymano przed końcowym łańcuchem bramek (D-282, L-290). Pozostałe regresje PASS. K7-CPU: formalne odstępstwo D-281 (wynik FAIL zachowany). Bez commita i pusha.** Decyzje: [D-277](../DECISIONS.md)…[D-282](../DECISIONS.md), [ADR 0071](../adr/0071-recording-startup-readiness.md). §1–§12: sesja 1, §13: sesja 2, §14: sesja 3, §15: sesja 4 (§15 zawiera oficjalną generację `rst-g1`; wcześniejsze sekcje są deweloperskie).

## 1. Model (ADR 0071)
Cztery opcje porównane (A wcześniejsze przygotowanie kodera, B kodowanie od pierwszych danych, C ograniczone buforowanie, D wspólny start po rzeczywistej gotowości); wybrano **D**: oś czasu publikowana dopiero po dowodzie gotowości kodera (ważny nagłówek MP4 `ftyp` + żywy proces pomocniczy), „Recording” = publikacja osi `t0`. Obraz rozgrzewający (slot 0) jest nieunikniony (E1/E1b) i deklarowany (`prime_slots` = 1), nie ukrywany ani powielany; obrazy sprzed osi są liczonymi obrazami rozgrzewki, nie materiałem. Silnik (CFR, `Slots`, PTS) bez zmian.

## 2. Przyczyna i rozliczenie L-261 / L-275
Interfejs nazywał sesję „nagrywaniem” po pierwszym obrazie WGC, a oś `t0` powstaje dopiero po gotowości kodera i wyrównaniu fazy (`arm_ms` + ≈ 130–270 ms). Czas startu kodera jest **zmienny i nieprzewidywalny** (rozdzielone znaczniki: 197–1536 ms w 10 przebiegach kandydata — około 0,2 s, 0,8–0,85 s albo 1,47–1,54 s; w izolacji 150–260 ms; przyczyna 6–10× dłuższego startu w rejestratorze **nieustalona**, L-284). Rozliczenie: komunikat i kontrakt stanów są zgodne z rzeczywistością; opóźnienie startu NIE zostało zmniejszone (nie obiecywano — ADR). Obraz rozgrzewający jest ≈ 2 s starszy (1080p60: `slot0_id` ≈ 15–16 wobec początku zakresu ≈ 150).

## 3. Kontrakt stanów
Przygotowanie źródła (`Starting`) → inicjalizacja kodera (`EncoderInit`, wiersze `CAPTURING`/`ENCODER-INIT`) → gotowy (wewnętrzny, `ENCODER-READY`) → nagrywanie (`RECORDING` po publikacji osi; UI pokazuje „Nagrywanie” wyłącznie po tym wierszu; drugi dowód: `reached_recording` w `ENDED`) → zatrzymywanie → koniec; plus bezczynność, anulowanie („start anulowany” przy Stop przed osią, dla każdego kodu wyjścia), utrata źródła, odmowa, błąd. Jedna ścieżka poleceń dla przycisków i skrótu; skrót jest w całym przygotowaniu ignorowany, przycisk Stop anuluje w każdym stanie. Klucze PL/EN: `rec.status.encoder-init`, `rec.ended.cancelled` (test parytetu), identyfikatory `mf.rec.*` bez zmian.

## 4. Czasy startu (kandydat vs baza, seria przeplatana, 6 × 1080p60 + 4 × 720p30 × 10 s)
Wszystkie 20 nagrań kompletne (600 / 300 klatek). `arm_ms` mediana: 1080p60 kandydat 1499 (226–1516) / baza 1502 (220–1508); 720p30 1509 (862–1565) / 1444 (858–1560) — **bez różnicy** (zmienność startu kodera dominuje). Kandydat — Start→oś (`t0_published`) 411–1853 ms; `first_write_done` 85–103 ms; `align` 130–136 ms (1080p60), 242–262 ms (720p30). UI (6 przebiegów, 3 przycisk + 3 skrót, binaria końcowe): polecenie → „Nagrywanie” 620–757 ms w zegarze biblioteki; `ENCODER-READY` → `RECORDING` ≈ 190–280 ms.

## 5. Rzeczywista zawartość początkowa
Seria (reżim lekki, kandydat 10/10): slot 1 = pierwszy obraz zakresu (10/10), 0 brakujących w pierwszej sekundzie (10/10; baza: 1 brakujący w 1 z 10), strata całego pliku 0,000 % (baza średnio 0,056 %, 2 przebiegi po 0,17 %). Obrazy sprzed osi: 19–128 odrzuconych rozgrzewkowych (liczone, `warmup_discarded`). **Binaria końcowe, 2 × 1080p60: 0,669 % i 1,171 % (przekroczony limit 0,5 %; reżim ciężki dostarczania WGC — ≈ 1160 dodatkowych dostaw na przebieg, 4 / 7 obrazów wypartych ze slotu, braki rozproszone w całym pliku, nie na starcie); 720p30: 0 %.** Zgodnie z regułą nie powtarzano do skutku; dla reżimu ciężkiego brak przebiegu bazowego, więc „nie gorzej niż baza” nierozstrzygnięte (L-205 otwarte).

## 6. A/V
Scenariusz `av` (okno własne + generator tonu, process loopback INCLUDE, 1080p60), 2 pary × 30 s, binaria końcowe: 4/4 PASS. Mediana przesunięcia A/V: baza +9,17 / +6,50 ms, kandydat +10,00 / +10,17 ms (Δ +0,8 / +3,7 ms ≤ 16,7 ms); maks. |przesunięcie| kandydata 22,8 / 23,2 ms (baza 10,2 / 10,7 ms; próg scenariusza PASS) — raportowane. **300 s: `NOT RUN`** (budżet).

## 7. Stop, utrata, błędy (testy deterministyczne, 5 nowych + 1 zmieniony)
Stop w trakcie startu kodera zauważany od razu (wcześniej dopiero po starcie, do 20 s); koder, który nie otwiera pliku → jasny błąd po `encoder_ready_ms` (osobne pole, domyślnie 20 s od wejścia obrazu rozgrzewającego do potoku) + ostateczna granica; zgon kodera; 5 cykli start/stop i utrata źródła w przygotowaniu (reguła utraty: oś istnieje, utrata przekazana od razu, koniec „źródło zniknęło”, plik 1 obrazu `degenerate`); po stopie w przygotowaniu raport liczy obrazy odczytane w oczekiwaniu.

## 8. Wpływ na zasoby
Brak nowej pamięci/kolejki (obrazy w oczekiwaniu czytane i zwracane do puli jak w rozgrzewce). Pomiar szczytu pamięci i CPU oraz czasu zatrzymania/finalizacji (K7): **`NOT RUN`** (sonda szczytu zestawu roboczego zwróciła 0 — defekt skryptu; brak budżetu na powtórzenie).

## 9. Testy, mutanty, przegląd
`recording-core` lib 159, `synthetic_recording` 51 (w tym 5 nowych i 1 zmieniony), `library-app` 106 (+2 ignorowane), `localization` 20; `clippy -D warnings` bez uwag; `fmt`. Mutanty M1–M4 (8 wariantów: M1 silnik/UI, M2 proces/bajty, M3 odrzucenie zawartości po osi, M4 cichy limit/Stop ignorowany/anulowanie jako sukces) — **8/8 wykryte** przed i po poprawkach przeglądu (`perf-results/task041/mutants/`). Dwa niezależne przeglądy (silnik; UI/protokół/lokalizacja): 4 istotne i 11 mniejszych uwag — poprawione: granica ostateczna rozruchu, osobne pole limitu, licznik rozgrzewki przy stopie, brak odczytu zakończonego źródła, anulowanie dla każdego kodu wyjścia, powrót źródła przed pierwszym obrazem, drugi dowód osi z `ENDED`, dokładne słowa linii, test luk bez kruchości, korekta ADR; świadomie bez zmian: utrata źródła w przygotowaniu (reguła istniejąca, udokumentowana), słaby dowód „brak sierot” w testach (`encoder_exit`/`encoder_terminated` — L-285), treść `rec.status.lost`.

## 10. Dowody oficjalne, bramki, drzewo
Oficjalna generacja dowodów, regresje Window Picker / skróty / LOC-1, regresja bezpieczeństwa źródeł, łańcuch końcowy (prywatność, szybkie, `check-docs -CommitDelta 1`, `test-gates`, Strict, integralność, migawka końcowa): **`NOT RUN`** — kryteria obowiązkowe K5 (300 s) i K7 niespełnione, pula work wyczerpana (zakaz samodzielnego przydziału). Wykonano wyłącznie `check-docs -Mode All` (patrz CHANGELOG/HANDOFF).

## 11. Stan repozytorium, budżet, ograniczenia
HEAD = `origin/main` = `625e15f` (commit 37, opublikowany; rekord Authorize kompletny: P01–P15, 14 PASS / 0 FAIL, exit 0; autor i committer `Czekosabe`, bez trailerów). Zmiany Task 041 w drzewie roboczym, bez commita. Budżet: work 4394 / 4500 s w księdze (w tym ≈ 407 s podwójnie policzone przez synchronizację zegarem ściennym nakładającą się na wpisy poleceń), final: zamknięcie dokumentacji zapisane w puli final. Ograniczenia: L-205, L-250, L-263, L-273, L-274, L-282 otwarte; limit 0,5 % i cel 0,25 % bez zmian; D-266 nie przeniesione; `LIVE_MONITOR_CAPTURE_RELEASED` = false; przechwytywano wyłącznie własne okna testowe i własny generator audio.

## 12. Rekomendowany zakres Task 042
(1) Dokończyć bramki Task 041 z nowym, jawnym budżetem: A/V 300 s, K7 (naprawić sondę zasobów), regresje UI/źródeł, oficjalna generacja i łańcuch końcowy. (2) Zbadać przyczynę dwumodalnego i długiego startu kodera w rejestratorze (L-284: ≈ 0,2 s vs ≈ 1,5 s) — na tym zależy realne skrócenie startu. (3) Dopiero potem studium architektury czasu przechwytywania (plan Task 042).

## 13. Sesja 2 — dokończenie weryfikacji (2026-12-15; wyniki deweloperskie, dowody: `perf-results/task041/runs2/`, `eval-k7b.csv`, `mutants2/`)

**Wznowienie.** HEAD = `origin/main` = zdalne `main` = `625e15f`; `check-publication.ps1 -Action ContentHash` = `9B26EE1D…2A0683` (zgodny z poleceniem); migawka `chk-task041-final-20261215`: Verify PASS (675 plików), `DiffLive`: żywe drzewo identyczne. **Odstępstwo:** osobna migawka wznowienia NIE została utworzona na początku (tożsamość drzewa udowodniono Verify + DiffLive + ContentHash); migawka końcowa sesji jest utworzona na końcu. Budżet: [§13.9](#139-budżet-i-księga).

### 13.1 Kontrakt rozruchu — jednoznaczne potwierdzenie (kod `pipeline.rs::live_producer` + dekodowanie niezależne)
| Pytanie | Odpowiedź (źródło) |
|---|---|
| Koniec przygotowania źródła | `feed.begin()` zwrócił Ok → znacznik `Begin` (`begin_us` ≈ 60 ms po `spawn`); pierwszy obraz źródła → `FirstPicture` (≈ 80 ms); to NIE jest „nagrywanie”. |
| Rzeczywista gotowość kodera | `startup::header_is_valid(.part)` (8 bajtów: rozmiar + `ftyp`) **i** żywy proces pomocniczy → `HelperReady` (`helper_ready_us` 317–330 ms przy 1080p60 w serii deweloperskiej); sam start procesu i przyjęty zapis do potoku nie są dowodem (F1–F3). |
| Wspólna oś czasu | po gotowości: wyrównanie fazy (8 obrazów, `align_us` ≈ 120–135 ms przy 60 Hz), `t0` = początek slotu otwartego w tej chwili; `origin.set(t0)` publikuje oś (audio liczy od niej). |
| Początek zachowywania treści | od `t0`: każdy obraz z `at ≥ t0` jest kandydatem slotu (`slots.offer`); obrazy z `at < t0` (wyrównanie) są liczoną rozgrzewką (`warmup_discarded`). Między gotowością a `t0` oraz przed gotowością treść NIE jest zachowywana — to czas przygotowania (≈ 450–470 ms Start→`t0` na binariach końcowych). |
| Zgłoszenie „Recording” | `clock.mark(T0Published)` + `feed.phase(Recording)` zaraz po `origin.set(t0)`; worker drukuje `RECORDING`; UI pokazuje „Nagrywanie” wyłącznie po tym wierszu. Nie zgłaszane przy Stop/końcu źródła w przygotowaniu. |
| Obraz rozgrzewający (slot 0) | zawsze klatka pliku (E1b: obraz usunięty przed koderem go nie otwiera); `prime_slots` = 1 w raporcie; patrz niżej. |

**Rzeczywista zawartość początku — niezależne dekodowanie** (`eval-k7.py`: ffmpeg → szary strumień → wzorzec bitów `synthetic::fill_bgra` odczytany w Pythonie, nie z raportu silnika; moment `t0` z zdarzenia `Armed` śladu, czasy malowania obrazów z `fixture.csv`; 8 nagrań kandydata, 1080p60, 0 klatek nieczytelnych w pierwszych 2 s): slot 0 = obraz o numerze 18 (zawsze ten sam rząd: pierwszy obraz po otwarciu źródła), malowany **369–522 ms (mediana 385 ms) przed `t0`**; w pliku trwa 1 klatkę (16,7 ms) i jest „starą” klatką względem początku audio (audio zaczyna się w `t0`; `first_at_ms` ≈ −4…−9 ms). Slot 1: obraz malowany w oknie [`t0` − 1,5 ms; `t0` + 20,9 ms] (kryterium ≤ 1 slot + 5 ms = 21,7 ms: 8/8 PASS; dwa nagrania 17,7 i 20,9 ms to obraz poprzedzający `t0` o jeden slot, L-223); przerwa numerów slot 0 → slot 1: 22–23 obrazów (≈ 0,37–0,38 s) = **czas przygotowania, deklarowany**, nie utracony materiał; w pierwszej sekundzie od slotu 1: 1 numer brakujący w 1 z 8 nagrań (≤ 1 dozwolone). Baza (8 nagrań, ta sama metoda): slot 0 starszy o 334–451 ms (mediana 353), slot 1 [−0,7; +2,4] ms.
**Jak ocenia ewaluator:** `mf-cap-run::analyse` liczy zakres (`span_first`, braki, powtórzenia, procent strat) wyłącznie z obrazów PO slocie 0 (`after0`); slot 0 i przerwa slot 0 → slot 1 nie wchodzą do procentu strat. Metryka `slot1_minus_span_first` użyta w sesji 1 jest **tautologiczna** (`span_first` = minimum numerów po slocie 0 z samego pliku) — nie dowodzi wieku slotu 1 względem `t0`; zastąpiona w sesji 2 pomiarem niezależnym (powyżej). Kryteria S0–S5/K1–K7 nie zostały zmienione.

### 13.2 K5 — A/V 280 s (bezwzględny limit sterownika: `--seconds` ≤ 280, generatory do 300 s; „300 s” w planie = 280 s nagrania + 20 s generatorów)
Kolejność ustalona z góry (jedna para, baza → kandydat), scenariusz `av` (okno własne + własny generator tonu, process loopback INCLUDE, 1080p60), wszystkie kontrole PASS w obu przebiegach (ciągłość obu ścieżek: 0 luk i 0 nakładek na 13 440 000 próbek, 0 błędów znaczników, długość audio = wideo ±0 ms; 224 pary błysk/kliknięcie z 224).
| | baza (`bin-d40av`) | kandydat (`bin-final2`) |
|---|---|---|
| mediana przesunięcia A/V | +14,17 ms | +16,33 ms (Δ +2,2 ms ≤ 16,7 ms) |
| max \|przesunięcie\| | 20,17 ms | 17,83 ms |
| przesunięcia o 0 / −1 / −2 klatki od mediany | 157 / 32 / 35 | 134 / 55 / 35 |
| mediana wg ćwiartek | 14,2 / 14,2 / 14,2 / 14,7 | 16,3 / 16,3 / 16,3 / **0,7** (skok o −1 klatkę w ostatniej ćwiartce: 42 z 54 par) |
| dryf (pierwszy→ostatni; nachylenie) | +1,2 ms; +0,66 ms | −3,4 ms; **−5,5 ms** (≈ −20 ppm) |
| `prepare_us` / `arm_ms` / `warmup_discarded` | n/d / 242 / 7 | 1 221 ms / 801 / 142 (jedno wolne uruchomienie kodera, L-284) |
Wniosek: **zamrożone kryteria K5 spełnione (PASS)**; wzrost „maks. odchylenia z ≈ 10 do ≈ 23 ms” z przebiegów 30 s jest rozliczony — to **kwantyzacja o wielokrotności klatki (16,67 ms)** momentu błysku względem siatki slotów: baza w 280 s też ma 35 zdarzeń −2 klatki (maks. |x| zależy od mediany danego przebiegu: 6,5–16,3 ms), a w przebiegach 30 s baza po prostu nie trafiła w zdarzenie −2 klatki (0/48 par wobec 2/48 u kandydata). **Czego NIE wykazano:** braku regresji względem bazy. U kandydata widać skok o 1 klatkę w ostatniej ćwiartce i nachylenie −5,5 ms/280 s (baza +0,66 ms); przy jednym przebiegu na stronę, rozdzielczości pomiarowej 16,67 ms (flesz) / ≈ 0,5 ms (kliknięcie) i dryfie zegara generatora ≈ −0,1…−0,4 ppm (nie tłumaczy −20 ppm) pochodzenia (granica kwantyzacji przy kilku ms zmiany opóźnienia dostarczenia vs. dryf kandydata) nie da się rozstrzygnąć. **Wynik: K5 PASS (kryteria), regresja A/V względem bazy NIEROZSTRZYGNIĘTA (L-286).**

### 13.3 K7 — zasoby i zatrzymywanie (seria `K7b`, 8 par × 1080p60 × 10 s, Stop po 8 s, kolejność ABBA ustalona z góry: baza/kandydat naprzemiennie od pary nieparzystej)
Sonda zasobów naprawiona (`probe-lib.ps1`, `probe-selftest.ps1` 4/4 PASS: NO_DATA, SAMPLER_ERROR i OK rozróżnione, brak danych ≠ 0, żywy własny proces odczytany z szczytem > 0; przyczyna dawnego 0: wyszukiwanie po nazwie i połykanie każdego błędu). Zweryfikowana na przebiegu próbnym 720p30 (worker 65 MB, pomocnik 163 MB). Własne procesy rozpoznawane drzewem rodzic–dziecko (PID + czas utworzenia).
| metryka (mediana; zakres) | baza | kandydat | kryterium K7 | wynik |
|---|---|---|---|---|
| szczytowy zestaw roboczy workera | 122,7 MB (114,8–122,7) | 122,8 MB (122,7–122,8) | ≤ baza + 10 % | PASS |
| pamięć prywatna workera (szczyt) | 151,1 MB | 151,2 MB | j.w. | PASS |
| zestaw roboczy pomocnika (FFmpeg) | 207,7 MB | 206,5 MB | — | raport |
| CPU workera (próbnik śladu), s / 8 s | 0,94 (0,55–2,14) | 1,34 (0,83–2,02) | ≤ baza + 10 % | **FAIL wg mediany (+43 %)**; zakresy nakładają się, kod stanu ustalonego identyczny — nierozstrzygnięte |
| CPU pomocnika, s | 0,81 | 0,91 | — | raport |
| Stop → koniec procesu (żądanie→wyjście workera) | 321 ms (290–361) | 311,5 ms (298–434) | ≤ baza + 100 ms | PASS |
| kolejki | pojemność 8, głębokość przy pobraniu 0, `queue_dropped` 0 (obie) | j.w. | brak nowej kolejki / bez regresji | PASS |
| pozostawione procesy własne (po `exit`, po (PID, czas utworzenia)) | 0 / 8 | 0 / 8 | 0 | PASS |
| sonda: status workera i pomocnika | OK 8/8 | OK 8/8 | brak danych ≠ 0 | PASS |
Brak nowej pamięci stałej (kolejki i bufory bez zmian w kodzie). Czas finalizacji pliku: wchodzi w „Stop → koniec procesu” (plik zamknięty przed wyjściem workera; `complete` = true 16/16).

### 13.4 Ciężki reżim WGC (limit puli: ≤ 600 s przebiegów diagnostycznych; wykorzystano 581 s przebiegów — te same przebiegi stanowią pomiar K7)
Wszystkie 16 przebiegów (8 pary baza/kandydat) w reżimie ciężkim dostarczania WGC (`extra_deliveries` 745–832 na przebieg po obu stronach; 160–167 wywołań zwrotnych/s przy 60 Hz). **FAIL względem 0,5 % w 16/16** (baza 0,90–2,51 %, mediana 1,35 %; kandydat 0,92–2,03 %, mediana 1,81 %). Różnice par (kandydat − baza, p.p.): −0,70; +0,91; +0,46; +0,91; +0,68; −1,34; −0,67; +0,23 → 5 dodatnich z 8, w 4 z 8 parach kandydat gorszy o > 0,25 p.p. (kryterium K3(iv) na parę: **niespełnione w 4/8**), różnica mediany +0,46 p.p. przy nakładających się zakresach (test znaków 5/8: p ≈ 0,36) — **brak podstaw, by przypisać różnicę kandydatowi, i brak podstaw, by ją wykluczyć**. Rozliczenie strat: **straty rozruchowe 0** (`thin_prep` 0, brak utraconych numerów przed slotem 1 poza ≤ 1 w pierwszej sekundzie w 1/8); **po rozpoczęciu nagrywania** wszystkie, rozproszone w całym pliku (sloty 27–439); **przerzedzenie slotów** (`superseded_in_slot`): baza 3–10 (mediana 5), kandydat 3–9 (mediana 7); **odrzucenia w kanale przekazania / kolejce kodera:** 0 (`handoff_dropped` 0, `lost_in_queue` 0, `displaced_from_queue` 0); **nigdy nie dotarły:** 0–2 na przebieg po obu stronach. Mechanizm = przerzedzenie slotów przy dostawie ≈ 2,7 × częstotliwości slotów (nie zakładam tożsamości przyczyny z Task 039 — brak pomiaru przyczyny). **Ograniczenie zachowane jako OTWARTE (L-286, L-205); D-266 nie zastosowane; nic nie uznane za PASS.**

### 13.5 Bezpieczne anulowanie i brak osieroconych procesów (L-285)
* **Wykryto i naprawiono realną wadę:** nowy test z pomocnikiem z procesem potomnym (`mf-fake-encoder helper-tree`: pomocnik + własne dziecko, nie otwiera pliku i nie kończy się z wejściem; pliki `helper.pids`) pokazał, że **Stop w rozruchu był zauważony od razu, ale zakończenie trwało 60,06 s** (`finish(60 s)` czekało na pomocnika, który nigdy nie był gotowy). Poprawka (`pipeline.rs`, `CANCEL_FINISH_MS` = 5 s): pomocnik, który nie dowiódł gotowości (brak ważnego nagłówka), dostaje po zamknięciu wejścia 5 s, potem kończy go Job Object; pomocnik gotowy — 60 s jak dotąd. Wynik po poprawce: 5,06 s po końcu źródła.
* **Nowe testy** (`synthetic_recording.rs`, na końcu pliku; tożsamość procesu = (PID, czas utworzenia) uchwycona **w trakcie życia**, nie deklaracja silnika): (1) `a_stop_during_the_encoder_start_up_ends_the_helper_and_its_child_and_releases_the_source` — 2 procesy uchwycone żywe, 0 pozostałych po powrocie silnika, źródło zwolnione (`Drop`; WGC zwalnia przechwytywanie w `Drop`), fazy = [`EncoderInitializing`], brak „Recording”/gotowości, brak pliku końcowego, koniec ≤ 8 s po Stop (zmierzono 5,06 s); (2) `an_encoder_start_up_that_times_out_ends_the_helper_and_its_child`; (3) **test negatywny** `the_leftover_detector_finds_an_orphaned_child_process` — ten sam detektor znajduje osierocone dziecko po zakończeniu rodzica bez Job Object (1 pozostały proces wykryty, potem zakończony po tożsamości).
* **Mutant M5** (Job Object niczego nie kończy + tylko bezpośrednie `kill` pomocnika): oba testy (1) i (2) **wykryły** (proces dziecka pozostał żywy; pliki mutacji przywrócone — skróty zgodne, `mutants2/before.sha256`). Wersja sprzed poprawki: test (1) FAIL (60,06 s).
* **Utrata źródła w przygotowaniu — dowód zamiast zmiany:** istniejące zachowanie (reguła utraty: oś istnieje, utrata przekazana od razu, koniec „źródło zniknęło”, plik jednego obrazu `degenerate`) ma testy (`repeated_start_stop_cycles_and_a_loss_in_the_preparation_leave_nothing_behind` cykl 4; `a_source_lost_while_the_encoder_opens_is_not_recorded_as_a_frozen_picture`) — przeszły w pełnym przebiegu (54 testy `synthetic_recording`, 159 `recording-core` lib, 0 FAIL).
* Nie kończono obcych procesów: sprzątanie wyłącznie po tożsamości własnych procesów testowych; po testach i przebiegach `tasklist` bez `mf-fake-encoder`.
* Pozostaje poza zakresem dowodów: Stop w rozruchu z rzeczywistym WGC i rzeczywistym NVENC w UI (wymaga oficjalnej regresji — `NOT RUN`).

### 13.6 Ważność wcześniejszych pomiarów (EVIDENCE §4b pkt 3)
Seria 20 nagrań (`bin-cand`, zbudowane 09:53) → `bin-final` (10:11, po przeglądach) → `bin-final2` (sesja 2, tylko `CANCEL_FINISH_MS`). Zmiany po `bin-cand` (wg znaczników czasu i listy poprawek przeglądów): `startup.rs`, `pipeline.rs` (ścieżki: limit ostateczny rozruchu i `encoder_ready_ms` — tylko ścieżka błędu; licznik rozgrzewki przy Stop — tylko Stop w przygotowaniu; brak odczytu zakończonego źródła — tylko `ended`; powrót źródła przed pierwszym obrazem — tylko zdarzenie `Returned` w pętli oczekiwania; sesja 2: `finish_wait` — tylko gdy brak gotowości kodera), `mf-rec-worker.rs` + 3 pliki jednowierszowe (`encoder_ready_ms: 0`; wiersze protokołu i `reached_recording` w `ENDED`), `recorder_ui.rs` (anulowanie dla każdego kodu wyjścia, dokładne słowa wierszy; UI poza serią), testy. **Pętla slotów, `Slots`, CFR, PTS i dźwięk nie zostały zmienione po serii** (diff źródeł: poza `phase()`/znacznikami nie ma zmian w tych funkcjach). Wpływ: rozruch — bez zmiany ścieżki normalnej (poziom 2: czytanie kodu; poziom 4: 16 nagrań końcowych i 8 par potwierdzają znaczniki, `ordered` = true); anulowanie — zmieniona (rozliczone §13.5 nowymi testami); A/V — bez zmiany kodu; potwierdzone na `bin-final`/`bin-final2` (4/4 PASS sesja 1 + K5 sesja 2); K1/K4 (kolejność i znaczniki) — potwierdzone na binariach końcowych w 8 przebiegach kandydata (`ordered`, `recording_after_ready`); K3(i)–(iii) — potwierdzone niezależnym dekodowaniem na binariach końcowych (§13.1); K3(iv)/limit 0,5 % — wynik serii 20 (reżim lekki; kandydat 0 %) **nie obejmuje reżimu ciężkiego i nie zastępuje §13.4**; K7 — wyłącznie sesja 2 (binaria końcowe). Wniosek: wynik serii 20 jest ważny dla ścieżki rozruchu w reżimie lekkim; oficjalne dowody muszą powstać na `bin-final2` (nie wykonano). Binaria `bin-final2`: `perf-results/task041/bin-final2/SHA256.txt`.

### 13.7 L-284 (czas inicjalizacji kodera) — otwarte, bez optymalizacji
`arm_ms` (K7b, 1080p60): baza 244–349 (mediana 253), kandydat 269–412 (mediana 279); `prepare_ms` kandydata 450–584 (mediana 467); w K5 kandydat: `prepare_us` 1 221 ms, `arm_ms` 801 (wolny start kodera) — zmienność zachowana w danych, bez badania przyczyny.

### 13.8 Co nie zostało wykonane (zatrzymanie przed bramkami; D-275, warunki twarde PLAN 1–2)
`NOT RUN`: oficjalne regresje (Window Picker, skróty, LOC-1 PL/EN, bezpieczeństwo źródeł), regresja audio oficjalna, końcowy niezależny przegląd, zamrożenie oficjalnej generacji, łańcuch końcowy (prywatność, szybkie kontrole, `check-docs -CommitDelta 1`, `test-publication`, `test-gates`, Strict). Powód: obowiązkowe K3(iv) w reżimie ciężkim (4/8 par) i K7 CPU nierozstrzygnięte/niespełnione wg zamrożonych kryteriów, oraz regresja A/V względem bazy nierozstrzygnięta; nie zmieniano kryteriów. Test zmiany języka w przygotowaniu i nagrywaniu: dodany i zaliczony na modelu UI (`switching_the_language_during_the_preparation_and_the_recording_changes_only_the_text`, protokołowe wiersze workera, 4 fazy × 4 przełączenia); test w uruchomionym UI — `NOT RUN`.

### 13.9 Budżet i księga
Nowe limity (koordynator): work 7 500 s, final 5 500 s (razem 13 000 s). Korekta: wpis `correction` −407,4 s (okno `av-final-eval` 10:10:34–10:18:28 zawierało wpisy `Run` build-final 31,8 + ui-runs-final 87,4 + ui-runs-final2 50,5 + av-and-final-runs 237,7; dowód: `budget/overlap-evidence.py`, `.out`, skrót księgi przed korektą `ledger-before-correction.sha256`; historia nietknięta). **Ta sama analiza wskazuje DODATKOWE 630,3 s podwójnie policzone** (okno `series-and-review-fixes` 610,9 s: build-cand, gp-smoke-cand, series ×2; okno `adr-prep-and-baseline-build` 19,4 s) — **niezastosowane** (polecenie wymieniało ≈ 407 s; do decyzji koordynatora). Stan: work 6 997 / 7 500 s (pozostało 503 s), final 245 / 5 500 s (pozostało 5 255 s); sesja 2 zużyła 3 011 s work (w tym szacunek 330 s czytania przed znacznikiem). **Szacunek reszty zakresu** (gdyby K5/K7/ciężki reżim zostały rozstrzygnięte): oficjalne regresje ≈ 950 s (Picker PL+EN ≈ 540, skróty ≈ 125, LOC/`REG-34-I` ≈ 150, bezpieczeństwo źródeł ≈ 130) + generacja dowodów ≈ 130 s + przegląd niezależny ≈ 300 s + dokumentacja ≈ 200 s ≈ 1 600 s work (brakuje ≈ 1 100 s; ≈ 470 s po zastosowaniu dodatkowej korekty 630 s) oraz łańcuch końcowy ≈ 3 000–3 500 s final (mieści się w 5 255 s).

## 14. Sesja 3 — rozliczenie K7-CPU, K5, slotu 0, anulowania (2026-12-15; wyniki deweloperskie, dowody: `perf-results/task041/eval-cpu12.csv`, `analyze-cpu.py`, `runs2/K7b-*`, `runs2/K7c-*`)

**Wznowienie.** HEAD = `origin/main` = zdalne `main` = `625e15f`; ContentHash `5FFEF27D…E9B9`; migawka `chk-task041-s2-end-20261215` Verify PASS i `DiffLive` identyczne; **migawka wznowienia `chk-task041-s3-resume-20261215` utworzona na początku tej sesji** (Verify PASS, ten sam skrót treści `424b3051b169`). Brak wymaganej migawki na początku sesji 2 pozostaje odnotowany i nie jest uzupełniany wstecz. Skróty `bin-final2` zgodne z `SHA256.txt` (8/8 plików); rejestr zamrożonych generacji: PASS (390 artefaktów, 87 generacji). Budżet: [§14.7](#147-budżet-i-księga).

### 14.1 K7-CPU — rozliczenie (FAIL pozostaje; kryterium +10 % i zakres pomiaru nie zmienione)
**Zakres pomiaru.** CPU = czas procesora (użytkownika + jądra, `GetProcessTimes`) **wyłącznie procesu workera** (`mf-rec-worker`), z próbnika śladu (`SelfProbe`, okres próbkowania stały, ziarno 15,6 ms), nigdy czas zegarowy; pomocnik kodera (`ffmpeg`) mierzony osobno (`HelperProbe`), nie ma procesów potomnych; sonda zewnętrzna (`probe.json`, drzewo procesów po PID + czas utworzenia) daje zgodne wartości (mediana workera 0,906 / 1,336 s). Nagranie: 1080p60, 10 s, STOP po 8 000 ms; „czas nagrania” = 8 s do STOP (+ ≈ 0,3 s zatrzymania). Etapy wg śladu: **przygotowanie** (start procesu → `t0`, ≈ 0,57–0,60 s zegarowo; obejmuje otwarcie źródła, inicjalizację kodera, oczekiwanie na gotowość i wyrównanie fazy), **stan Recording** (`t0` → STOP, ≈ 7,4 s), **zatrzymanie i finalizacja** (STOP → wyjście procesu, ≈ 0,26 s).

**Wynik z 12 par** (8 par K7b z sesji 2 + 4 pary K7c wg planu zapisanego przed pomiarem: `PLAN-K7CPU-S3.md`, kolejność P9 base,cand; P10 cand,base; P11 base,cand; P12 cand,base; wszystkie 8 przebiegów exit 0, żadnego nie powtarzano; mediany):
| metryka | baza | kandydat | różnica | |
|---|---|---|---|---|
| **CPU workera, łącznie [s]** (kryterium) | **1,140** (0,53–2,14) | **1,344** (0,48–2,02) | **+0,204 (+18 %)** | **FAIL** (limit ≤ +10 %) |
| na sekundę nagrania [s CPU / s] | 0,153 | 0,181 | +0,028 | |
| przygotowanie [s] | 0,047 | 0,094 | +0,047 | jednorazowo, patrz niżej |
| stan Recording [s] | 1,031 | 1,219 | +0,188 | przyczyna nieustalona |
| zatrzymanie + finalizacja [s] | 0,024 | 0,031 | +0,007 | bez różnicy |
| CPU pomocnika (ffmpeg) [s] | 0,844 | 0,891 | +0,047 (+6 %) | |
| worker + pomocnik [s] | 1,953 | 2,290 | +0,337 (+17 %) | |
| dostaw źródła w stanie Recording [/s] | 169,5 | 171,5 | +2 | bez różnicy |
| zajętość całej maszyny w stanie Recording [%] | 11,4 | 11,4 | 0 | |
Kolejne 4 pary (K7c) osobno: różnice kandydat − baza w łącznym CPU: −1,06; −1,11; +1,00; +0,22 s (w P9 i P10 baza trafiła na obciążenie maszyny 22 % i 19 %). Różnice wszystkich 12 par: mediana +0,25 s, 8 z 12 dodatnich, 95 % przedział bootstrapu mediany −0,35…+0,75 s.

**Ocena przyczyn (dowód, nie założenie).**
* *Intensywne odpytywanie gotowości* — nie jest przyczyną różnicy stanu ustalonego (odpytywanie kończy się w `t0`); w etapie przygotowania sprawdzenie nagłówka to odczyt metadanych co ≈ 3 ms (kilkaset prób), osobno **nie zmierzone**.
* *Dodatkowe operacje rozruchu* — **tak, i to wyjaśnia jednorazowy +0,047 s**: kandydat czyta źródło podczas inicjalizacji kodera (ADR 0071; potrzebne, by Stop/utrata/koniec były widoczne od razu), baza czyta je dopiero po uzbrojeniu: w przygotowaniu 71,5 vs 29 skopiowanych obrazów (mediana; ≈ 42 kopie więcej, koszt jednej kopii ≈ 1,1 ms CPU wynika z dzielenia +0,047 s przez ≈ 42 — oszacowanie, nie pomiar osobny; zegarowo kopia trwa ≈ 4,5 ms), dodatnia różnica CPU przygotowania w 9 z 12 par. To stały koszt na nagranie (≈ 0,006 s/s przy 8 s), nie rośnie z długością nagrania.
* *Różnice w liczbie dostaw WGC* — nie: 169,5 vs 171,5 dostaw/s; koszt kopii na obraz równy (4,55 vs 4,53 ms zegarowo).
* *Dodatkowa praca przy zatrzymywaniu* — nie: +0,007 s.
* *Błąd metodologii* — częściowo możliwy i **główne ograniczenie dowodu**: CPU stanu ustalonego waha się 0,44–2,11 s w obrębie samej bazy (korelacja z zajętością maszyny r = 0,71 dla 24 przebiegów), więc mediana 12 par ma przedział niepewności szerszy od limitu; zakres pomiaru nie został zmieniony po poznaniu wyników.
* *Rzeczywista regresja silnika* — **nie wykluczona i nie wykazana**: kod pętli slotów, `Slots`, CFR i PTS bez zmian (sprawdzone różnicą źródeł: zmiany tylko w rozruchu, znacznikach i `FrameFeed::phase` z pustą implementacją domyślną); po uwzględnieniu zajętości maszyny jako zmiennej towarzyszącej (24 przebiegi) składnik „kandydat” wynosi +0,36 s (błąd standardowy 0,14; t = 2,6) w stanie ustalonym — wskazuje na możliwy rzeczywisty wzrost, którego przyczyny w kodzie nie ustalono; w reżimie lekkim (20 nagrań sesji 1, ta sama sonda) kandydat nie miał wyższego CPU (0,28 vs 0,36 s). Rozbieżność reżimów nie jest wyjaśniona.
**Wniosek:** nie znaleziono konkretnego defektu w kodzie rozruchu (poza świadomym kosztem czytania źródła w przygotowaniu), więc **kodu nie zmieniano**; **K7-CPU = FAIL** wg zamrożonej mediany, przyczyna stanu ustalonego nieustalona (L-288). Koszt bezwzględny/względny/na sekundę i podział na etapy — tabela wyżej. Zgodnie z poleceniem koordynatora kosztownych bramek końcowych nie uruchomiono.

### 14.2 K5 — A/V (rozliczenie zamrożonych kryteriów; nagrania 280 s, 224 pary błysk/kliknięcie z 224 — to NIE jest wykonane nagranie 300 s)
Zamrożone kryteria K5 (PLAN) i ich limity w sterowniku `mf-audio-drive` (stałe sprzed oficjalnych przebiegów): wszystkie kontrole `av` bez zmian; |mediana A/V| ≤ 20 ms; max |przesunięcie| ≤ 40 ms; **dryf A/V = różnica ŚREDNICH ostatniej i pierwszej trzeciny przesunięć ≤ 5 ms** (oceniany od 120 par); |Δ mediany kandydat − baza| ≤ 16,7 ms.
| kryterium | limit | baza | kandydat | wynik |
|---|---|---|---|---|
| mediana A/V | ≤ 20 ms | +14,17 | +16,33 | PASS / PASS |
| max \|przesunięcie\| | ≤ 40 ms | 20,17 | 17,83 | PASS / PASS |
| dryf (średnie trzecin) | ≤ 5 ms | +1,21 | **−3,36** | PASS / PASS (kandydat zużywa 67 % limitu) |
| \|Δ mediany\| kandydat − baza | ≤ 16,7 ms | — | 2,17 | PASS |
| pary / ciągłość / `tracks-sync` | wszystkie kontrole | 224 / 0 luk | 224 / 0 luk | PASS / PASS |
**Nachylenie −5,5 ms (kandydat) vs +0,66 ms (baza)** to nachylenie najmniejszych kwadratów (`slope_drift_ms`) wyłącznie **raportowane**; zostało wycofane jako kryterium przed oficjalnymi przebiegami (jedna klatka spóźnionego błysku przesuwa je o ±15 ms), a obowiązuje dryf średnich trzecin (−3,36 ms ≤ 5 ms). Liczbowo −5,5 ms przekracza 5 ms, ale **nie jest zamrożonym kryterium**; nie wolno go przedstawiać ani jako spełnienia limitu, ani jako jego przekroczenia. Rozróżnienie: (a) **bezwzględne limity A/V spełnione** w obu przebiegach; (b) **niepewność pomiaru**: błysk widoczny co klatkę 16,67 ms (przesunięcie przyjmuje wartości o wielokrotność klatki), kliknięcie ≈ 0,5 ms, po jednym przebiegu na stronę; skok kandydata o −1 klatkę w ostatniej ćwiartce (42 z 54 par; mediana 16,3 → 0,7 ms) wyjaśnia dryf i nachylenie, jego przyczyny (fizyczna zmiana opóźnienia o ułamek klatki przy granicy kwantyzacji vs dryf) nie rozstrzygnięto; (c) **brak dowodu równoważności z bazą** — nie deklarowana. Zgodnie z poleceniem długa seria dla dowodu statystycznego nie jest wykonywana. **K5 wg zamrożonych kryteriów: PASS.**

### 14.3 Slot 0 — obraz rozgrzewający (L-287; niezależne dekodowanie, 8 nagrań kandydata, 8 bazy; `eval-k7b.csv`)
* Dokładnie jeden slot z obrazem rozgrzewającym: `prime_slots` = 1 w 8/8 nagrań; slot 0 = obraz o numerze 18 (19 w 2 nagraniach), czyli pierwszy obraz po otwarciu własnego źródła testowego (okno testowe, brak innego źródła).
* Wiek względem `t0`: 369–522 ms, mediana 385 ms (baza z tym samym zjawiskiem, nieoznaczonym: 334–451 ms, mediana 353 ms). To NIE jest treść z chwili `t0`.
* Slot 1 i kolejne: wiek slotu 1 −1,5…+20,9 ms (kryterium ≤ 21,7 ms: 8/8); brak nieczytelnych klatek w pierwszych 2 s; **brak dodatkowego powielania starego obrazu z powodu rozruchu**: powtórzenia numerów w pierwszej sekundzie od slotu 1: kandydat 0–2, baza 1–3 (źródło dostarcza duplikaty w obu wersjach); braki 0–1 w obu.
* **Jakość początku — dwie miary:** (1) od slotu 1 (dotychczasowa metryka): braki ≤ 1 w pierwszej sekundzie w 8/8; (2) **z uwzględnieniem slotu 0**: pierwszy obraz pliku jest starszy o 369–522 ms od `t0`, a przerwa numerów slot 0 → slot 1 wynosi 21–29 obrazów (≈ 0,35–0,48 s) — to czas przygotowania, nie utracona treść. Definicja ewaluatora (`analyse` liczy zakres od slotu 1) nie ukrywa tej nieaktualności: raportowana jest tu osobno.
* Ograniczenie zarejestrowane jako L-287 (rozliczenie wymagane przed dopuszczeniem Instant Replay). Inicjalizacji kodera nie przebudowywano (L-284).

### 14.4 K3(iv) — odstępstwo (D-279)
Wszystkie 16 nagrań K7b pozostaje **FAIL** względem 0,5 % (rzeczywiste wartości par: §13.4 i `eval-k7b.csv`; różnice par −0,70; +0,91; +0,46; +0,91; +0,68; −1,34; −0,67; +0,23 p.p.); kandydat w **4 z 8 par gorszy o > 0,25 p.p.**; nie deklaruje się braku regresji, równoważności ani stabilności ciężkiego reżimu; straty rozruchowe 0. Odstępstwo nie obejmuje nowych mechanizmów strat, błędów rozruchu, bezpieczeństwa źródeł ani A/V. Limit 0,5 %, cel 0,25 %, D-266, L-286 bez zmian; żadnej nowej serii ciężkiego reżimu nie wykonano. **Uwaga rozróżniająca:** nowe przebiegi K7c (4 pary, 8 nagrań) były wykonane do rozliczenia K7-CPU; ich straty obrazu nie zostały użyte do oceny K3(iv) (ocena strat tych 8 nagrań nie była częścią planu i nie została wykonana — `NOT RUN`).

### 14.5 Anulowanie i procesy (K6, L-285)
* Wynik: Stop w rozruchu z niegotowym pomocnikiem kończy się **5,06 s po końcu źródła** (przed poprawką 60,06 s); w czasie tym mieści się faktyczne sprzątanie (zamknięcie wejścia, oczekiwanie 5 s, Job Object, zwolnienie źródła), bo test mierzy czas do powrotu silnika po tym, jak procesy pomocnik i potomny zostały wcześniej uchwycone, i sprawdza ich brak po powrocie.
* **Zgodność z limitem:** PLAN zamroził wymaganie jakościowe („brak zawieszenia (granica czasu)”) **bez liczbowej granicy**; granicę 8 s w teście ustaliłem w sesji 2 przy pisaniu testu — nie jest zamrożonym kryterium liczbowym sprzed pomiaru, i tak jest raportowana. Wynik 5,06 s mieści się w niej z zapasem 2,9 s; nie przedstawiam tego jako zgodności z liczbowym limitem koordynatora, bo takiego nie ma.
* Mutant M5 (Job Object niczego nie kończy): wykryty przez oba testy (wynik zachowany: `mutants2/m5.log`; pliki przywrócone, skróty zgodne).
* **Binaria końcowe `bin-final2`** (SHA zgodne z `SHA256.txt`) zawierają: poprawkę rozruchu i anulowania (`CANCEL_FINISH_MS`), limity czasowe rozruchu (`DEFAULT_ENCODER_READY_MS` 20 s, limit pierwszego obrazu, ostateczny limit), obsługę utraty źródła w przygotowaniu, Job Object (z `proc_job`) — kod w drzewie zgodny z migawką `chk-task041-s3-resume-20261215`; zmian kodu w sesji 3 nie wprowadzono. Wyniki starszych binariów (`bin-cand`, 20 nagrań) nie są używane jako dowód zachowania poprawionych ścieżek (§13.6); dowodem dla ścieżek anulowania są testy sesji 2 (kod produktu w drzewie) i przebiegi K7b/K7c/K5 na `bin-final2`.
* Nadal `NOT RUN`: Stop w rozruchu z rzeczywistym WGC i NVENC w uruchomionym UI.

### 14.6 Co nie zostało wykonane (zatrzymanie, D-275, polecenie koordynatora §3: K7-CPU niespełnione → bez kosztownych bramek bez osobnej decyzji)
`NOT RUN`: oficjalne regresje (bezpieczeństwo źródeł, Window Picker, Hotkeys, LOC-1 PL/EN, rzeczywisty test zmiany języka w uruchomionym UI), regresje A/V oficjalne, końcowy niezależny review, zamrożenie oficjalnej generacji dowodów, pełny łańcuch bramek (prywatność, szybkie kontrole, `check-docs -CommitDelta 1`, `test-publication`, `test-gates`, Strict), integralność końcowa. Powód: K7-CPU = FAIL bez odstępstwa; nie rozszerzam odstępstw samodzielnie. Wykonano tylko `check-docs -Mode All` (kontrola dokumentacji).

### 14.7 Budżet i księga
Nowe limity (koordynator): work 9 500 s, final 5 500 s. Korekta −630,3 s: **zweryfikowana** ponownym uruchomieniem `budget/overlap-evidence.py` na księdze (skrót przed korektą: `budget/ledger-before-correction2.sha256`; okna `series-and-review-fixes` 610,9 s i `adr-prep-and-baseline-build` 19,4 s zawierają wpisy `Run` build-base, build-cand, gp-smoke-cand, series-base-vs-cand potwierdzone w `guard/resource-guard.jsonl`), dopisana jako osobny wpis `correction`; historia nietknięta; uwaga: skrypt dowodowy zgłasza też fałszywe nakładania dla wpisów sesji 2–3 (zapisanych `sync2.sh`, już bez czasu `Run`) — nie zastosowano. K7-CPU: wykorzystano ≈ 450 s z 700 s puli. Stan i reszta zakresu: patrz raport końcowy (liczby w `PROJECT_STATE.md`).

### 14.8 Formalne odstępstwo K7-CPU (D-281, sesja 4) — wyniki zachowane
K7-CPU pozostaje **FAIL**; kryterium (mediana CPU workera ≤ baza + 10 %) i zakres pomiaru nie zostały zmienione. Dwa wyniki zachowane razem: **pierwotny +43 %** (8 par K7b: 0,94 → 1,34 s) i **rozszerzony +18 %** (12 par: 1,140 → 1,344 s). Mediany etapów (§14.1) nie muszą sumować się do mediany całego przebiegu (mediana sumy ≠ suma median). Wyniki każdego z 12 przebiegów par (CPU workera i pomocnika, s; `eval-cpu12.csv`):
| para | seria | baza: worker [s] | kandydat: worker [s] | różnica [s] | baza: ffmpeg [s] | kandydat: ffmpeg [s] | zajętość maszyny w Recording: baza / kandydat [%] |
|---|---|---|---|---|---|---|---|
| P1 | K7b | 1.688 | 1.438 | -0.250 | 1.094 | 0.922 | 19.3 / 12.5 |
| P2 | K7b | 0.547 | 0.828 | +0.281 | 0.734 | 1.172 | 10.6 / 11.3 |
| P3 | K7b | 1.156 | 2.016 | +0.860 | 0.891 | 0.891 | 11.9 / 12.6 |
| P4 | K7b | 0.750 | 2.000 | +1.250 | 0.719 | 1.062 | 10.1 / 14.3 |
| P5 | K7b | 0.609 | 1.250 | +0.641 | 0.891 | 1.062 | 10.9 / 12.3 |
| P6 | K7b | 2.141 | 1.688 | -0.453 | 1.109 | 0.859 | 20.3 / 19.4 |
| P7 | K7b | 1.125 | 1.203 | +0.078 | 0.734 | 0.891 | 10.5 / 11.5 |
| P8 | K7b | 0.578 | 1.047 | +0.469 | 0.641 | 0.641 | 10.2 / 10.0 |
| P9 | K7c | 1.766 | 0.703 | -1.063 | 1.547 | 0.953 | 22.3 / 8.2 |
| P10 | K7c | 1.594 | 0.484 | -1.110 | 0.797 | 0.859 | 18.9 / 8.9 |
| P11 | K7c | 0.531 | 1.531 | +1.000 | 0.625 | 0.766 | 8.8 / 9.0 |
| P12 | K7c | 1.219 | 1.438 | +0.219 | 1.000 | 0.844 | 14.2 / 8.6 |

Przedział niepewności: różnice par — mediana +0,25 s, 95 % przedział bootstrapu mediany −0,35…+0,75 s, 8 z 12 dodatnich. Analiza obciążenia maszyny: korelacja CPU workera w stanie ustalonym z zajętością całej maszyny r = 0,71 (24 przebiegi; w samej bazie r² = 0,86); po uwzględnieniu zajętości składnik „kandydat” w stanie ustalonym +0,36 s (se 0,14, t = 2,6). Nierozstrzygnięty dodatkowy koszt w stanie Recording: +0,19 s mediany (jednorazowy koszt przygotowania +0,047 s jest wyjaśniony; reszty nie wolno przedstawiać jako jednorazowego kosztu inicjalizacji). Ograniczenie L-288 otwarte do rozliczenia przed dopuszczeniem Instant Replay: dłuższe porównawcze nagrania, rozdzielenie kosztu inicjalizacji od kosztu pracy ciągłej, całkowity koszt workera i kodera. Odstępstwo nie jest zgodą na pogorszenie wydajności przyszłych implementacji.

## 15. Sesja 4 — rzeczywisty test anulowania w UI, oficjalne regresje, review (2026-12-15)

**Wznowienie.** HEAD = `origin/main` = zdalne `main` = `625e15f`; ContentHash `5E547BE4…4B44`; migawka `chk-task041-s3-end-20261215` Verify PASS i `DiffLive` identyczne; migawka wznowienia `chk-task041-s4-resume-20261215` (skrót `15667cfb8082`); rejestr zamrożonych artefaktów PASS (390 artefaktów, 87 generacji); binaria `bin-final2` zgodne z manifestem (8/8; manifest zawiera 16-znakowe prefiksy SHA-256, nie pełne skróty). Korekta księgi −630,3 s zaakceptowana przez koordynatora.

### 15.1 Rzeczywisty test Stop podczas rozruchu — UI (`mf-library`), rzeczywisty WGC (własne okno testowe `mf-capwin`) i rzeczywisty NVENC (`perf-results/task041/ui-cancel.ps1`, `ui-cancel-all.ps1`; dowody `ui-cancel-runs/`)
Dodatkowe kryterium DEWELOPERSKIE (autoryzowane przez koordynatora w sesji 4; **nie jest historycznie zamrożonym progiem**): od przyjętego Stop do końca przygotowania i sprzątnięcia zasobów ≤ 8 s; własne procesy pozostawione 0; stan końcowy UI ≠ „nagrywanie”; brak pliku przedstawianego jako udane nagranie. Kolejność ustalona przed uruchomieniem, każdy przebieg raz: I1 wstrzyknięte, N1 naturalny, I2 wstrzyknięte, N2 naturalny. Stop = ten sam wzorzec UIA `mf.rec.stop` (wspólna ścieżka poleceń), wciśnięty zaraz po pierwszym stanie przygotowania UI (`starting`). Tożsamość procesów: drzewo procesu `mf-library` (PID + czas utworzenia) uchwycone przed Stop; nic obcego nie było kończone.
| przebieg | rodzaj | helper | Stop → `ended` | Stop → wyjście workera | Stop → własne procesy zakończone | procesy pozostawione | stan końcowy UI | plik |
|---|---|---|---|---|---|---|---|---|
| N1 | naturalny (rzeczywisty koder) | `ffmpeg` (NVENC) | 193 ms | 199 ms | 204 ms | 0 | „Zakończono — zatrzymano przed rozpoczęciem nagrywania (oś czasu jeszcze nie istniała): to nie jest nagranie” | 34 188 B, jedyny obraz rozgrzewający (`seg-000000.mp4`), `ended` z `ok: false` |
| N2 | naturalny | `ffmpeg` | 191 ms | 198 ms | 204 ms | 0 | j.w. | j.w. |
| I1 | wstrzyknięte opóźnienie rozruchu (kontrolowany wolny start `mf-fake-encoder helper-slowstart`: 1,2 s bez czytania wejścia, potem rzeczywisty `ffmpeg`) | `mf-fake-encoder` → `ffmpeg` | 1 532 ms | 1 536 ms | 1 542 ms | 0 | j.w. | j.w. |
| I2 | wstrzyknięte | j.w. | 1 340 ms | 1 344 ms | 1 350 ms | 0 | j.w. | j.w. |
We wszystkich 4 przebiegach: polecenie Stop przyjęte (stany UI `starting` → `encoder-init` → `stopping` → `ended`, nigdy `recording`; brak wiersza `RECORDING`), przygotowanie zakończone (`ended`, powód `UserRequest`, `ok: false`, `captured_s` 0), worker zakończony, własne procesy (worker, helper, `conhost`) zakończone, 0 pozostawionych; **wszystkie czasy ≪ 8 s (maks. 1,54 s)**. **Rozróżnienie:** w przebiegach naturalnych rzeczywisty koder był już gotowy tuż przed Stop (wiersz `ENCODER-READY` w N1/N2), ale oś czasu `t0` jeszcze nie istniała — Stop zatrzymał sesję przed „Recording”; w przebiegach wstrzykniętych helper nie był gotowy w chwili Stop. Ścieżka 5-sekundowego oczekiwania na helpera, który nigdy nie stał się gotowy (`CANCEL_FINISH_MS`), **nie została wywołana w UI** (rzeczywisty `ffmpeg` po 1,2 s wolnego startu kończy się po zamknięciu wejścia): pokrywają ją wyłącznie testy silnika z sesji 2 (`helper-tree`, 5,06 s). Zwolnienie źródła: potwierdzone pośrednio — worker (który trzyma sesję WGC) zakończył się, a okno testowe `mf-capwin` pozostało własnością skryptu; niezależny odczyt uchwytu przechwytywania `NOT RUN`. **Plik:** w każdym przebiegu pozostaje 34 188-bajtowy plik z jednym obrazem rozgrzewającym; UI wprost nazywa go „nie nagraniem” (`ok: false`), nie jest przedstawiony jako udane nagranie i nie jest kasowany automatycznie (reguła: bez automatycznego usuwania). Dowód deweloperski na `bin-final2` (przed zamrożeniem generacji), nie oficjalna generacja.

### 15.2 Poprawki po review i końcowe binaria (`bin-final3`, generacja `rst-g1`)
Review niezależny (`perf-results/task041/review/review-s4.md`, lokalnie poza Git; agent tylko do odczytu, świeży kontekst): **0 × HIGH, 3 × MEDIUM, 9 × LOW**. Poprawione w kodzie (minimalnie, w zakresie rozruchu): **M1** `origin.set(t0)` tylko po gotowości kodera (źródło kończące się w przygotowaniu nie tworzy osi audio; asercja `origin.is_none()` w teście), **M2** kod wyjścia workera: start anulowany przed osią czasu nie jest sukcesem (`ok` wymaga `reached_recording()`), **L1** poprawiony fałszywy komentarz o koszcie znacznika (koszt ≈ 0,1 µs na klatkę — kandydat do diagnozy L-288, niemierzony osobno). Nie zmieniane, zapisane w [L-289](../KNOWN_ISSUES.md): M3 (skrót po utracie źródła w przygotowaniu = Stop; ADR poprawiony), L2 (blokada zapisu obrazu rozgrzewającego do pomocnika, który nigdy nie czyta wejścia: ≤ 15 s + ≤ 5 s), L4, L6–L8. Kontrole: `cargo fmt --check`, `clippy -D warnings` (3 crate'y) kod 0; testy `recording-core` 159 lib + 54 synthetic, `proc-job`, `capture-win` PASS (0 FAIL).
Nowe binaria `bin-final3` (SHA-256 w `bin-final3/SHA256.txt`; **wszystkie binaria różnią się od `bin-final2`**, także te bez zmian źródeł — kompilacja nie jest bajtowo powtarzalna) zamrożone jako generacja **`rst-g1`** (`perf-results/task041/frozen-rst-g1`, manifest `manifest-rst-g1.json`, migawka `gen-rst-g1`; 9 binariów, w tym `mf-monitor-sim` zbudowany tym samym wywołaniem cargo; 13 skryptów). **Ważność wcześniejszych dowodów:** zmiana `final2 → final3` obejmuje wyłącznie M1 (tylko koniec źródła przed gotowością), M2 (kod wyjścia anulowanego startu) i komentarz; pętla slotów, CFR, PTS i dźwięk bez zmian. Pomiary sesji 2–3 (K5 280 s, K7b/K7c, ciężki reżim, niezależne dekodowanie początku) pozostają pomiarami **`bin-final2`** i nie są przedstawiane jako pomiary `bin-final3`; wszystkie dowody oficjalne poniżej są z `rst-g1`.

### 15.3 Oficjalne regresje na `rst-g1` (każdy przebieg raz, nic nie powtarzano; wyniki `official/*-rst-g1.json`)
| regresja | skrypt (wersja utrzymywana) | wynik |
|---|---|---|
| LOC-1 (identyfikatory, teksty PL/EN, zmiana języka w nagrywaniu, restart, uszkodzony plik) | `measure-task037-loc.ps1 -Part all` | **24 PASS** |
| testy negatywne selftestu Window Picker | `measure-ui-picker.ps1 -Part neg` | **12 PASS** |
| Hotkeys PL (`all`) / EN (`app`) | `measure-ui-hotkeys.ps1` | **36 PASS / 18 PASS** |
| tryb monitora (blokada startu) PL / EN | `measure-ui-monitor.ps1 -Part ui` | **14 PASS / 14 PASS** |
| bezpieczeństwo i tożsamość źródeł (model źródła, odmowy) | `measure-task033-source.ps1 -Part 1` | **88 PASS** (Część 2 — regresja 1080p60 — nie uruchamiana; kryteria strat pokrywa `REG-34-I` poniżej) |
| rzeczywisty UI: start przyciskiem (3) i skrótem (3) | `ui-start.ps1` | 6/6: `CAPTURING` < `ENCODER-READY` < `RECORDING`, UI „Nagrywanie” w tym samym ms co wiersz `RECORDING` (opóźnienie 0 ms ≤ 250 ms), nigdy przed gotowością (K1/K2/K8) |
| rzeczywisty UI: Stop w rozruchu (WGC + NVENC, 2 naturalne + 2 z wstrzykniętym opóźnieniem) | `ui-cancel-all.ps1` | 4/4, §15.4 |
| A/V (scenariusz `av`, wszystkie kontrole) 2 × 30 s kandydat | `av-run3.ps1` (kopia `av-run2.ps1` ze ścieżką `rst-g1`; skrót `99c74012164c83b4`) | 2/2 PASS (31 kontroli): mediana +13,33 / +11,33 ms (baza z sesji 1: +9,17 / +6,50), Δ pary +4,2 / +4,8 ms ≤ 16,7 ms; max 13,83 / 15,67 ms; 24–25 par, 0 luk; kryterium dryfu (średnie trzecin) nie jest oceniane przy < 120 par; raportowany dryf pierwszy→ostatni: −0,06 / +2,88 ms |
| Window Picker — część `reg` (REG-34-I: 3 × 30 s 1080p60, braki ≤ 0,5 %) | `measure-ui-picker.ps1 -Part reg` | **42 PASS, 0 FAIL, 3 N/A** (koszt raportowany) — bez użycia odstępstwa D-266/D-279 |
| **Window Picker PL / EN — część `picker`** | `measure-ui-picker.ps1 -Part picker` | **146 PASS / 9 FAIL w każdym języku (razem 18 FAIL)** — §15.5 |
Audio: regresja audio i A/V = scenariusz `av` (2 × 30 s na `rst-g1`, 1 × 280 s na `bin-final2`, sesja 2). Pełny pakiet oficjalny Task 029–031 (`measure-task029…031-audio.ps1`) **`NOT RUN`** (nie ma go w wymaganiach PLAN K5).

### 15.4 Rzeczywisty Stop podczas rozruchu na `rst-g1` (po poprawkach; to samo kryterium deweloperskie ≤ 8 s, nie historycznie zamrożone)
| przebieg | rodzaj | Stop → `ended` | Stop → własne procesy zakończone | pozostawione | stan końcowy |
|---|---|---|---|---|---|
| ce333 | wstrzyknięty | 1 387 ms | 1 400 ms | 0 | `starting>encoder-init>stopping>ended`, `ok:false`, UserRequest |
| cd19d | naturalny | 199 ms | 211 ms | 0 | j.w. (`ENCODER-READY` bez osi czasu) |
| c8439 | wstrzyknięty | 1 370 ms | 1 379 ms | 0 | j.w. |
| c87c2 | naturalny | 195 ms | 206 ms | 0 | j.w. |
Maks. 1,40 s ≤ 8 s; UI nigdy w stanie `recording`; plik jednego obrazu rozgrzewającego (34 188 B) jest opisany w UI jako „nie nagranie”, `ended.ok = false`, a po poprawce M2 worker kończy się kodem 1 (wcześniej 0). Rozróżnienie wstrzyknięte/naturalne i ograniczenia (ścieżka 5 s `CANCEL_FINISH_MS` nie wywołana w UI; niezależny odczyt zwolnienia przechwytywania `NOT RUN`) — jak w §15.1; wyniki §15.1 (na `bin-final2`) zachowane jako deweloperskie.

### 15.5 Niepowodzenie: Window Picker `PICK-34-*/states` (18 FAIL) — rozliczenie (D-282, L-290)
Kryterium `states` skryptu `measure-ui-picker.ps1` (wersja utrzymywana v2, zapisane przed pierwszym przebiegiem oficjalnym Task 034) wymaga **dokładnej** sekwencji stanów UI `starting>recording>stopping>ended` (oraz wariantów `source-lost`). Zadanie Task 041 wprowadza z mocy wymagań (K1/K2, ADR 0071) nowy stan `encoder-init` między `starting` a `recording`, więc obserwowane sekwencje to `starting>encoder-init>recording>…`. **Weryfikacja:** po usunięciu `encoder-init` wszystkie 18 obserwowanych sekwencji jest równych oczekiwanym (analiza po fakcie, NIE zmiana werdyktu; `official/pick-pl-rst-g1.json`, `pick-en-rst-g1.json`). Pozostałe 146 + 146 kryteriów (pliki zdekodowane, brak cofnięć, tożsamość źródeł, odmowy, widoczność okien) PASS; `REG-34-I` PASS. Brak autoryzowanego odstępstwa; kryteria nie były i nie zostaną zmienione po zobaczeniu wyniku bez decyzji koordynatora. **Zatrzymano przed końcowym łańcuchem bramek.** Możliwe rozstrzygnięcia (do decyzji): (a) migracja utrzymywanego skryptu do wersji 3 z jawnie zarejestrowaną sekwencją `starting>encoder-init>recording>…` (nowa generacja i ponowny przebieg 2 × ≈ 270 s), (b) formalne odstępstwo dla 18 kryteriów `states` z zachowaniem FAIL.

### 15.6 Stan końcowych bramek i pozostałe dowody
`NOT RUN`: końcowy łańcuch (prywatność, szybkie kontrole, `check-docs -CommitDelta 1`, `test-publication`, `test-gates -CommitDelta 1`, Strict, integralność końcowa) — zatrzymanie z §15.5. Wykonano `check-docs -Mode All`: pierwszy przebieg FAIL (DOC-09: uszkodzony wiersz statusu w `PROJECT_STATE.md` — błąd mojej edycji dokumentu), po poprawce dokumentu drugi przebieg 10/10 PASS (kod 0); oba logi zachowane (`guard/run-check-docs-all-s4*.log`). Test zmiany języka w uruchomionym UI podczas przygotowania i nagrywania: część `switch` LOC-1 na `rst-g1` (zmiana PL→EN po 3 s nagrywania, **PASS**, `S-NO-SIDE`, `S-HOTKEY`, `S-FILE`) obejmuje nagrywanie; zmiana w trakcie samego przygotowania (< 0,6 s) — test modelu UI (`switching_the_language_during_the_preparation_and_the_recording_changes_only_the_text`, PASS), w uruchomionym UI `NOT RUN`. Osiem przebiegów K7c: oceny strat obrazu `NOT RUN`.

### 15.7 Budżet i księga (sesja 4)
Księga: korekta −630,3 s zaakceptowana. Stan na koniec etapu regresji: work 7 947 / 9 500 s (zostało 1 553 s), final 1 907 / 5 500 s (zostało 3 593 s); oficjalne przebiegi zapisane w puli `final` (rodzaj `official`, jak w Task 037). Nie przyznawano sobie budżetu.

## 16. Sesja 5 — Window Picker v3, L-289, generacja `rst-g2`, nowe FAIL `REG-34-I` (2026-12-15; D-283, L-289…L-293)

**Wznowienie i budżet.** HEAD = `origin/main` = zdalne `main` = `625e15f`; ContentHash `E9ABB8B6…DEFB`; migawki `chk-task041-s4-end-20261215` (Verify + DiffLive) i `chk-task041-s5-resume-20261215`; limity właściciela work 11 500 / final 10 000 s (razem 21 500). Plan i rezerwy przed kosztownymi operacjami: `perf-results/task041/PLAN-S5.md`.

### 16.1 Window Picker v3 (L-290) — wariant (a), bez odstępstwa
`measure-ui-picker.ps1` v3 wymaga stanu `encoder-init` i dodaje kontrakt cyklu życia (nagłówek skryptu, zarejestrowany przed oficjalnym przebiegiem): tabela dozwolonych przejść, `encoder-init` obowiązkowe przed pierwszym `recording`, kolejność linii worker CAPTURING < ENCODER-INIT < ENCODER-READY < RECORDING, `recording` tylko po ENCODER-READY i RECORDING własnej sesji; dokładne sekwencje `states`; pięć scenariuszy rzeczywistego UI z wstrzykniętym opóźnieniem (`injected`): anulowanie w `encoder-init`, anulowanie przy koderze, który nie czyta, zmiana języka w rozruchu, błąd kodera, utrata źródła w rozruchu. Ok. 40 mutantów samotestu. Wyniki deweloperskie nie są oficjalne (`dev/picker-v3-dev*.json`).

### 16.2 L-289 — rozliczenie (≤ 1000 s pracy)
* **L2 (pomocnik nie czyta wejścia):** deterministyczny `helper-nonreader`; PRZED naprawą Stop = 14,504 s (FAIL wobec 8 s); naprawa: skrócenie limitu zastoju zapisu do 5 s tylko gdy rozruch kończy się przed gotowością (obiekt Job, tożsamość procesu i ograniczone czekania bez zmian); PO: 4,494 s (test), 4,96–5,0 s w rzeczywistym UI (`PICK-41-CANCEL-NOREAD`, powód `Fault`).
* **Prawdziwość tekstu (review D1):** błąd przed osią czasu nie jest „Nagrywanie zakończone z błędem” — nowy tekst `rec.ended.start-failed` (PL/EN) + test.
* **M3 (skrót po utracie źródła w rozruchu):** `toggle_action` — skrót ignorowany w całym rozruchu; toggle bez sesji startuje wyłącznie wybrane źródło (nigdy inne); dowód jednostkowy.
* **Zwolnienie przechwytywania:** zewnętrznie — proces workera (właściciel sesji WGC) zniknął wg PID + czasu utworzenia; `left_pipeline` = 0 po anulowaniu, utracie w rozruchu i zawieszonym koderze.
* **Plik jednego obrazu po anulowaniu:** w prawdziwej bibliotece jest zwykłym klipem 34 ms (L-291) — niezmienione w tym zadaniu, decyzja projektowa.
* Rzeczywista zmiana języka w rozruchu (`PICK-41-LANG-PREP`, wstrzyknięty rozruch): kolejność `encoder-init` < `language` < stop, tekst nowego języka od razu, bez nowego stanu i drugiego workera.

### 16.3 Binaria i oficjalna generacja
`bin-final5` = `bin-final3` + L2 (`pipeline.rs`, `encode.rs`) + `toggle_action` i `start-failed` (`recorder_ui.rs`, `pl.lang`, `en.lang`); zamrożone jako **`rst-g2`** razem z `mf-fake-encoder.exe`. Dowody `rst-g1` dla monitorów, LOC-1, źródeł zostają jako dowód binariów `bin-final3` (nie powtarzane; różnice nie dotykają tych ścieżek). K5, K7b/K7c i porównania ciężkiego reżimu pozostają dowodem `bin-final2`; K7-CPU = FAIL (D-281).

| Przebieg (`official/*-rst-g2.json`) | wynik |
|---|---|
| Window Picker PL | 260 PASS / 0 FAIL |
| Window Picker EN | 260 PASS / 0 FAIL |
| NEG-34 (worker) | 12 PASS / 0 FAIL |
| Hotkeys PL (all) / EN (app) | 36 / 18 PASS |
| UI start przycisk / skrót, Stop w rozruchu (wstrzyknięty) | 3/3, 3/3 (`encoder-init` przed `recording`); Stop → koniec 1,44 s |
| Samotest oceniającego (PL, EN, NEG) | 0 chybionych (7 mutantów NEG sprawdzonych na dokumencie `neg`) |
| **REG-34-I** | **38 PASS / 4 FAIL** (nagrania 1 i 3: brakujące 0,78 %/1,17 %, powtórzenia 0,83 %/1,22 %, limit 0,5 %) |

### 16.4 Nowe obowiązkowe FAIL: REG-34-I (L-293) i zatrzymanie (D-275)
Kontrola diagnostyczna (nie oficjalna, nie powtórka do skutku): te same zamrożone binaria `rst-g1` uruchomione teraz → również 4 FAIL (0,61–0,78 %; dostarczenia 183/s, czas kopii +25 %); poranna `rst-g1` dała 42/42 PASS → ciężki reżim środowiskowy (L-205/L-286). Odstępstwa D-279/D-281 tego nie obejmują, **odstępstwa nie przyznano**. Zatrzymano przed: regresjami audio 029–031 (`NOT RUN`, ok. 1 620 s), łańcuchem bramek, publikacją.

### 16.5 Czego nie wykonano
Audio 029–031 na `rst-g2` (`NOT RUN`, D-275); `check-docs -CommitDelta 1`, `test-publication`, `test-gates`, Strict, integralność końcowa, publikacja commitu 38 (`NOT RUN`). Pełny zestaw testów po ostatniej zmianie testu `run_tree_helper` nie został powtórzony (L-292).

### 16.6 Review niezależny sesji 5 i budżet
`review/review-s5.md`: 0 HIGH / 2 MEDIUM (D1 poprawione, D2 rozliczone) / 4 LOW (D3, D4 poprawione; D5, D6 odnotowane). Budżet: work ≈ 10 000 / 11 500 s, final ≈ 3 500 / 10 000 s (stan dokładny w księdze).

## 17. Sesja 6 — L-291, A4, generacja `rst-g3`, publikacja zatrzymana (2026-12-15; D-284…D-288)

* **L-291 (D-285, ADR 0071 „Aktualizacja sesji 6”):** faza w manifeście; anulowany start bez Recording nie publikuje pliku i usuwa tylko własne pliki po zapisaniu manifestu; recovery klasyfikuje `PreparationOnly`. Testy: silnik, biblioteka, 4 mutanty, rzeczywiste UI. Podpuła 1200 s przekroczona (≈ 1380 s, w tym ≈ 660 s nieudanego opakowania cargo).
* **A4 / L-289 (D-286):** skrót w przygotowaniu — celowe naciśnięcie anuluje; zatrzymanie pomocnika ≈ 5 s; zniknięcie procesu ≠ niezależny pomiar zasobów WGC.
* **Przegląd niezależny:** 0 HIGH; poprawiono tautologię w teście i opis testu biblioteki; reszta → L-294.
* **Oficjalne regresje `rst-g3` (jeden przebieg każda):** PASS: NEG, UI start/cancel, LOC-1, Monitor UI PL/EN, źródła, Hotkeys PL/EN, Picker PL, AV 30 s ×2, aud1 (23/23). FAIL: Picker EN `MIN-SHORT/states` (L-296), REG-34-I 6 kryteriów (D-284), aud2 2 (jedno = znane D-225), aud3 2 (L-297). Łańcuch bramek i publikacja: NOT RUN (D-288).
* **Budżet:** `work` 14 593 / 13 500 s (błąd kategorii księgowania ≈ 1 830 s, L-297), `final` ≈ 4 600 / 12 000 s.

## 18. Sesja 7 — rozliczenia audio, Picker EN, kontrakt L-291; publikacja nadal zatrzymana (2026-12-16; D-289…D-293, L-298, L-299)

* **Wznowienie (rozkaz sekcja 1):** HEAD = `origin/main` = `625e15f`, 26 niepublikowanych wpisów, skrót zawartości, migawka `chk-task041-s6-end-20261215` (hash `60edf2dc8399`), generacje `rst-g1…g3` i `bin-final6` zgodne z manifestem; migawka wznowienia wykonana. Historia i FAIL zachowane.
* **Budżet (D-289):** korekta 1 831,0 s `work` → `final` (dwie linie `correction`, księga dopisywana, skrypt bez zmian), limity `work` 17 000 / `final` 14 500; przekroczenia historyczne zachowane. Kontrola i diagnostyka sesji 7 w `work` ≈ 2 600 s łącznie z szacunkiem 600 s na odczyt (limit sekcji 4: 2 000 s; L-297 ≈ 1 410 s, Picker ≈ 460 s), testy kontraktu w `final`.
* **REG-34-I (D-290):** odstępstwo D-284 rozszerzone na 6 wyników po sprawdzeniu rozruchu, tożsamości źródła (0 utrat, 0 odrzuconych podpięć), ciągłości pliku i rodzaju straty; wszystkie FAIL zachowane; limit 0,5 % bez zmian.
* **Kontrola audio L-297 (D-291):** baza `625e15f` zbudowana z `git archive` w osobnym katalogu, te same źródła sterownika, skrypt i FFmpeg; 6 kroków przeplatanych, każdy raz (plan `perf-results/task041/PLAN-S7-L297.md` sprzed pomiaru):
  * A/V: oficjalne +28,5 ms i dryf 25,1 ms niepowtórzone (4/4 PASS); przesunięcia przyjmują dwie wartości oddalone o klatkę 33,3 ms (kwantyzacja), stałe przesunięcie dodatnie występuje także w bazie.
  * Pierwszy znacznik źródła symulowanego odstaje ≈ 15–21 ms także w bazie (+20,7 / +20,9 ms).
  * Pamięć: nachylenie 2,541 (oficjalnie), 2,118 (baza, FAIL), −0,453 (kandydat); jeden skok 7,9 MiB = jeden bufor 1080p; pula ograniczona kodem; bez wniosku „wyciek” ani „nieszkodliwe” (L-299).
  * `P-sim-place-smooth--2500`: FAIL w bazie i u kandydata, ten sam mechanizm — wyłącznie zakres D-225/D-228/D-229/L-242, bez rozszerzenia.
  * **Nowe: L-298** — długi przebieg kandydata (kontrola): skok synchronizacji ≈ jedna klatka w połowie nagrania, przyczyna nieustalona, n = 1 na stronę; hipoteza H-A; bez odstępstwa.
* **Picker EN L-296 (D-292):** ślad oficjalny wskazuje obraz o innym rozmiarze tuż po powrocie (nie fizyczną utratę); kod identyczny z `625e15f`; pakiet diagnostyczny 55 cykli nie odtworzył zjawiska; poprawki brak; nierozstrzygnięte. Błąd opakowania: trzy nagrania poszły równolegle, a plik diagnostyczny trafił do `.log` w katalogu głównym (przeniesiony do `perf-results/task041/s7/`).
* **Kontrakt L-291/L-289/L-294 (testy na bieżącym drzewie):** silnik 58/58, biblioteka 2/2 (skan, ponowny skan, restart), recovery 4/4, UI 16/16 — anulowany start nie tworzy klipu, usuwane tylko własne pliki sesji, nagrany materiał odzyskiwalny, celowe naciśnięcie skrótu w przygotowaniu anuluje, powtarzanie tłumione. L-294 bez zmiany statusu; zniknięcie procesu ≠ pomiar zwolnienia WGC.
* **Zmiany produktu:** brak (bez przeglądu kodu, bez nowej generacji; `rst-g3` ważne). **Bramki i publikacja: NOT RUN** (D-293).

## 19. Sesja 8 — rozliczenie kandydata: L-298, L-299, L-296, mapa odstępstw (2026-12-16; D-294…D-299)

Rozkaz koordynatora: definitywne rozliczenie bieżącego kandydata bez nieograniczonych cykli diagnostycznych. **Kod produktu i testów bez zmian**; wszystkie wyniki pochodzą z danych i nagrań zachowanych (bez nowego przechwytywania). Dowody: `perf-results/task041/s8/` (`STAGE-A-PLAN.md`, `RESULTS-S8.md`, narzędzia `clickdet.py`, `analyze*.py`, `validate_synth.py`, `mem_scan.py`; poza opublikowanym drzewem).

### 19.1 Wznowienie i integralność (D-294)
HEAD = `origin/main` = zdalne `main` = `625e15f`; `chk-task041-s7-end-20261216` Verify PASS i DiffLive identyczne (676 plików, `7ccbeb798aa1`); pełny ContentHash `2F749DD2A89C95CC38EF7E30512310730ED28E3F44FA06629735B77FD680A9F7`; 26 nieopublikowanych wpisów; `rst-g1/g2/g3` i `bin-final6` nienaruszone (`frozen-registry` PASS, 422 artefakty); migawka wznowienia `chk-task041-s8-resume-20261216`.

### 19.2 Budżet (D-294)
Limity `work` 20 500, `final` 14 500; wejście 15 268 / 6 959. Incydent: 2 812,9 s oczekiwania na odpowiedź koordynatora zaksięgowane jako `work`; korekty księgi środowisko nie dopuściło, agent jej nie obchodził (`budget/OWNER-WAIT-NOTE-S8.md`) — czeka na potwierdzenie koordynatora. Wcześniejsze przekroczenia (L-297, podlimit L-291) pozostają odrębnymi incydentami.

### 19.3 L-298 — analiza istniejącego nagrania (D-295)
Niezależny detektor (zwalidowany na prawdzie odniesienia przez AAC 128k, zgodny z ewaluatorem 0,12 ms mediany) pokazał: krok A−S 29,0 → 39,5 ms jest fizyczny (audio–audio), ale ton 500 Hz ścieżki A jest ciągły (0,09 próbki w 280 s), liczniki produktu zerowe, ścieżka S na osi — **przesunęło się kliknięcie wewnątrz ciągłego strumienia A, nie próbki w produkcie**; znacznik obrazu przeskoczył o jedną klatkę w tej samej parze (kwantyzacja obrazu; nie przyczyna kroku audio); generator zgłosił niepewność własnego estymatora do 29,5 ms (> krok). Przyczyna w łańcuchu generator/silnik nierozstrzygnięta, częstość u kandydata vs bazy nieznana; wariant B nie uruchomiony (brak mocy statystycznej w 2 000 s). FAIL zachowany, bez odstępstwa; ograniczenie metody zarejestrowane — niezależne odniesienie czasowe przed Instant Replay.

### 19.4 L-299 — pamięć (D-297)
Trzy nachylenia (+2,541 / +2,118 / −0,453 MiB/min) = położenie skoków o jeden bufor 1080p (7,91 MiB) w oknie regresji, po usunięciu skoków 0,01–0,06 MiB/min; zgodne z `BufferPool::take()` rozmiarem i ścieżką kodu (nie licznikiem). Strukturalna granica własnych buforów obrazu: ≤ 19 (150 MiB) w stanie ustalonym, ≤ 24 (190 MiB) przy rozruchu, przy założeniach 1080p BGRA i `--queue 8`; **to nie granica pamięci procesu** (WGC, sterownik, FFmpeg 333–439 MiB nieograniczone analizą). Brak dowodu nieograniczonego wzrostu → formalnie otwarte ograniczenie commita 38; wielogodzinny test przed Instant Replay.

### 19.5 Mapa rozliczeń wszystkich wyników innych niż PASS
| Pozycja | Status | Rozliczenie |
|---|---|---|
| `REG-34-I` × 6 (`rst-g3`) | FAIL | D-284, D-290 (bez zmian) |
| Picker EN `MIN-SHORT/states` | FAIL (259/1) | D-298 — odstępstwo tylko dla tego wyniku; L-296 otwarte |
| `P-sim-place-smooth--2500` | FAIL | D-228, D-229, L-242 (znany artefakt kodeka; 51,7 dB vs 52,5 w `aud-g5`) |
| `P-sim-place-smooth-kind--2500` | FAIL | D-296 (kwantyzacja do klatki; potwierdzenie koordynatora w sesji 8) |
| `sim-marker-spread` (`L-sim-drift`) | FAIL | D-296 (wyłącznie pierwszy znacznik; to samo w bazie) |
| `L-worker-private-slope` | FAIL | D-297 (otwarte ograniczenie; L-299) |
| L-298 (kontrola) | FAIL | D-295 (ograniczenie metody; FAIL zachowany) |
| K7-CPU, K3(iv), L-287, L-288, L-294 | wg rejestru | D-281, D-279 i wcześniejsze — bez zmian |

### 19.6 L-296 (D-298)
Siedem warunków odstępstwa potwierdzonych na istniejących dowodach oficjalnych (tożsamość, brak innego okna i obcego obrazu, brak nieautoryzowanego przechwytywania, prywatność, plik nienaruszony, rzeczywisty powrót). Wynik 259/1 zachowany; 55 cykli bez odtworzenia i osłabienie diagnostyki przez równoległe przebiegi zachowane; przyczyna nieudowodniona; L-296 otwarte.

### 19.7 Ważność dowodów, review i bramki
Kod nie zmienił się względem `chk-task041-s7-end-20261216`, więc `rst-g3` (`bin-final6`) jest ważne dla bieżącego kodu, a zmiany wyłącznie dokumentacji nie unieważniają pomiarów (EVIDENCE §4b pkt 3); nowych generacji ani regresji nie wykonywano. Przegląd niezależny końcowego zakresu (D-300): pięć uwag `nit`, zarejestrowane jako L-300…L-303, kod bez zmian (poprawka unieważniłaby `rst-g3`). Łańcuch bramek i publikacja: `perf-results/task041/final8/` i `git log` (ten dokument nie zapisuje wyniku, który powstaje po jego zamrożeniu).

### 19.8 Strict i poprawka fixture'u (D-301, L-304)
Łańcuch `final8` (drugie przejście po naprawie odnośnika DOC-03): quick, `check-docs`, test-publication, **test-gates PASS**; **Strict FAIL w Q-10** (`a_change_while_arming_and_a_later_change_are_both_recorded_in_order`). Przyczyna: fixture `ArmingFeed` liczył późniejszą zmianę od odczytu na początku oczekiwania na koder (od ADR 0071 źródło jest odpytywane podczas oczekiwania); przy zimnym starcie > 1 s zmiana wpadała w rozgrzewkę i była poprawnie niesiona. Poprawiono wyłącznie fixture (odniesienie = faza `Recording`), asercje i kod produktu bez zmian. Ponowny Strict na ostatecznym drzewie: `perf-results/task041/final8b/`. Dowód test-gates PASS dotyczy drzewa poprzedzającego (jeden plik testowy + dokumentacja różnicy) — budżet nie pozwala na jego powtórzenie.

## Retrospektywa (≤ 10 linii)

- Dobrze: plan i kryteria zamrożone przed kodem; mutanty i dwa przeglądy wychwyciły realne błędy (cykliczne oczekiwanie nie wystąpiło, ale brakowało granicy ostatecznej i anulowania przy kodzie 1).
- Źle: synchronizacja księgi zegarem ściennym nakładała się na wpisy poleceń (podwójne liczenie ≈ 407 s) i skróciła realny budżet; sonda szczytu pamięci nie działała i nie sprawdziłem jej na przebiegu próbnym.
- Następnym razem: sprawdzić skrypt pomiarowy na jednym przebiegu przed serią; jedna metoda księgowania; zarezerwować budżet na A/V 300 s przed rozpoczęciem przeglądów.
- Sesja 2: dobrze — słaby test „brak sierot” po prostu przestał być przekonujący po dopisaniu testu z prawdziwymi procesami i wykrył realne 60 s oczekiwania na Stop; sonda ma samotest NO_DATA/SAMPLER_ERROR/OK. Źle — wadliwy `ValidateSet` w skrypcie serii kosztował ≈ 150 s (nie sprawdziłem skryptu na jednym przebiegu przed serią — powtórzenie błędu z sesji 1); metryka `slot1_minus_span_first` była tautologiczna i przeszła przez przegląd.
- Sesja 3: dobrze — plan K7-CPU zapisany przed czterema dodatkowymi parami, reguła decyzji nie zmieniona po wynikach; jednorazowy koszt przygotowania wyjaśniony kodem i liczbą kopii. Źle — brak profilowania CPU workera w stanie ustalonym: przyczyna +0,19 s nieustalona, a rozrzut środowiska (0,5–2,1 s) jest większy od limitu; następnym razem w planie K7 przewidzieć pomiar CPU na stałym obciążeniu (np. ≥ 60 s) i zmienną towarzyszącą od razu.
- Sesja 4: dobrze — review niezależny znalazł dwie realne wady (M1, M2) przed zamrożeniem; test UI dla Stop w rozruchu zadziałał bez zmiany produktu. Źle — nie sprawdziłem na początku zadania, czy historyczne kryteria skryptów UI (dokładne sekwencje stanów) znają nowy stan `encoder-init`; przy dodawaniu stanu UI należy od razu zaplanować migrację utrzymywanych skryptów (nowa generacja) i zarejestrować ją przed przebiegiem oficjalnym.
- Sesja 5: dobrze — kontrakt Pickera zarejestrowany przed oficjalnym przebiegiem, mutanty i kontrola diagnostyczna wskazały środowisko (nie kod) jako źródło FAIL `REG-34-I`; deterministyczny `helper-nonreader` pokazał realne 14,5 s. Źle — brak czasu na test skrótu w rzeczywistym UI i na audio 029–031; kolejna sesja nie powinna uruchamiać `REG-34-I` w ciężkim reżimie bez decyzji o odstępstwie.

- Sesja 7: dobrze — plan kontroli zapisany przed pomiarem, baza zbudowana osobno bez dotykania drzewa, każdy krok raz; kontrola rozdzieliła oficjalne FAIL na „także w bazie” (pamięć, pierwszy znacznik, kodek) i jedno nowe (L-298). Źle — trzy nagrania Pickera poszły równolegle przez `;` w `-ArgumentList` (czas = obciążenie), ścieżka pliku diagnostycznego była zepsuta i zaśmieciła katalog główny; własny detektor znaczników nie zadziałał i przerwałem go zamiast zgadywać. Następnym razem: skrypt-opakowanie zamiast listy poleceń, przebieg próbny przed diagnostycznym, w długim przebiegu zachować plik znaczników.
- Sesja 8: dobrze — detektor zwalidowany na prawdzie odniesienia (w tym kontrole negatywne) zanim stał się dowodem; plan i hipotezy zapisane przed uruchomieniem; analiza istniejących danych rozdzieliła ścieżkę audio (ciągła) od kliknięcia generatora i od kwantyzacji obrazu. Źle — zaksięgowałem czas oczekiwania na odpowiedź koordynatora jako pracę (synchronizacja zegarem ściennym przez pytanie interaktywne; korekty księgi nie mogłem wykonać). Następnym razem: nie księgować interaktywnych oczekiwań (znacznik przed pytaniem) i sprawdzać, czy pozycja nie leży poza wyliczeniem rozkazu, przed pracą nad dokumentami, nie po niej.
