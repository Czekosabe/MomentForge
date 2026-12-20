# Task 047 — plan zamrożony przed pierwszym uruchomieniem (2026-12-19)

Źródła wyłącznie syntetyczne (ffmpeg `testsrc2` + 16 pól identyfikatora obrazu, trzy sygnały audio w oknach 0–20 / 33–53 / 66–86 ms każdego slotu 100 ms). Brak przechwytywania okien, pulpitu, mikrofonu, dźwięku systemu, gier. Brak zmian ustawień Windows/GPU.

## Limity
- Dodatkowe wywołania FFmpeg/ffprobe: **180**, licznik jawny (`results/calls.log`, każde wywołanie to jedna linia; powyżej limitu wywołanie jest odmawiane, a pozostałe eksperymenty są NOT RUN). Skrypty liczą także uruchomienia `ffmpeg` w pomiarach wydajności.
- Przebieg ciągły ≤ 300 s (każdy warunek wydajności 60 s).
- Zasoby: `scripts/resource-guard.ps1` nie ma zastosowania do ffmpeg uruchamianego z Pythona; przed serią sprawdzone wolne miejsce (≥ 20 GB) i brak procesów użytkownika w trybie pełnoekranowym; ręcznie, sekwencyjnie, jedna operacja naraz. Nie uruchamiać podczas aktywnej gry użytkownika.

## Scenariusze (liczba z góry)
Dokładność (§5.2) — 9 scenariuszy × warianty: sesja 330 s, GOP 60 (1 s), 1080p60, H.264 NVENC CBR 20 Mb/s, AAC 96 kb/s ×3 ścieżki; polecenie w chwili E = 300 s + przesunięcie względem granicy GOP (`on-gop` 0, `one-before` −1, `one-after` +1, `inside` +30 klatek); klip = ostatnie X przed E.
`L15-{on-gop,one-before,one-after,inside}` (4), `L60-{on-gop,inside}` (2), `L30-inside` (1), `L300-inside` (1), `E30-L15-inside` (GOP 30, tylko A1/A2) (1).
Warianty: A1 kopiowanie strumienia, początek i koniec zaokrąglone do granic GOP do wewnątrz; A2 kopiowanie z poprzedniego klatki kluczowej i ukryciem początku listą edycji (typowe `-ss` na wejściu); B przekodowanie wyłącznie pierwszego GOP (początek dokładny, koniec zaokrąglony w dół); C przekodowanie obu fragmentów granicznych; D pełne przekodowanie (odniesienie); E GOP 30 jako zmniejszenie błędu kopiowania.
Zapisane dla każdego: pierwszy i ostatni id obrazu, liczba obrazów, obrazy dodatkowe i brakujące, powtórzenia, monotoniczność, odstępy PTS, rozmiar, audio (pierwszy/ostatni impuls, przesunięcia względem obrazu, dodatkowy dźwięk przed początkiem i po końcu). Dla A2 i `L15-inside`/B dodatkowo odczyt „fizyczny” (`-ignore_editlist 1`): obrazy obecne w pliku niezależnie od listy edycji.

Audio (§5.3): 1 sesja 150 s z trzema ścieżkami, ścieżka „messenger” cichnie po 100 s (utrata źródła); klip 60–140 s kopiowaniem; separacja i przesłuch (energia w oknach cudzych ścieżek), wspólna oś, długość każdej ścieżki, stabilna identyfikacja (`title`/`handler_name`), wyłączenie jednej ścieżki (`-map`), brak miksowania, brak sztucznego limitu 3 po stronie modelu (model nie zna liczby ścieżek).

Wydajność (§5.4): warunki A (źródło bez przechwytywania), B (aktywne przechwytywanie), C (Instant Replay), D (Instant Replay podczas zapisu klipu 15 s), po 2 powtórzenia w kolejności A B C D A B C D, 60 s każde, czas rzeczywisty. Licznik: CPU, pamięć prywatna, zapis na dysk procesu kodera, silniki GPU procesu (3D / Copy / VideoEncode / VideoDecode), pamięć GPU dedykowana procesu, CPU całości; czas obsługi polecenia, czas dostępności klipu, ciągłość zapisu segmentów (odstęp między kolejnymi segmentami). Walidacja przyrządu przed serią: V1 palnik CPU (licznik vs bezpośredni pomiar, tolerancja ±10 pp), V2 silnik VideoEncode > 0 w B i C, = 0 w A.

## Kryteria końca
Seria kończy się po wykonaniu wszystkich scenariuszy z listy albo po wyczerpaniu 180 wywołań (reszta NOT RUN). Nie powtarza się scenariuszy do skutku. Wynik FAIL pozostaje FAIL.

## Interpretacja z góry
Wyniki opisują kopiowanie strumienia segmentów fMP4 z kodera NVENC o stałym GOP: nie dowodzą zgodności z odtwarzaczami ani edytorami (NOT RUN bez możliwości weryfikacji automatycznej). Odtwarzacze/edytory: Windows Media Player, VLC, mpv, DaVinci Resolve, Adobe Premiere Pro — dostępność sprawdzana tylko po stronie plików wykonywalnych; nie uruchamiamy, nie instalujemy, nie otwieramy cudzych projektów; brak weryfikacji = NOT RUN.

## Poprawka 1 (po teście dymnym i pierwszym scenariuszu L15-inside, przed resztą serii)
- Test dymny (6 s, 4 wywołania, w tym 2 nieudane z powodu cytowania wyrażenia aevalsrc) i pierwszy scenariusz `L15-inside` (21 wywołań) zostały wykonane przed tą poprawką. Wyniki pierwszego scenariusza zachowane w `results/accuracy_superseded_preliminary_1.jsonl` (analiza audio w nich była błędna: niejednoznaczność slotu ±1; obrazy i liczby klatek są ważne).
- Wynik wstępny: wariant A2 (`-ss` na wejściu concat + `-c copy`) NIE tworzy ukrytych obrazów (początek = następna klatka kluczowa). Dodano wariant **A3** (dwa kroki: kopia pokrywająca + `-ss` na wejściu pojedynczego mp4 → lista edycji) w scenariuszach L15-inside, L15-on-gop, L60-inside, L300-inside, aby zbadać fizyczną obecność ukrytych obrazów.
- Analiza audio: offset mierzony dla każdego pełnego impulsu (mediana/min/max), liczba impulsów > 20 ms poza synchronizacją (wykrywanie szwów); wyniki dekodowania są buforowane w `results/cache` (zmiana analizy nie kosztuje wywołań).
- Zmiana skryptów: nowe skróty w `PLAN.sha256` (część „po poprawce 1”). Liczba scenariuszy: bez zmian (9), warianty A3 dodane w 4 scenariuszach.
