# Smart rendering — analiza i plan PoC (Task 019, F2)

Status: **plan, nic nie wdrożono.** Smart rendering = kopiowanie wnętrza wybranego zakresu bez ponownego kodowania i kodowanie tylko krótkich fragmentów przy granicach (od granicy do najbliższej klatki kluczowej). Obecnie MomentForge ma dwa tryby: szybki zapis (kopia strumieni, granice przesuwają się do klatek kluczowych) i dokładny zapis/eksport (pełne ponowne kodowanie przez `h264_nvenc`). Smart rendering miałby dać **dokładne granice przy rozmiarze i czasie bliższym kopii** — ale tylko wtedy, gdy spełnione są poniższe warunki. Wymogu nie ma w `REQUIREMENTS.md`; to kandydat do przyszłego zadania.

## 1. Dlaczego to jest ryzykowne (na podstawie własnych pomiarów i cudzych notatek)

* **Zmierzone (Task 019, F1):** dokładny zapis kodowaniem sprzętowym daje strumień wideo ok. 1,6–2,2× większy niż źródło na badanych fragmentach (R01: 9,3 vs 4,2 Mb/s; R03: 5,8 vs 2,7 Mb/s), więc kopiowanie wnętrza oszczędza głównie rozmiar i czas. Dokładny zapis R01 miał 369 MB wobec 231 MB szybkiego zapisu — ta sama przyczyna.
* **Z notatek projektu `ffmpeg-skill` (nie z naszych pomiarów):** kopia łączona z kodowaniem fragmentów tworzy luki (priming AAC, ~1 ramka AAC na złączenie), a **otwarte GOP-y** uniemożliwiają poprawne cięcie na klatce kluczowej (klatki przed klatką kluczową dekodują się po niej). Ten projekt też odłożył smart rendering.
* **Wspólne parametry:** wnętrze skopiowane ze źródła i fragmenty zakodowane przez NVENC muszą mieć zgodne SPS/PPS (profil, poziom, rozdzielczość, FPS, referencje, VUI/kolor), inaczej złączenie nie jest odtwarzalne bez przeładowania dekodera.

## 2. Warunki wstępne (do zmierzenia PRZED jakimkolwiek kodem)

1. **Struktura GOP źródeł** (zamknięte/otwarte, B-klatki, odstęp klatek kluczowych) na autoryzowanych kopiach R01–R05 — narzędzie: pakiety i flagi klatek kluczowych z FFmpeg (bez wysyłania czegokolwiek na zewnątrz).
2. Czy parametry strumienia (profil/poziom/referencje/VUI) da się odtworzyć w enkoderze `h264_nvenc` tak, by połączenie nie wymagało zmiany SPS.
3. Zachowanie WSZYSTKICH ścieżek audio: audio kopiowane i cięte po granicach ramek AAC albo kodowane na całym zakresie (jedno kodowanie bez łączeń), z kontrolą dryfu względem obrazu.
4. Zgodność z odczytem przez kontrolę integralności wyniku (pełne dekodowanie, liczba klatek, limit rozmiaru).

## 3. PoC (najpierw syntetyczny, potem autoryzowane kopie)

* **Etap A (syntetyczny, bez prywatnych danych):** wygenerować klip `testsrc2` z `-g 60`, zamkniętymi GOP-ami i bez B-klatek; wyciąć zakres z granicami poza klatkami kluczowymi; koder: kopia wnętrza + `h264_nvenc` dla głowy i ogona z wymuszonymi parametrami; złączenie demultiplekserem `concat` lub bezpośrednio przez muxer.
* **Etap B (autoryzowane kopie R01–R05, za zgodą zakresu zadania):** te same kroki na zakresach z różnymi pozycjami granic.

## 4. Kryteria akceptacji (zarejestrowane z góry; doprecyzowane w Task 020 PRZED oficjalnymi przebiegami, 2026-12-07)

Producent i weryfikator PoC to dwa osobne kroki jednego skryptu laboratoryjnego (`scripts/task020-smart-poc.py`, polecenia `smart` i `verify`); weryfikator widzi tylko źródło, wynik i zakresy. Kryteria nie zmieniają się po zobaczeniu oficjalnych wyników; zmiana wymaga nowego, osobnego wpisu z powodem.

