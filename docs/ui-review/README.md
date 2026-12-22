# Galeria interfejsu MomentForge — podgląd wersji roboczej

**Podgląd wersji roboczej na danych demonstracyjnych.**

| Pole | Wartość |
|---|---|
| Etap | Task 056C — kandydat 052–056 (kod lokalny, **jeszcze nieopublikowany**; nie jest zaakceptowany do publikacji) |
| Bazowy commit kodu (ostatni opublikowany) | `0b98c3e0c2751a939e2e6890d48bd1540a5995a6` |
| Co publikuje ten commit | wyłącznie tę galerię (ten plik i obrazy w `screens/`) oraz minimalne wpisy w `docs/PROJECT_STATE.md` i `CHANGELOG.md`; **żadnego kodu** |
| Render | własny render CPU (`softrender`) kształtów `egui` 0.37 aplikacji, dane fikcyjne; **to nie jest zrzut ekranu ani okna systemu** — antyaliasing i kolory warstwy systemowej mogą się różnić |

Obrazy pochodzą z lokalnego kandydata, a nie z kodu na gałęzi `main`: widoki **nie** odpowiadają kodowi opublikowanemu w commicie bazowym (np. zwijany podgląd Biblioteki, zmniejszona tarcza Startu i przebudowany ekran Nagrywania są częścią kandydata, nie opublikowanego kodu). Stały adres tej galerii: `https://github.com/Czekosabe/MomentForge/blob/main/docs/ui-review/README.md`. Adres przypięty do konkretnego commita podaje raport zadania (nie zapisuje się go w plikach galerii).

## Co działa, co jest symulowane, co niedostępne

- **Działa** (na danych demonstracyjnych; kod kandydata): wszystkie widoki oznaczone „działa” poniżej, w tym odtwarzacz i edytor z prawdziwym procesem pomocniczym na wygenerowanym klipie testowym.
- **Symulowane:** `start-buffer-simulated-pl` — syntetyczny backend testowy Instant Replay; nic nie jest przechwytywane ani buforowane.
- **Niedostępne w tej wersji:** Instant Replay (`INSTANT_REPLAY_RELEASED = false`) i przechwytywanie monitora (`LIVE_MONITOR_CAPTURE_RELEASED = false`) — ekran Start mówi to wprost.
- **Brak w galerii (luka, nie ukryta):** widok eksportu z limitem rozmiaru i kolejki zapisów oraz porównanie ze starym wyglądem (stary ekran Start nie istniał; nie udaje się zrzutu historycznego).

## Dane i prywatność

Każdy obraz powstał z wyjścia interfejsu na znanych danych fikcyjnych: fikcyjna lista okien, syntetyczne pliki, klip testowy wygenerowany z własnego wzoru ruchu i tonów. W żadnym kadrze nie ma prywatnych źródeł, listy okien systemu, monitorów, cudzych klipów, kont, schowka, pulpitu, gier ani dźwięku użytkownika. Miejsca na dysku roboczym są w obrazach zastąpione neutralną etykietą „Materiały demonstracyjne / Klip A”; sam produkt nadal pokazuje zwykłe ścieżki. Obrazy to płaskie PNG (RGBA, alfa = 255 w każdym pikselu — sprawdzone przy zapisie) bez metadanych (tylko fragmenty IHDR, IDAT, IEND), każdy ≤ 1 000 000 bajtów.

## Widoki

### Start

![Start, PL, 1360 × 820](screens/start-pl.png)

`start-pl.png` — cały ekran Start: stan, źródło, główna akcja, tarcza, ostatnie klipy.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: uruchom aplikację (pierwszy ekran).

![Start, EN, 1360 × 820](screens/start-en.png)

`start-en.png` — ten sam widok po angielsku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: uruchom aplikację (pierwszy ekran), język angielski.

![Start, małe okno 150 %, PL, 1000 × 640](screens/start-small-150-pl.png)

`start-small-150-pl.png` — Start w oknie 1000 × 640 przy skali 150 % (667 × 427 punktów): zmniejszona tarcza zamiast zniknięcia.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: uruchom aplikację w oknie 1000 × 640 przy skali 150 %.

