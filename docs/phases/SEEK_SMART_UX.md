# Task 020 — Smart rendering feasibility, playback responsiveness, desktop UX (raport fazy)

> Status: **WYKONANE lokalnie; do przeglądu koordynatora** (stan na 2026-12-07). Wyniki liczbowe z prywatnych kopii R01–R05 są podane bez nazw plików i skrótów źródeł; surowe wyniki w `perf-results/task020/` (ignorowane przez Git). Statusy wyłącznie PASS / FAIL / BLOCKED / NOT RUN / N/A. **Nic w tym raporcie nie jest deklaracją ukończenia funkcji produktu.**

## 1. SEEK-R02 — kryteria zarejestrowane PRZED przebiegiem oficjalnym

Materiały: R04 (L-142; High, B-ramki, ok. 89 Mb/s, GOP ≈ 8,3 s, 3 IDR, brak obrazów wiodących = zamknięty GOP w skutku) oraz kontrola R03 (Main, ≈ 2 Mb/s, GOP 2 s). Prywatne kopie autoryzowane (R01–R05); wyniki liczbowe bez nazw plików i skrótów źródeł.
Warianty (osobne procesy, zimny start, bez audio, watcher wyłączony): `exact-pre2500` (stan sprzed zmiany: odstęp 2,5 s przed celem), `exact-pre0` (kandydat: bez odstępu, dopuszczalny tylko dla strumienia z dowodem zamkniętego GOP), `preview` (szybki podgląd podczas przeciągania; osobno od dokładnych), `burst` (12 podglądów + dokładny cel, warianty z odstępem 2500 i 0).
Serie: ≥ 20 przeskoków na wariant i materiał (10 celów × 2 powtórzenia; bliskie i dalekie od punktów dostępu, w przód i w tył, powtarzane).

| Id | Kryterium | Status gdy niespełnione |
|---|---|---|
| S1 | Warianty dokładne i `burst`: każdy przeskok dostarcza klatkę o PTS ≥ cel i < cel + 34 ms (jedna klatka przy 30 kl./s), 0 limitów czasu | FAIL (wariant odrzucony) |
| S2 | `exact-pre0` na R04: mediana opóźnienia UI ≤ 0,75 × mediana `exact-pre2500`, a p95 nie gorsze niż p95 `exact-pre2500` + 5 % | brak poprawy → zmiana nie jest przyjęta |
| S3 | `exact-pre0` na kontroli R03: mediana nie gorsza o > 10 % | regresja → odrzucone |
| S4 | `preview`: mediana opóźnienia < mediana `exact-pre0` tego samego materiału; odchyłka (przed celem) raportowana osobno, NIE jest liczona jako dokładność | brak zysku → podgląd nie jest wartością |
| S5 | `burst` (po scaleniu): mediana opóźnienia ≤ 1,5 × mediana `exact-pre0`; odpowiedź pod znacznikiem celu zawsze od dokładnego przeskoku (S1) | FAIL |
| S6 | Pamięć procesu na końcu serii vs początek: wzrost prywatnych bajtów ≤ 50 MiB (ograniczoność), raportowane razem z klatkami UI | FAIL |
| S7 | Poprawność obrazu (brak uszkodzonej klatki): bramka PLY-03R (0 niezgodności z odniesieniem) dla domyślnej ścieżki produktu; odstęp 0 wolno stosować wyłącznie przy dowodzie zamkniętego GOP (wynik PLY-03R z `MF_SEEK_PREROLL_MS=0` na plikach z otwartym GOP: 3 z 258 niezgodności → odstęp pozostaje domyślnie dla strumieni bez dowodu) | — |

Opóźnienie = od żądania do wgrania klatki tego żądania przez UI (nie jest to fizyczna prezentacja). GPU: NOT RUN, jeśli nie zmierzone.
Kryteriów nie zmienia się po zobaczeniu wyników.

## 1b. SEEK-R02 (końcowy, ścieżka produktu) — kryteria zarejestrowane PRZED przebiegiem (po wyniku S2 FAIL zmiany SEEK-R02 g1)

Powód nowego wpisu: przebieg g1 mierzył wariant z nadpisaniem środowiska (`MF_SEEK_PREROLL_MS`), a mechanizm produktu (automatyczny dowód „bez obrazów wiodących” dla MP4 bez tablicy `ctts` oraz dowód edytora) działa inaczej; pamięć w g1 nie została odczytana (błąd skryptu: lista `mem` zamiast kroków). Kryteria S1–S6 pozostają bez zmian i **wynik S2 FAIL z g1 pozostaje zapisany**.

