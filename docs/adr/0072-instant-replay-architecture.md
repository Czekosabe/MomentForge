# ADR 0072 — Architektura Instant Replay: segmentowany bufor kołowy, zapis klipu bez zatrzymania przechwytywania i rozdzielenie od transportu znaczników czasu (D-305)

Status: **PROPONOWANY** (agent, Task 043, 2026-12-16; do oceny koordynatora). **Bez implementacji w produkcie.** Dotyczy wymagań [REQ-REP-01…16](../REQUIREMENTS.md) (D-304), [L-306…L-309](../KNOWN_ISSUES.md) oraz propozycji z Task 042 (osie czasu A/B/C/D). Plan i kryteria badania zamrożone przed pierwszym uruchomieniem (`perf-results/task043/PLAN.md`, skrót SHA-256 `cb15617f…`); dowody surowe w `perf-results/task043/results/` (poza Git), skrypty w `perf-results/task043/proto/`. Raport: [TASK043](../phases/PRODUCT_REQUIREMENTS_TIMESTAMP_TRANSPORT_TASK043.md).

## Kontekst

Instant Replay (C) jest głównym scenariuszem produktu (REQ-REP-07): przechwytywanie trwa w tle do ograniczonego bufora, a skrót zapisuje **dokładnie ostatnie X minut** poprzedzające przyjęcie polecenia (REQ-REP-10), bez zatrzymywania przechwytywania (REQ-REP-14), bez nieograniczonego wzrostu pamięci i dysku oraz bez utrwalania obrazu poza buforem (REQ-REP-15). Task 042 zaproponował docelowo oś źródłową (C: znaczniki per klatka w buforze, CFR tylko przy eksporcie) i zostawił otwarte pytanie, **jak znaczniki dotrą do kodera**. Task 043 to pytanie bada i sprawdza założenia cięcia klipu, których Task 042 nie rozstrzygnął.

## Weryfikacja wniosków Task 042 wobec ostatecznego kodu Task 041

| Twierdzenie Task 042 | Stan wobec kodu po Task 041 (commit 38) | Dowód |
|---|---|---|
| Potok `rawvideo` BGRA nie niesie znaczników; stały `-framerate` | **Aktualne.** `video_args` nadal używa `-f rawvideo -pix_fmt bgra -framerate <fps> -i pipe:0`, NVENC `-rc cbr -bf 0`, `-g fps×fragment_seconds`, `-movflags frag_keyframe+empty_moov+default_base_moof`. | odczyt `crates/recording-core/src/encode.rs` (`video_args`, `mux_segment`), poziom dowodu 3 |
| Fragment MP4 = GOP (`fragment_seconds`) | **Aktualne**, `-g` = liczba klatek GOP, nie czas. | jw. |
| Remuks `mux_segment`: `-c:v copy`, AAC, `+faststart` | **Aktualne.** | jw. |
| „Dziś `t0` po gotowości kodera i po wyrównaniu fazy slotów; slot 0 = obraz rozgrzewający” | **Zmienione przez ADR 0071** (oś publikowana po nagłówku kodera; obrazy rozgrzewki: najnowszy przenoszony raz). Wnioski o stratach rozruchu nie są już opisem obecnego kodu. | [ADR 0071](0071-recording-startup-readiness.md) |
| P1 (≈ 1,7 % slotów to powtórzenia; 3,4 % w ciężkim reżimie) z 24 śladów sprzed Task 041 | **NOT RUN (RE-VERIFY).** Ślady są sprzed ADR 0071; ponowny pomiar wymaga rzeczywistych przechwyceń własnych okien (poza zakresem tego zadania). Rząd wielkości traktować jako orientacyjny. | `perf-results/task042/03-PROTOTYP-WYNIKI.md` |

## Fakty zmierzone w Task 043 (dane syntetyczne, FFmpeg 8.1 LGPL, `h264_nvenc` CBR jak w produkcie, 640×360)