![Start, historia i zapis, PL, 1360 × 820](screens/start-history-and-save-pl.png)

`start-history-and-save-pl.png` — tarcza otwiera dwa opisane pola: długość historii (bufora) i długość zapisywanego klipu.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → tarcza (napis „Historia · 5 min”).

![Start, historia i zapis, małe okno 150 %, PL, 1000 × 640](screens/start-history-and-save-small-150-pl.png)

`start-history-and-save-small-150-pl.png` — ta sama lista na małym oknie: mieści się w oknie i nie zasłania paska nawigacji (zamykanie klawiszem Esc sprawdza test, nie widać tego na obrazie).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → tarcza, okno 1000 × 640 przy skali 150 %.

![Instant Replay, szczegóły, PL, 1360 × 820](screens/instant-replay-details-pl.png)

`instant-replay-details-pl.png` — szczegóły Instant Replay w zwykłej wersji: niedostępne, z powodem; ustawienia długości widoczne.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Szczegóły.

![SYMULACJA — Instant Replay niedostępne w zwykłej wersji; Start, bufor aktywny, PL, 1360 × 820](screens/start-buffer-simulated-pl.png)

**SYMULACJA — Instant Replay niedostępne w zwykłej wersji.** `start-buffer-simulated-pl.png`: syntetyczny backend testowy, nic nie jest przechwytywane ani buforowane; bufor aktywny, przycisk „Zapisz ostatnie 1 min”, historia 5 min.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | SYMULOWANE | softrender, egui 0,37 |

Droga od uruchomienia: niedostępne w tej wersji (backend testowy).

### Biblioteka

![Biblioteka, PL, 1360 × 820](screens/library-pl.png)

`library-pl.png` — siatka klipów, wyszukiwanie, sortowanie, grupowanie, układ, drzewo folderów.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka.

![Biblioteka, szczegóły klipu, PL, 1360 × 820](screens/library-details-pl.png)

`library-details-pl.png` — zaznaczony klip: panel szczegółów (liczba ścieżek audio, tagi, notatka); odtwarzacz przed otwarciem klipu.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → kliknij klip.

![Biblioteka (EN), EN, 1360 × 820](screens/library-en.png)

`library-en.png` — ten sam widok po angielsku — część Biblioteki (drzewo folderów, panel podglądu) nadal po polsku, patrz „Znane braki”.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Library, język angielski.

![Biblioteka, małe okno 150 %, PL, 1000 × 640](screens/library-small-150-pl.png)

`library-small-150-pl.png` — odtwarzacz złożony do wąskiego paska „Podgląd”; siatka zachowuje miejsce na kartę.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka, okno 1000 × 640 przy skali 150 %.

![Biblioteka, małe okno 150 %, odtwarzacz rozwinięty, PL, 1000 × 640](screens/library-small-150-player-pl.png)

`library-small-150-player-pl.png` — odtwarzacz rozwinięty przyciskiem „Podgląd”; widoczny przycisk „Zwiń podgląd”.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Podgląd.

### Nagrywanie

![Nagrywanie ręczne, PL, 1360 × 820](screens/recording-pl.png)

`recording-pl.png` — wybór źródła z fikcyjnej listy okien (na obrazie widoczne 3 z 5 okien — lista jest przewijana), podgląd, stan, główna akcja.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Nagrywanie.

![Nagrywanie, małe okno 150 %, PL, 1000 × 640](screens/recording-small-150-pl.png)

`recording-small-150-pl.png` — ten sam ekran na małym oknie: widoczny początek przewijanej strony (karty układają się jedna pod drugą).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Nagrywanie, okno 1000 × 640 przy skali 150 %.

### Ustawienia

![Ustawienia, PL, 1360 × 820](screens/settings-pl.png)

`settings-pl.png` — **to nie jest pełny widok ustawień**: tylko otwarte menu (cztery pozycje: język, skróty klawiszowe, Instant Replay, o programie); zawartość okien ustawień jest poza zakresem obrazu.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa (tylko menu) | softrender, egui 0,37 |