| Id | Kryterium (ścieżka produktu, bez nadpisań) |
|---|---|
| F1 | `exact-default` na R03 (MP4 bez `ctts` → dowód): mediana opóźnienia ≤ 0,75 × mediana `exact-pre2500` z g1 (275 ms) |
| F2 | `exact-default` na R04 (B-klatki, `ctts` → odstęp zachowany): mediana w granicach ±10 % mediany `exact-pre2500` z g1 (1293 ms) — brak regresji i brak niezamierzonego wyłączenia odstępu |
| F3 | S1 (poprawność klatki: PTS ≥ cel i < cel + 34 ms, 0 limitów czasu) dla `exact-default` i `burst-default` |
| F4 | S6: wzrost pamięci prywatnej od `seek_series_start` do `seek_series_end` ≤ 50 MiB (oba materiały i trzy warianty) |

## 2. SEEK — wyniki

### 2.1 Przyczyna powolnego seeku na R04 (L-142) — SEEK-R01

Rozkład jednego dokładnego seeku (`mf-seekprobe`, ten sam Source Reader co w odtwarzaczu, bez prezentera/UI/audio), R04 vs R03:
- **R04** (High, B-ramki, ≈ 89 Mb/s, GOP 8,33 s, 3 IDR, 0 obrazów wiodących): Source Reader ląduje na IDR **przed** celem; liczba klatek dekodowanych do celu = odległość od IDR (do ≈ 250 klatek); koszt ≈ opóźnienie pierwszej próbki + klatki × ≈ 5 ms (dekodowanie ograniczone bitrate'em, nie CPU/GPU-bound przez UI). Najgorsze cele (tuż przed kolejnym IDR) ≈ 1,5 s — to **fizyka struktury GOP**, nie błąd prezentacji.
- **R03** (Main, ≈ 2 Mb/s, GOP 2 s): ≤ 60 klatek do celu, ≈ 0,3 s z odstępem 2,5 s, ≈ 0,02–0,07 s bez odstępu.
- Odstęp wstępny 2,5 s (`EXACT_PREROLL_MS`, chroni strumienie z otwartym GOP — PLY-03R) **dokłada** dodatkowo ≈ 75 klatek dekodowania przy celach tuż za IDR. Pominięcie go jest dozwolone **wyłącznie z dowodem braku obrazów wiodących**.

### 2.2 Wprowadzona zmiana (ograniczona, bez cichej zmiany backendu)

1. **Podgląd podczas przeciągania suwaka (szybki, „najbliższa klatka kluczowa”), dokładny seek po puszczeniu** — oba w bibliotece i edytorze; klatka podglądu NIGDY nie jest prezentowana jako wynik nowszego dokładnego seeku (generacje; `Stale`), a odpowiedź na dokładne żądanie zawsze pochodzi z dokładnego seeku. Scalanie sąsiednich seeków w kolejce (`coalesce_seeks`; zachowany najnowszy), limit 80/120 ms na nadawcę, kolejka opróżniana w każdej iteracji (brak nieograniczonego wzrostu). Odchyłka podglądu jest raportowana osobno i **nie** jest liczona jako dokładność.
2. **Pominięcie odstępu 2,5 s tylko z dowodem:** (a) MP4 bez tablicy `ctts` i z niepustą tablicą próbek (`stsz` > 0) ⇒ kolejność dekodowania = kolejność prezentacji ⇒ brak obrazów wiodących (`TrackMeta.no_reordering`); (b) edytor: indeks wideo — każda klatka kluczowa jest czystym startem (`VideoIndex::all_keys_clean`). Backend FFmpeg i `MF_SEEK_PREROLL_MS` (wymuszenie do eksperymentów) nie są zmieniane.
3. Poprawki z niezależnego przeglądu (§6): dowód (a) nie obejmuje już fragmentowanego MP4 (pusta tablica próbek w `moov`), a automatyczny dowód biblioteki nie jest nadpisywany wartością `false` z `Cmd::Open`.

### 2.3 Wyniki liczbowe

SEEK-R02 g1 (z nadpisaniem środowiska; kryteria S1–S7 z §1; 20 seeków na wariant, mediana / p95 opóźnienia UI w ms):

| Materiał | exact-pre2500 | exact-pre0 | preview-pre0 | burst-pre2500 | burst-pre0 |
|---|---|---|---|---|---|
| R04 | 1293 / 1940 | 1037 / 2101 | 460 / 1185 | 1292 / 1934 | 1034 / 2100 |
| R03 | 275 / 291 | 30 / 131 | 30 / 58 | 273 / 307 | 37 / 131 |

Statusy g1: S1 PASS (wszystkie warianty; 0 limitów czasu), **S2 FAIL** (R04: mediana −20 %, wymagane ≤ 0,75×, p95 gorsze o 8 %), S3 PASS, S4 PASS, S5 PASS, S6 NOT RUN (błąd skryptu — pole pamięci; zastąpione F4 poniżej), S7: PLY-03R z `MF_SEEK_PREROLL_MS=0` = **FAIL** (pliki z otwartym GOP — potwierdza, że odstęp jest potrzebny), z odstępem 2500 = PASS. **S2 FAIL pozostaje zapisany** (D-119: zmiana przyjęta wyłącznie jako dowodowo ograniczona do R03-podobnych materiałów, a nie jako ogólne przyspieszenie R04).

SEEK-R02 końcowy (ścieżka produktu, bez nadpisań, zamrożona generacja `task020-final-g1`; kryteria F1–F4 z §1b zarejestrowane przed przebiegiem):

| Materiał / wariant | mediana / p95 / max ms | odchyłka | prywatne MiB start → koniec → po zamknięciu odtwarzacza |
|---|---|---|---|
| R03 exact | 16 / 88 / 91 | 0 ms | 480 → 838 → 807 |
| R03 burst | 17 / 83 / 92 | 0 ms | 483 → 841 → 815 |
| R04 exact | 873 / 1494 / 1500 | +21,9 ms (1 klatka, siatka źródła) | 481 → 831 → 682 |
| R04 burst | 882 / 1503 / 1511 | +21,9 ms | 479 → 730 → 682 |

- **F1 PASS** (R03 mediana 16 ms ≤ 206 ms; ≈ 17× szybciej niż 275 ms przed zmianą — wyłącznie dzięki dowodowi „bez `ctts`”).
- **F2: literalnie FAIL** (R04 873 ms vs 1293 ms z g1 = −32 %, poza ±10 %). Wyjaśnienie z rozstrzygającego pomiaru A/B **w tej samej sesji** na zamrożonym pliku (2 powtórzenia): `MF_SEEK_PREROLL_MS=2500` 874/879 ms, **domyślnie 869/879 ms (identycznie — R04 ma B-ramki i `ctts`, więc odstęp jest zachowany, jak zaplanowano)**, `=0` 474/468 ms (p95 ≈ 1115). Różnica względem g1 wynika ze stanu maszyny między sesjami (te same cele i ten sam plik: 1293 → 874 ms przy niezmienionym wariancie), nie z kodu; **bezwzględne czasy R04 między sesjami nie są porównywalne**, tylko porównania w jednej sesji. W tej sesji `pre0` byłoby −46 % (spełniłoby S2) — wynik g1 pozostaje oficjalny FAIL; nie przyjmuję S2 po fakcie.
- **F3 PASS** (S1: dokładne i `burst` — 0 limitów czasu, odchyłka 0 lub +21,9 ms < 34 ms).
- **F4 FAIL literalnie** (wzrost prywatnych bajtów od początku serii do końca: +250…+360 MiB > 50 MiB). Diagnostyka (R03 exact, 10 / 30 / 80 seeków): koniec **842 / 763 / 692 MiB** (po zamknięciu odtwarzacza 822 / 735 / 663) — wartość **nie rośnie z liczbą seeków** (malejąca), więc jest to jednorazowy koszt otwarcia odtwarzacza (dekoder, powierzchnie D3D, bufory audio) i niezwrócone przez alokator strony, a nie wyciek na seek. Próg 50 MiB został zarejestrowany z błędnym założeniem (seria zaczyna się przed otwarciem odtwarzacza); status FAIL zachowany.
- **Ścieżka produktu dla R04 w edytorze** (indeks `all_keys_clean` → bez odstępu): NOT RUN (nie zmierzono seeku w oknie edytora na R04).
- **S7 na ostatecznej kompilacji (ścieżka produktu, bez nadpisań): PLY-03R = PASS** (435 s; `perf-results/task020/private/ply03r-final-default.json`; plik `mf-playtool.exe` z `target/release`, ta sama kompilacja co zamrożona generacja, ale nie zamrożony osobno).

Wniosek: **przyczyna zidentyfikowana (struktura GOP × koszt dekodowania), ograniczone usprawnienie wprowadzone (R03-podobne materiały ≈ 17×, podgląd podczas przeciągania ≈ 2,3× na R04 mediana w g1), R04 w ścieżce dokładnej NIE jest szybszy** (GOP 8,3 s i 89 Mb/s: fizyczny koszt dekodowania do celu; dalszy zysk wymagałby cache'u zdekodowanych klatek, co zakazano w zadaniu, albo indeksu GOP z dekodowaniem od środka — odłożone w backlogu).

## 3. SMART — wyniki laboratoryjne (PoC; NIE produkt)

### 3.1 Charakterystyka GOP — SMART-GOP-01 (R01–R05, tylko strumień NAL, bez dekodowania obrazu)

| Id | Profil / poziom | Rozdz., kl./s | B | Czas | IDR (bezp. punkty) | Odstęp GOP (mediana) | Obrazy wiodące | Ścieżki audio | Bitrate |
|---|---|---|---|---|---|---|---|---|---|
| R01 | Main 4.2 | 1920×1080, 60 | nie | 302 s | 145 (145) | 2,08 s | 0 | 3 | 10,8 Mb/s |
| R02 | Main 4.0 | 1920×1080, 30 | nie | 179 s | 90 (90) | 2,0 s | 0 | 3 | 49,3 Mb/s |
| R03 | Main 4.0 | 1920×1080, 30 | nie | 180 s | 91 (91) | 2,0 s | 0 | 3 | 2,2 Mb/s |
| R04 | High 4.0 | 1920×1080, 30 | tak (400) | 18 s | 3 (3) | 8,33 s | 0 | 3 | 89,1 Mb/s |
| R05 | High 4.0 | 1920×1080, 30 | tak | 14 s | 2 (2) | 8,33 s | 0 | 1 | 9,3 Mb/s |

Wszystkie strumienie: jeden SPS, wszystkie klatki kluczowe = IDR bez obrazów wiodących (zamknięty GOP w skutku) ⇒ bezpieczne punkty dostępu = wszystkie IDR. Oczekiwany udział kopiowania (zakres 10 / 30 / 60 s): R01 79 / 93 / 97 %, R02 80 / 93 / 97 %; dla R04/R05 (GOP 8,3 s, 14–18 s) krótkie klipy dają niski udział. Różnice pól SPS istotnych dla dekodera między źródłem a brzegami NVENC (ustawionymi na profil/poziom źródła): **0** dla wszystkich pięciu (`smart-compat-g4`; pomiar niepusty — dla R01 widoczne różnice niekrytyczne: NVENC dopisuje `bitstream_restriction_flag`, `max_num_reorder_frames`, `max_dec_frame_buffering`, których źródło nie miało).

### 3.2 PoC syntetyczny i prawdziwy — SMART-POC-01/02, SMART-REAL-01 (zamrożona generacja `task020-smart-g4`, oficjalny przebieg)

Kryteria V1–V8, G1, R1, N1 zarejestrowane w `docs/research/SMART_RENDERING_PLAN.md` §4 **przed** przebiegami. Wszystkie sceny: **V1–V8 PASS** (8/8), skrzyżowania w odtwarzaczu produktu (`mf-seekprobe`, MF) — 0 złych.

| Scena | Zakresy | Smart: czas / rozmiar | Dokładny zapis: czas / rozmiar | G1 |
|---|---|---|---|---|
| A (synt., bez B) | 2 zakresy, 25 s | 6,7 s / 61,0 MB | 8,8 s / 57,2 MB | FAIL (czas 77 %, rozmiar 107 %) |
| B (synt., B=2) | 2 zakresy | 5,5 s / 56,5 MB | 8,7 s / 52,5 MB | FAIL (czas 63 %) |
| C (synt., wyrównany do GOP) | 12 s | 1,65 s / 22,2 MB | 5,3 s / 25,5 MB | **PASS** (czas 31 %, rozmiar 87 %) |
| D (synt., wewnątrz jednego GOP) | 1,1 s | 2,0 s / 5,0 MB | 4,8 s / 2,8 MB | N/A (brak kopiowania — czysty fallback do kodowania) |
| E (synt., 3 zakresy) | 3 zakresy | 7,4 s / 61,0 MB | 9,0 s / 52,0 MB | FAIL (czas 82 %) |
| R01 (prawdziwy, 2 zakresy 41,7 s + 30,8 s) | | 15,2 s / 89,5 MB | 27,5 s / 151,2 MB | **PASS** (czas 55 %, rozmiar 59 %) |
| R03 (prawdziwy, 2 zakresy 44,6 s + 30,9 s) | | 6,5 s / 26,9 MB | 14,3 s / 45,3 MB | **PASS** (czas 46 %, rozmiar 59 %) |

(Czas bez weryfikacji; weryfikacja niezależna kosztowała 3–6× czasu zapisu — 26–91 s — i dla produktu musiałaby być lżejsza: np. tylko skrzyżowania + próbki). Zysk jest **realny dla długich zakresów** (rzeczywiste nagrania, kopiowane wnętrza 20–60 s), a na krótkich klipach syntetycznych dominują koszty stałe (skan, uruchomienie kodera, złączenie, audio). Większy rozmiar na scenach syntetycznych niż przy pełnym ponownym kodowaniu: kopiowane wnętrze zachowuje bitrate źródła, a pełne ponowne kodowanie NVENC (cq) daje mniejszy plik — przyczyna zmierzona tylko pośrednio (porównanie rozmiarów), nie rozłożona na składniki.

**SMART-NEG-01 (kontrole negatywne N1): 11/11 skuteczne** (utrata klatki → V2; utrata ścieżki audio → V6; przesunięcie audio 22 ms i 5 ms → V7; przesunięcie wideo 100 ms → V8; ucięty plik → V2; uszkodzony fragment → V5; zduplikowany PTS → V3; anulowanie → brak pliku; źródło z otwartym GOP → odmowa; niezgodne parametry brzegów → odmowa). Kontrole zostały dopisane po wykryciu wad weryfikatora w pierwszych przebiegach (§3.3).

### 3.3 Wady PoC i weryfikatora znalezione po drodze (dokumentacja uczciwości)

- **Pierwsze oficjalne przebiegi zostały unieważnione wadami własnymi PoC** (nie źródłem): (1) brak jawnego `duration` części w liście concat → zduplikowany PTS/DTS na złączeniu przy B-ramkach; (2) **próżna bramka SPS** — regex dopasowywał pozycję bitu zamiast nazwy pola, więc bramka zgodności nic nie porównywała; (3) V5 przechodziło, gdy PSNR nie dało się zmierzyć; (4) kontrole N1 przesunięcia audio miały błąd budowy; (5) sterownik zakładał 30 kl./s przy wyliczaniu czasów złączeń (R01 ma 60); (6) błąd zakresu przy końcu pliku. Naprawione w g2→g4; przerwane i niezarejestrowane foldery `frozen-task020-g1` i `frozen-task020-smart-g3` (literówki/artefakt tekstowy sklasyfikowany jako binarny) pozostają jako ślad, nie jako wyniki.
- **Niezależny przegląd (subagent, tylko odczyt) wskazał dalsze luki weryfikatora, NIE naprawiane po oficjalnym przebiegu (kryteriów i skryptów zamrożonej generacji nie zmieniamy po zobaczeniu wyników):** bramka SPS przechodzi, gdy oba odczyty są puste; `critical_sps_differences` w skrypcie zgodności raportuje `{}` także gdy nic nie zmierzono; medianę odstępu `None` zamieniano na 0 (udział kopiowania 1,0 dla źródła bez dwóch punktów); V7 liczy `measured` wspólnie dla wszystkich ścieżek (ścieżka z samą ciszą może przejść, gdy inna miała pomiar); V5 przycina PSNR `inf` do 100 i uśrednia (minimum klatki nie jest egzekwowane); polecenie `smart` publikuje plik po bramce zgodności i kodach wyjścia bez własnej kontroli liczby klatek (docstring mówił więcej); `verify.json` czytany ze stałej ścieżki (stary PASS przy awarii); skrzyżowania MF sprawdzają tylko PTS, nie piksele; `au_packet_mismatch` nieegzekwowane w skanerze GOP; tolerancja V8 ≈ pół klatki (blisko wady 21–23 ms z D-093), tylko pierwsza ścieżka. **Skutek dla wniosku: PoC przeszedł zarejestrowane kryteria, ale weryfikator ma znane luki — wynik jest „obiecujący”, nie dowodem poprawności;** wersja produktowa musi zacząć od wzmocnionego weryfikatora (lista wyżej = wymagania) — L-147.

### 3.4 Decyzja (D-120)

Smart rendering jest **wykonalny** dla źródeł z zamkniętym GOP (wszystkie R01–R05) i dał realny zysk na długich zakresach prawdziwych nagrań, ale: zysk na krótkich zakresach jest niewielki lub ujemny (rozmiar), weryfikacja jest kosztowna, a weryfikator PoC ma luki. **Dalszy rozwój: eksperymentalny, ograniczony moduł/CLI w Rust (osobne zadanie), domyślnie WYŁĄCZONY, z odmowami R1, wzmocnionym weryfikatorem i bez obietnicy w UI/README; „dokładny zapis” pozostaje pełnym ponownym kodowaniem.** Pozostałe cele (HEVC jako źródło edycji, VFR, Main10/HDR, 4K, długie nagrania) — backlog.

## 4. Pamięć i zasoby — MEM-UI-R (D)

### 4.1 D1 — eksport z otwartym edytorem (R01, kopia prywatna, 302 s, 3 ścieżki audio; zakresy: pierwsza i ostatnia minuta, limit 100 MB)

17/17 kroków PASS (`task018-real-ux.ps1 -Phase Edit`; **kompilacja deweloperska sprzed poprawek przeglądu, nie zamrożona** — pomiar diagnostyczny, nie oficjalny). Eksport: 99 547 114 B (limit 100 000 000), 76,6 s, wynik ≈ 117,1 s, dekodowanie bez błędów, 3 ścieżki AAC. **Szczyt pamięci prywatnej całego drzewa procesów podczas eksportu: 1358,6 MiB (do 2 procesów: okno + ffmpeg); okno samo: 752 → 780 MiB (start → koniec eksportu).** Kolejne próbki (prywatne okna, MiB): pusta biblioteka 482; edytor otwarty 833 → miniatury/fale gotowe 733 → zakresy 706 → odtwarzanie 710 → po odzyskaniu 740 → odtwarzanie wyniku 884 → po zamknięciu klipu +1 s 760, +5 s 710, +15 s 660 (malejąco; nie wraca do 482 MiB). VRAM okna 271 → 293 MiB (stały). Uchwyty 1384 → 2032 → 1863 po zamknięciu. Po zamknięciu 0 procesów własnych. Oryginał (kopia) bez zmian.

Wnioski: szczyt drzewa 1,36 GiB ≈ okno (≈ 0,78 GiB) + ffmpeg (≈ 0,58 GiB), co zgadza się z rozbiciem z L-135 po poprawce `-threads 2` (okno ≈ 0,75 GiB, ffmpeg 585 MiB; sam szczyt L-135 bez edytora to inna próbka); pamięć okna **zwalnia się częściowo** (−120 MiB w 15 s po zamknięciu), resztkowe +180 MiB względem pustej biblioteki to alokator/pamięci podręczne — **bez dowodu nieograniczonego wzrostu, ale też bez dowodu zwrotu do wartości początkowej** (L-135 pozostaje otwarte).

### 4.2 D2 — okienny skrypt diagnostyczny (L-130a / L-141)

Pierwotna przyczyna zawieszenia z Task 019 **nie została odtworzona na aktualnej kompilacji**: czasy pierwotnych prymitywów UIA (ukryte i widoczne okno): lista drzewa 49 elementów 14–19 ms, 147 elementów z edytorem 23–29 ms, wyszukiwanie elementu 26–40 ms, zapytanie CIM 128 ms, licznik GPU `Get-Counter` ≈ 2,0 s (w zadaniu z limitem 40 s), 0 przekroczeń; oryginalny skrypt `task017v-mem-diag.ps1` (1 rozgrzewka + 3 cykle) ukończył się w 55 s (kod 0), 0 procesów pozostałych. Wniosek: **zawieszenie Task 019 przypisuję środowisku tamtej sesji (nie ustalona dokładna przyczyna)**; skrypt jest używalny z ograniczeniem czasu. Werdykt skryptu przy 3 cyklach: `UNBOUNDED-GROWTH-SUSPECTED` (nachylenie 8,6 MiB/cykl, +17 MiB między tercjami; `final` wraca do 568 MiB) — **za mało cykli na wniosek** (kryteria skryptu wymagają ≥ 10), traktowane jako INCONCLUSIVE; L-130 pozostaje otwarte.

## 5. UI — UI-LAYOUT-01, UI-ABOUT-01 (E)

Zrzuty okna rzeczywistego (egui, własny bufor ramki; dane **syntetyczne**; przed = zamrożona generacja `task019-g5`, po = bieżąca kompilacja) w oknach 1000×640, 1360×820, 1900×1000 oraz 1000×640 przy skali 1,5 (jedyna dodatkowa skala DPI sprawdzona; globalne ustawienia Windows niezmienione). Nie twierdzę nic o ocenie właściciela.

- **E1 biblioteka:** pasek górny skrócony do jednego rzędu (szukaj, sortowanie, malejąco, Siatka/Lista, „Filtry (n)”, Odśwież, „O programie”); filtry (gra, rozmiar, data, tylko dostępne/ulubione, „Wyczyść filtry”) w zwijanym rzędzie; licznik aktywnych filtrów; rozróżnione stany pustego widoku („Brak wyników” z przyciskiem czyszczącym vs pusta biblioteka). Nagłówek nie jest już obcinany w 1000×640.
- **E2 edytor:** nagłówek zawija się (`horizontal_wrapped`), sekcje „Zakresy i długość wyniku” oraz „Dźwięk: podgląd i wynik” z nagłówkami, skróty klawiszowe w zwijanej sekcji „Skróty klawiszowe” (wcześniej stały blok tekstu na każdej rozdzielczości); zawartość mieści się bez ucinania w 1360×820 i 1900×1000; w 1000×640 część treści poniżej dolnej krawędzi dostępna przez przewijanie panelu (nie sprawdzano przewijania w zrzucie).
- **E3 „O MomentForge” (F1 lub przycisk):** pełne logo (384×384 RGBA wygenerowane skryptem przez skalowanie; tekstura wgrywana raz na otwarcie, zwalniana przy zamknięciu), numer kompilacji z Git (`MF_BUILD_ID`; „+zmiany lokalne” przy brudnym drzewie), adres repozytorium z przyciskiem kopiowania, odnośnik do `docs/DEPENDENCIES.md`, informacja „licencja projektu: jeszcze nie wybrana (decyzja właściciela)”, „bez konta, telemetrii, chmury i automatycznego sprawdzania aktualizacji”; okno nigdy szersze niż okno programu, przewijalne, logo zmniejsza się w niskich oknach. Pierwsza wersja miała stałą szerokość 460 pt i ucinała się po lewej w oknie 800×460 pt — wykryte zrzutem, naprawione; druga wersja z zerową stałą wysokością ucinała treść przy skali 1,5 — wykryte zrzutem, naprawione (szerokość domyślna + przewijanie).
- **E4 marka:** oryginalne pliki w `assets/branding` nietknięte (hasze w `docs/BRANDING.md`); dodano pochodną `derived/logo-about-384.rgba` (wyłącznie skalowanie) i wpis w `SOURCE.txt`.
- **UI-ABOUT-01:** PASS dla zawartości i układu na zrzutach 1000×640 (skale 1,0 i 1,5) oraz 1360×820 / 1900×1000 (przycisk „O programie” otwarty skryptem przeglądu; log `ui-review-log.txt`: otwarcie, numer kompilacji, zamknięcie). Obsługa klawisza F1 jest w kodzie, ale **naciśnięcie F1 w oknie nie było sprawdzone: NOT RUN**; nawigacja Tab po oknie: NOT RUN.
- **UI-LAYOUT-01:** PASS (brak obcięć w sprawdzonych rozmiarach), zastrzeżenia: skale DPI inne niż 1,0/1,5 oraz pełny ekran (>1900×1000) NOT RUN; edytor sprawdzony tylko na materiale syntetycznym z samotestem.
- **UX-R / SAFE-R:** SAFE-R **PASS** — pięć kopii R01–R05 po wszystkich przebiegach Task 020 ma SHA-256 identyczne z zapisanym przy tworzeniu kopii; eksport MEM-UI-R i seeki działały wyłącznie na prywatnych kopiach w katalogach tymczasowych (usuniętych po sprawdzeniu ścieżki).

## 6. Niezależny przegląd (subagent, tylko odczyt)

Obszary: czas prezentacji i seek, cykl życia zasobów, skrypty laboratoryjne smart rendering. Potwierdzone i **naprawione w kodzie produktu:** (1) `no_reordering_of` uznawał fragmentowany MP4 za dowód — dodano wymóg niepustej tablicy próbek + test; (2) `video.rs` nadpisywał automatyczny dowód wartością `false` z biblioteki — teraz tylko dodaje dowód; (3) `build.rs` nie przebudowywał identyfikatora przy edycji śledzonych plików — dodano `rerun-if-changed` dla `crates/`, `poc/`, `Cargo.toml`, `Cargo.lock`. Potwierdzone, **nienaprawione, zapisane jako ograniczenia:** luki weryfikatora PoC (§3.3); `all_keys_clean` i dowód `ctts` rozważają kolejność prezentacji, nie zależności referencyjne nie-IDR (klatka I bez SEI recovery-point z odwołaniami wstecz) — takie ramki nie występują w R01–R05 (skaner GOP wymaga IDR lub SEI), ale indeks edytora jest mniej rygorystyczny niż skaner (L-146); raport seeku (`last_seek`) może zostać opublikowany z opóźnieniem po seeku bez klatki (tylko diagnostyka); znacznik seeku wyścigu w benchmarku scalonego seeku (tylko benchmark). Brak wad w: nieprezentowaniu przeterminowanej klatki, utracie dokładnego seeku po puszczeniu, nieograniczonych kolejkach, wznowieniu audio po podglądzie, tekstura About (jedno wgranie/zwolnienie).

## 7. Zużycie wspólnego budżetu 120 min

Rejestr `perf-results/task020/budget` (jedna pula 7 200 s = 120 min kosztownych operacji) — stan przed publikacją: **6 795 s (113,3 min), pozostało 405 s**. Wg kategorii: seek 1 609 s (w tym PLY-03R 435 s), smart 1 212 s, mem 259 s, ui 293 s, build+bramki 3 423 s (w tym 400 s oszacowanych, niezarejestrowanych przez runner: kompilacje, `cargo test`, clippy podczas prac — wpis „unledgered”, szacunek, nie pomiar). Bramki uruchamiane wielokrotnie (pełny Strict ×3: dwa FAIL clippy `Q-06` — doc-lista w `mf-seekprobe` i `chunks_exact` w teście `about`, oba naprawione — i jeden PASS; `test-gates` ×2: pierwszy bieg P0/D1 FAIL wyłącznie z powodu licznika commitów w `PROJECT_STATE` (17 deklarowane, 16 faktyczne bez `-CommitDelta`), drugi — z tymczasowo ustawionym 16, jak w Task 019 — 88/88). Wcześniejsze przebiegi z błędami własnymi (zadanie 019/020 lab) pozostają w rejestrze. Koszt kontroli publikacyjnych (Authorize/PreCommit/PrePush) nie jest uwzględniony w powyższej sumie.

## 8. Bramki końcowe (drzewo końcowe, generacja zamrożona `task020-final-g3`)

- `quality.ps1 -Mode full -Strict -CommitDelta 1`: **PASS 18 / FAIL 0 / BLOCKED 0 / NOT RUN 0 / N/A 2** (628 testów debug i release; clippy, rustfmt, cargo audit/deny, Q-11/Q-12/Q-19/Q-20 PASS).
- `test-gates.ps1`: 88 przypadków, 0 niezgodnych z oczekiwaniem (bieg 2; bieg 1 — patrz wyżej, zachowany log).
- `test-publication.ps1`: 38 przypadków, 0 niezgodnych.
- `check-docs.ps1 -Mode All -CommitDelta 1`: PASS; `check-no-workflows.ps1`: PASS; `freeze-measurement.ps1 -Action Check`: PASS (197 artefaktów z 49 generacji).
- `scripts/launch-editor-demo.ps1 -SelfCheck` na kompilacji końcowej: okno żywe po 8 s, tytuł poprawny.
- Dowody pomiarowe powstały na kompilacjach: g1 (SEEK-R02 oficjalny, 20 seeków/wariant, z nadpisaniem środowiska), `task020-final-g1` (seek końcowy, PLY-03R), `task020-final-g2` (zrzuty i okno „O MomentForge”), D1 na kompilacji deweloperskiej; kompilacja końcowa `task020-final-g3` różni się od g1/g2 poprawkami doc-komentarza `mf-seekprobe`, okna „O MomentForge” (g1) i testu — pomiary seeku nie dotyczą tych zmian.
