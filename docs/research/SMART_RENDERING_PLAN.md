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

## 4. Kryteria akceptacji (zarejestrowane z góry)

| Kryterium | Próg |
|---|---|
| Liczba klatek wyniku = liczba klatek żądanego zakresu | dokładnie (0 klatek różnicy) |
| Treść klatek wnętrza | bit-identyczna ze źródłem (framemd5) |
| Treść klatek zakodowanych (granice) | PSNR ≥ 45 dB względem źródła na tych klatkach |
| Synchronizacja A/V po złączeniach | przesunięcie ≤ 1 ramka AAC (≈ 21 ms), brak dziur dźwięku |
| Wszystkie ścieżki audio zachowane | liczba i parametry zgodne ze źródłem |
| Pełne dekodowanie wyniku bez błędów | 0 błędów dekodera |
| Odtwarzalność | ten sam wynik przy powtórzeniu (skróty identyczne lub różnice wyjaśnione) |
| Zysk | rozmiar ≤ 70 % dokładnego zapisu **lub** czas ≤ 50 % przy zachowaniu pozostałych kryteriów |
| Wynik niezgodny | **automatyczny powrót do dokładnego zapisu**, z komunikatem, bez publikowania uszkodzonego pliku |

## 5. Decyzja

Nie wdrażamy. Następny krok (osobne zadanie, jeśli koordynator zatwierdzi): pomiar warunków z §2, potem PoC z §3 pod kryteriami z §4. Do tego czasu „dokładny zapis” pozostaje pełnym ponownym kodowaniem, a „szybki zapis” kopią z jawnym pokazaniem przesunięć granic.