| ID | Pytanie | Wynik | Status wobec zamrożonego kryterium |
|---|---|---|---|
| E-T1 / C3 | Własny, minimalny muxer NUT → `ffmpeg -f nut -i pipe:0` | Po 4 poprawkach (maks. `msb_pts_shift` 15; `max_distance` obcinane do 65 536 B; nagłówek z sumą kontrolną dla klatek > 2×`max_distance`; `max_pts_distance`) demuxer nadal zgłasza „Last frame must have been damaged” dla klatek > 65 536 B i gubi co drugą (1672 z 3343 obrazów). Klatka 57 600 B: 40/40 bez ostrzeżeń. **Własny muxer NUT FFmpeg dla klatek 640×360: 0 ostrzeżeń** (20/20). | **BLOCKED** (reguła stopu planu po 4 poprawkach); przyczyna w moim prototypie nieustalona; format sam w sobie nie jest wykluczony |
| E-T2 / C2 | Znaczniki z zegara ściennego w potoku `rawvideo` (`-use_wallclock_as_timestamps 1`), 20 s, bezczynnie i przy obciążeniu CPU | `-framerate 90000`: p95 błędu **0,32 ms / 3,75 ms**, 0 cofnięć i remisów, **ale** rozmiar CBR niestabilny (6,9 MB i 59,9 MB dla 20 s identycznych klatek; cel ≈ 10 MB). `-framerate 60` + `-enc_time_base 1/90000`: rozmiar stabilny (3,70 Mb/s), **ale** znaczniki skwantowane do siatki 1/60 s (p95 **8,5 / 9,7 ms**). Wariant `-r 60` odrzucony przez FFmpeg (sprzeczny z `passthrough`). Odchylenia maks. 150–580 ms wyłącznie w początkowych obrazach (rozruch kodera). | K2 (p95 ≤ 5 ms): **PASS** dla `framerate 90000`, **FAIL** dla `framerate 60`; żaden zmierzony wariant nie spełnia jednocześnie K2 i stabilnego rozmiaru CBR |
| E-T3 | Remisy i cofnięcia znaczników w transporcie C3 | zależne od C3 | **NOT RUN** |
| E-T4 | Cięcie kopiowaniem strumienia (`-ss S -i f -t X -c copy`) na pliku formatu produktu, X = 30 s (8 cięć) i 60 s (3 cięcia), początek względem klatki kluczowej od −1 do +59 | Obraz pierwszy, ostatni i liczba obrazów dokładne w **11/11** (widok FFmpeg honorujący listę edycji); początek audio względem wideo 0,0 ms; koniec audio −10,6…+23,0 ms. W obu zbadanych klipach plik zawiera **59 ukrytych obrazów (≈ 1 s) przed żądanym początkiem**, skrócone wyłącznie listą edycji (`elst`). | K4 wideo: **PASS (11/11)** w widoku FFmpeg; K4 audio (≤ 21,4 ms): **FAIL w 1 z 11 (22,98 ms)**; zgodność w odtwarzaczach i edytorach **NOT RUN** |
| E-T5 | Ponowne kodowanie wyłącznie fragmentów granicznych (głowa i ogon), środek kopiowany, szew przez `concat` | Tożsamość obrazów i liczba **dokładne w 2/2** (kod numeru obrazu w pasku); czas ≈ 1,2 s wall na klip 30 s; czasy wyświetlania na szwach różnią się od źródła do ≈ 0,48 s (VFR); bez audio | K5 informacyjne; **nie jest funkcją produktu (D-120, D-125)** |
| E-T6 | Dryf A/V na 120 s | przesunięcie 0,0 ms (start) → 0,17 ms (koniec) | **PASS** z ograniczeniem: obie ścieżki z jednego zegara narzędzia, nie zegarów rzeczywistego przechwytywania |
| E-T7 | Odzyskiwanie po awarii | Obcięcie `.part` w 25 %, 50 % (w środku fragmentu), 90 %: dekodowanych **≥** klatek niż w pełnych fragmentach (np. 835 vs 780), dekoder z `-xerror` kończy z błędem na ostatnim nieukończonym fragmencie. Zabicie kodera po 481 wysłanych klatkach: w pliku 408 (utrata 73 klatek = 1,22 s; fragment 60 + opóźnienie kodera ≈ 13 klatek). | K7 (utrata ≤ fragment + 1 obraz): **FAIL (73 > 61)**; ograniczenie: potok i kolejka kodera |
| E-T8 | Eksport CFR z VFR (ponowne kodowanie), 60 s, 640×360 | 3,38 s wall, 31,0 MB | informacyjne; 1080p60 **NOT RUN** |
| — | Rozmiar CBR dla źródła VFR z `concat` (nominalny `framerate` 90000) | 55,8 MB / 60 s (7,4 Mb/s) wobec 4 Mb/s celu i 31,0 MB po eksporcie CFR | **nieobjaśnione** (patrz ryzyka) |