Droga od uruchomienia: Start → Ustawienia.

### Odtwarzacz i edytor

![Odtwarzacz i mikser, PL, 1360 × 820](screens/player-and-mixer-pl.png)

`player-and-mixer-pl.png` — prawdziwy klip testowy (wygenerowany wzór ruchu z numerami klatek i trzema ścieżkami dźwięku); pasek położenia, głośność główna i po jednym suwaku i polu wyciszenia na ścieżkę.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Biblioteka → kliknij klip → Otwórz klip → Odtwarzaj.

![Edytor, dwa zakresy, PL, 1360 × 1500](screens/editor-two-ranges-pl.png)

`editor-two-ranges-pl.png` — edytor: dwa zakresy (0–2 s i 4–6 s), ścieżki dźwięku wyniku, wybór sposobu zapisu.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 1500 px | 100 % | 1360 × 1500 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Edytuj zakresy…, „Dodaj zakres w kursorze (A)” dwa razy, czasy wpisane w polach.

![Edytor, plan zapisu, PL, 1360 × 1500](screens/editor-save-plan-pl.png)

`editor-save-plan-pl.png` — przed zapisem pokazany jest plan (co trafi do pliku, rozbieżności) i wymaga potwierdzenia; ścieżka 3 wyłączona z wyniku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 1500 px | 100 % | 1360 × 1500 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Wytnij i zapisz….

![Edytor, wynik zapisu, PL, 1360 × 1500](screens/editor-save-result-pl.png)

`editor-save-result-pl.png` — zakończony zapis szybki: komunikat o zapisanym pliku i o niezmienionym oryginale (u dołu metadane przeniesione do pliku). **Nie potwierdza** eksportu z limitem rozmiaru ani kolejki zapisów — tych widoków w galerii nie ma.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 1500 px | 100 % | 1360 × 1500 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Zapisz.

## Znane braki widoczne na obrazach

- Wersja angielska Biblioteki (`library-en`) jest w większości po polsku (pasek stanu, przyciski, drzewo folderów, panel podglądu, miniatury); angielski jest tylko górny pasek i paski wyszukiwania. Pojedyncze angielskie słowa (`available`, `Complete`, `tylko`) i ucięty tekst `…unchan…` są widoczne także w widokach polskich.
- Okno szczegółów Instant Replay (`instant-replay-details-pl`) otwiera się w lewym górnym rogu i zasłania część paska nawigacji.
- Miniatury w siatce Biblioteki pokazują „brak podglądu” / „ładowanie…” dla klipów syntetycznych bez ramek obrazu.
- Na małym oknie (150 %) strony Start, Biblioteki i Nagrywania są przewijane; obraz pokazuje tylko ich początek. Dolna krawędź ucina też treść w `library-details-pl`, `player-and-mixer-pl` i `editor-save-result-pl`.
- `recording-pl` pokazuje 3 z 5 okien z listy (reszta jest pod przewijaniem), wszystkie widoczne okna są „dostępne”; powody niedostępności są w tych dwóch pozostałych wierszach.
- Przy pasku „Bufor” w `instant-replay-details-pl` widać artefakt renderu (pomarańczowa plama); `start-buffer-simulated-pl` nie ma napisu „symulowane” na samym obrazie — informuje o tym nazwa pliku i ten opis.

## Jak galeria powstaje

Obrazy zapisuje test interfejsu przez bramkę pochodzenia: obraz nie powstaje, gdy w kadrze jest ścieżka z literą dysku, UNC, ścieżka rozszerzona Windows, adres `file:`, ścieżka profilu, adres e-mail, tytuł okna spoza zbioru fikcyjnego, tekstura nieposiadana przez aplikację albo folder biblioteki spoza folderu roboczego. Każdy plik obejrzano lokalnie w pełnym rozmiarze przed dodaniem, a niezależny przegląd prywatności i zgodności wykonano na zapisanych obrazach. Gdy widoku nie da się pokazać bezpiecznie, jest pomijany, a luka opisana wyżej.
