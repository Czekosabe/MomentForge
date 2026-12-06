# ADR 0030 — Zapis dokładny (do klatki) i wybór enkodera (D-075; rozwija 0026)

Status: **REKOMENDOWANY — realizacja Task 014 (lokalna, do przeglądu koordynatora)**. Data: 2026-12-03. Dotyczy `crates/edit-core/src/exact.rs`, `crates/editor/src/{exact,verify_exact}.rs`, `scripts/run-task014-enc01.ps1`, `scripts/run-task014-exact.ps1`.

## Kontekst

Zapis szybki (kopiowanie pakietów, ADR 0026) przesuwa granice do klatek kluczowych i nie potrafi ciąć poza nimi. Właściciel potrzebuje wyboru: **szybki** (bez straty jakości, granice mogą się przesunąć — pokazane przed zapisem) albo **dokładny** (granice na wybranych klatkach, ponowne kodowanie). Domyślny zakres: H.264 + AAC w MP4, wiele niezależnych ścieżek audio. Bez nowych zależności, bez GPL/nonfree, bez zmiany licencji projektu (D-011).

## Decyzja

1. **Plan jest czystą funkcją** (`edit_core::exact::plan_exact_save`): klatka należy do zakresu, gdy jej PTS leży w `[start, end)`; zakres bez klatki to blokada (komunikat), nie cichy zapis. Segment = od PTS pierwszej klatki do końca ostatniej. Obliczenia na liczbach wymiernych (ADR 0024).
2. **Kodowanie wykonuje proces pomocniczy** (ADR 0031): zweryfikowany `ffmpeg.exe` z lokalnego zestawu LGPL (8 plików przypiętych SHA-256, trzymanych bez współdzielenia zapisu), `-protocol_whitelist file`, bez powłoki. Graf: `trim`/`atrim` na dokładnych tickach całkowitych, `setpts`, `interleave` dla obrazu (NIE `concat` — `concat` szacuje czas trwania ostatniej klatki średnim odstępem i dodawał 9 ms na styku segmentu zawierającego postój VFR; wykryte w EDIT-20a), `concat` tylko dla audio; każda ścieżka audio osobno (`aresample=async=1:first_pts=0`, `apad`, `atrim` do długości), prawdziwa cisza przy późnym starcie ścieżki, stałe wzmocnienie tylko na jawne żądanie (`bake`).
3. **Format jest pokazany przed zapisem** (`planned_format`, tekst w oknie): kontener bez zmiany, H.264 8-bit 4:2:0, AAC 160 kbit/s na ścieżkę, nazwa kodera, sposób sterowania jakością. Źródło inne niż H.264 (np. HEVC) → `Unsupported` z komunikatem; żadnej cichej zmiany kodeka ani kontenera. Maks. 64 zakresy w jednym pliku wyjściowym (więcej → komunikat; zapis jako osobne klipy lub w kilku krokach).
4. **Wybór enkodera (ENC-01, 120 s materiału syntetycznego, własny pomiar):**
   * `h264_nvenc` — **domyślny**: VBR sterowany jakością (`-cq 21`, bez docelowego bitrate), `maxrate` 40 Mbit/s, bez wypełniania CBR; 11,2× czasu rzeczywistego, 80,7 MiB, PSNR 52,5 dB, SSIM 0,9989; użycie silnika sprzętowego **wykazane** (licznik GPU Engine VideoEncode, 7 z 8 próbek > 0, maks. 72 %).
   * `h264_mf` (Media Foundation) — **opcjonalny**: tryb jakości, 11,3×, 72,8 MiB, PSNR 49,6 dB, SSIM 0,9981; użycie sprzętu **niewykazane** (0 z 52 próbek silnika) i **brak górnego limitu bitrate** (API nie udostępnia). Wymaga `-pix_fmt nv12`.
   * Brak `libx264`/`libx265` w zestawie LGPL; deweloperski build GPL **nie jest** komponentem produktu (użyty wyłącznie do generowania materiału testowego).
5. **Czas klatek:** VFR pozostaje VFR (znaczniki czasu klatek nie są zaokrąglane do stałej liczby klatek/s); tryb CFR nie jest oferowany — to jawne ograniczenie, nie domyślne zachowanie.
6. **Zapis i weryfikacja przez protokół ADR 0027** (plik tymczasowy → odczyt zwrotny → publikacja bez nadpisania). Odczyt zwrotny (`verify_exact_output`) nie opiera się na kodzie wyjścia ani rozmiarze: strumienie i kodeki, liczba klatek, **czas każdej klatki** (tolerancja 2 ms), długość i początek każdej ścieżki audio (100 ms), dekodowanie bez komunikatów.

## Konsekwencje i ograniczenia

* Ponowne kodowanie = jakość zbliżona, nie identyczna (PSNR/SSIM wyżej); interfejs mówi to wprost.
* Źródło H.264 10-bit zostałoby skonwertowane do 8-bit 4:2:0 (skan tego nie wykrywa) — zapisane jako ryzyko (KNOWN_ISSUES).
* Rozmiar pliku nie jest ograniczany (dokładne limity rozmiaru: poza zakresem). Szacunek miejsca na dysku jest sprawdzany przed zapisem.
* Inteligentne renderowanie (kopiowanie GOP-ów w środku, kodowanie tylko krawędzi) — ADR 0033, nie zaimplementowane.

## Weryfikacja

`scripts/run-task014-exact.ps1`: 24/24 PASS (nvenc) i 24/24 PASS (Media Foundation), w tym dwie kontrole negatywne (EDIT-NEG1: kontrola obrazu odrzuca cięcie przybliżone; EDIT-NEG2: kontrola audio odrzuca błędne przesunięcie). Obraz sprawdzany niezależnie od zapisu: numer klatki odczytany z 16-bitowego paska w każdej klatce źródła; audio z sygnału (sinusoidy o różnej wysokości, początek, poziom, ubytki).