Liczba wywołań FFmpeg/ffprobe: **93 z limitu 120** (plan: ≈ 75, maks. 95 w tabeli); każde zapisane w `results/calls.log` (jedno przerwane przeze mnie wywołanie dopisano ręcznie).

## Rozważone warianty transportu znaczników

| Kryterium | C1 rawvideo + CFR (obecny) | C2 rawvideo + zegar ścienny | C3 NUT z aplikacji do potoku | C4 libavformat/libavcodec w procesie | C5 plik znaczników obok |
|---|---|---|---|---|---|
| Zachowanie rzeczywistych klatek | slot = najnowszy obraz; ≈ 1,7 % powtórzeń (orient.) | wszystkie przekazane | wszystkie (w zasadzie) | wszystkie | nie dociera do kodera |
| PTS/DTS | stały krok | zmierzono: p95 0,3–3,8 ms (wariant 90000) lub kwantyzacja 1/60 s | nie wykazano (BLOCKED) | pełna kontrola | — |
| Synchronizacja A/V | oś wspólna po gotowości kodera (ADR 0071) | znacznik = chwila odczytu przez kodera, nie przechwycenia: opóźnienie potoku i wybuchy przy rozruchu (150–580 ms) | oś źródłowa możliwa | oś źródłowa możliwa | wymaga przepisania PTS w remuksie |
| Powtórzenia / niemonotoniczne | brak | 0 w zmierzonych przebiegach | reguła remisów wymagana (Task 042 P2) | reguła po stronie aplikacji | jw. |
| Opóźnienie, CPU/GPU/RAM | zmierzone w Task 041 | bez dodatkowego kosztu zmierzonego | koszt muxowania po stronie nagrywarki (Rust); nie mierzono | koszt w procesie; mniej kopii | pomijalny |
| Kompatybilność odtwarzania i odzyskiwanie | jak dziś | jak dziś | wyjście nadal MP4 produktu | jak C3 | — |
| Zależności i licencje | brak | brak | własny kod albo ponowne użycie istniejącego | **FFI + `unsafe` + ADR + UNSAFE_INVENTORY; dystrybucja DLL (D-011: bez publikacji DLL FFmpeg)**; analiza dokumentacji pierwotnej (nagłówki `libavformat`) bez prototypu | brak |
| Status w Task 043 | punkt odniesienia | zmierzone, rozmiar CBR vs dokładność w konflikcie | **BLOCKED** | **NOT RUN** (tylko analiza) | odrzucony analitycznie |

## Decyzja (proponowana)