| Id | Kryterium | Próg / metoda |
|---|---|---|
| V1 | Pełne dekodowanie wyniku | niezależny dekoder programowy (FFmpeg): kod 0 i **zero** komunikatów błędu; dodatkowo odtwarzacz produktu (Media Foundation) otwiera wynik i dokładnie przewija przez każde złączenie (`mf-seekprobe`) — jeśli tego nie wykonano, status `NOT RUN` |
| V2 | Liczba klatek | równa liczbie klatek żądanych zakresów (półotwarte `[start, koniec)`, semantyka `ExactAtOrAfter`), 0 różnicy |
| V3 | Kolejność i siatka czasu | czasy prezentacji rosnące, stała długość klatki (±2 µs), brak luk i duplikatów, pierwsza klatka ≥ 0 |
| V4 | Skopiowane wnętrze | po dekodowaniu każda klatka ma **identyczną sumę MD5** jak odpowiadająca klatka źródła (framemd5) |
| V5 | Zakodowane brzegi | PSNR (średnia z Y, U, V na klatkę, uśredniona po klatkach segmentu) ≥ **45 dB**; decyduje najgorszy segment; minimum klatki raportowane informacyjnie; klatki porównywane pozycyjnie ze źródłem |
| V6 | Ścieżki audio | zachowane **wszystkie** wybrane ścieżki: liczba, kodek, częstotliwość i liczba kanałów jak w źródle; brak miksowania |
| V7 | **Położenie sygnału audio** | dla każdej ścieżki i każdego mierzalnego okna 2 s (korelacja wzajemna wyniku ze źródłem na oczekiwanym położeniu, 8 kHz, krok 0,125 ms; okna ciszy poniżej −60 dBFS = `INCONCLUSIVE` i liczone osobno): **|opóźnienie| ≤ 2,0 ms we wszystkich oknach**, co najmniej jedno okno zmierzone na ścieżkę. Jedna ramka AAC (≈ 21,3 ms) **nie** jest tolerancją: błąd 21–23 ms z D-093 musi zostać wykryty |
| V8 | Zgodność początku A/V | `|start wideo − start audio|` w wyniku ≤ pół klatki |
| G1 | Zysk | rozmiar ≤ **70 %** pliku dokładnego zapisu tych samych zakresów **albo** czas całej operacji ≤ **50 %** (czas obejmuje skanowanie, kodowanie brzegów, kopiowanie, złączenie, kodowanie audio i zapis; **bez** weryfikacji, której koszt podawany jest osobno; wersja z weryfikacją też raportowana) — przy spełnieniu V1–V8 |
| R1 | Odmowy (bez publikacji pliku) | brak bezpiecznego punktu (otwarty GOP / brak IDR); różnica pól SPS istotnych dla dekodera między brzegiem a źródłem (profil, poziom, rozdzielczość, referencje, POC, `log2_max_frame_num`, przycięcie, kolor); jakikolwiek niezaliczony krok; anulowanie. Producent **nie nadpisuje** nagłówków SPS/PPS. Powrót do dokładnego zapisu tylko jawnie, na wybór użytkownika |
| N1 | Kontrole negatywne (muszą wykryć) | utrata klatki (V2); utrata ścieżki audio (V6); przesunięcie audio o 22 ms i o 5 ms (V7); przesunięcie wideo o 100 ms względem audio (V8); ucięty plik (V2); uszkodzony fragment (V1); niezgodne parametry brzegów (R1); anulowanie (brak pliku wynikowego) |

Metody pomiaru: PSNR — filtr `psnr` FFmpeg na klatkach wyrównanych pozycyjnie (`trim` po numerze klatki); MD5 — `-f framemd5` dekodera programowego; położenie audio — `scripts/task018-signal.py sync` (korelacja wzajemna 8 kHz, ta sama metoda co w Task 018); bezpieczny punkt dostępu — obraz IDR z NAL typu 5 bez obrazów wiodących (`scripts/task020-gop-scan.py`, ścisłe, nie flaga `keyframe` kontenera).

## 5. Decyzja (zaktualizowana w Task 020, D-120)

PoC wykonany ([raport](../phases/SEEK_SMART_UX.md) §3): wykonalny dla źródeł z zamkniętym GOP (R01–R05: wszystkie klatki kluczowe to IDR bez obrazów wiodących); V1–V8 PASS na scenach syntetycznych i dwóch prawdziwych nagraniach (R01, R03); G1 PASS na długich zakresach prawdziwych nagrań (czas 46–55 %, rozmiar 59 %), FAIL/N/A na krótkich syntetycznych (koszty stałe); 11/11 kontroli negatywnych skutecznych. **Zastrzeżenia:** weryfikator PoC ma znane luki (L-147, nie poprawiane po oficjalnych przebiegach), pełna niezależna weryfikacja kosztuje 3–6× czasu zapisu, wynik na R04/R05 (GOP 8,3 s, 14–18 s) nie dotyczy krótkich klipów.

**Decyzja:** dalszy rozwój wyłącznie jako **eksperymentalny, ograniczony moduł/CLI w Rust w osobnym zadaniu, domyślnie wyłączony**, z odmowami R1, wzmocnionym weryfikatorem i bez obietnicy w UI/README. „Dokładny zapis” pozostaje pełnym ponownym kodowaniem, „szybki zapis” kopią z jawnym pokazaniem przesunięć granic.