1. **Architektura Instant Replay oddzielona od transportu znaczników.** Wymagania REQ-REP-10 i REQ-REP-11 dotyczą granic obrazu i próbki, a nie zmiennej częstotliwości klatek: zapis „ostatnie X minut” z dokładnością do slotu (1/fps) spełnia je także przy stałym kroku. Zysk z VFR (≈ 1,7–3,4 % slotów, orient.) jest mały wobec ryzyka zmiany modelu sygnału. Dlatego **Instant Replay v1 buduje się na obecnym modelu CFR + Slots (A)**, a oś źródłowa (C z Task 042) pozostaje **opcjonalnym, odrębnie bramkowanym ulepszeniem** po wykazaniu transportu. Zmienia to rekomendację Task 042 („docelowo C”) tylko co do kolejności, nie co do kierunku.
2. **Bufor:** segmenty fragmentowanego MP4 o długości GOP (`fragment_seconds`), pliki segmentów w katalogu bufora oddzielnym od klipów, indeks segmentów (zakres czasu, rozmiar, stan „zajęty przez zapis”), rotacja i usuwanie przeterminowanych danych według limitu czasu i bajtów, segmenty używane przez zapisywany klip chronione do końca zapisu. Zapis klipu czyta segmenty, **nie zatrzymuje kodera** (REQ-REP-14).
3. **Klip:** koniec = chwila przyjęcia polecenia (znacznik osi), wybór segmentów pokrywających `[T−X, T]`, kopiowanie strumienia z cięciem końca co do obrazu (dokładne w 11/11) i **początkiem ustawionym listą edycji** (dokładny obraz w widoku FFmpeg). **Ukryty pre-roll do ≈ 1 s w pliku** jest ryzykiem REQ-REP-10 dla odtwarzaczy i edytorów ignorujących listę edycji — **nie zbadano ich (NOT RUN)**; do czasu weryfikacji nie wolno deklarować „dokładnego początku” poza widokiem FFmpeg (REQ-REP-11).
4. **Decyzja właściciela/koordynatora (otwarta, nie rozstrzygam):** jeśli odtwarzacze nie honorują listy edycji, jedyna zmierzona alternatywa to **ponowne kodowanie wyłącznie głowy klipu** (≈ 0,45 s/klip 640×360, obrazy identyczne), co jest smart renderingiem sprzecznym z [D-120/D-125](../DECISIONS.md) (nie funkcja produktu). Wymaga osobnej decyzji; bez niej Instant Replay deklaruje dokładność wg pkt 3.
5. **Odzyskiwanie:** udokumentować granicę utraty ≈ fragment + opóźnienie kodera (zmierzone 1,22 s); kryterium „≤ fragment + 1 obraz” nie jest spełnione i **nie powinno być obiecywane**. Segment bufora po awarii jest odtwarzalny do ostatniego pełnego fragmentu (dekoder zwraca także część niepełnego).
6. **Transport znaczników (jeśli oś źródłowa będzie kontynuowana):** kolejność badań — (i) poprawny zapis NUT (porównanie z własnym muxerem FFmpeg, który dla dużych klatek jest czysty), (ii) analiza C4 jako ostatnia deska ratunku (`unsafe`, licencja, D-011). C2 odrzucony jako docelowy: nie łączy dokładności znaczników z przewidywalnym rozmiarem CBR (wymaganie REQ-REP-15).

## Konsekwencje

* Implementacja Instant Replay może ruszyć bez rozstrzygnięcia transportu; wymaga osobnego zadania z własnymi kryteriami (bufor, zapis klipu, awaria, dysk pełny, nakładające się zapisy, źródło zmienione, audio niezależne).
* Pozostaje otwarte pytanie nieprzewidywalnego rozmiaru CBR przy nominalnym `framerate` 90000 (6,9–59,9 MB dla identycznych 20 s) — **ryzyko dla limitów bufora**, jeśli którykolwiek wariant z nominalną szybkością ≠ szybkość przechwytywania trafi do produktu.
* Wszystkie pomiary na 640×360 syntetycznych; **1080p60, długie klipy, B-klatki, odtwarzacze, edytory, rzeczywiste przechwytywanie: NOT RUN**.

## Odrzucone

* Wniosek „oś źródłowa rozwiąże L-205/L-286” — nie ma dowodu (Task 042 §4 pkt 5).
* Założenie dokładnego cięcia kopiowaniem strumienia bez listy edycji — **zmierzone**: bez niej (metody `-ss` po `-i`, `-avoid_negative_ts`, `-copyts`) początek jest przesunięty o 1–59 obrazów (Task 042 E2c).
