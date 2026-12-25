# Galeria interfejsu MomentForge

**Widoki rozwijanej aplikacji na danych demonstracyjnych.**

| Pole | Wartość |
|---|---|
| Etap | obrazy z Task 057G i wcześniejszych, kod 052–057M; galeria i kod interfejsu są w tym samym commicie (zmiany 057H–057M nie dotyczą wyglądu poza miejscem informacji o skanowaniu, opisanym niżej) |
| Bazowy commit (poprzedni opublikowany) | `22be5bc0835117bba15ebe39212af63f4b02afc6` |
| Render | własny render CPU (`softrender`) kształtów `egui` 0.37 aplikacji, dane fikcyjne; **to nie jest zrzut ekranu ani okna systemu** — antyaliasing i kolory warstwy systemowej mogą się różnić |

Stały adres tej galerii: `https://github.com/Czekosabe/MomentForge/blob/main/docs/ui-review/README.md`. Adres przypięty do konkretnego commita podaje raport zadania (nie zapisuje się go w plikach galerii).

## Co działa, co jest symulowane, co niedostępne

- **Działa** (na danych demonstracyjnych): wszystkie widoki oznaczone „działa” poniżej, w tym odtwarzacz i edytor z prawdziwym procesem pomocniczym na wygenerowanym klipie testowym.
- **Symulowane** (oznaczone w opisie): `start-buffer-simulated-pl` (syntetyczny backend Instant Replay), `recording-chosen-pl` (fikcyjna lista okien) oraz `editor-export-limit-pl`, `editor-plan-mix-pl` i `editor-plan-no-audio-pl` (prawdziwy interfejs i funkcja planowania, ale parametry źródła i enkoder podane przez test, bez uruchamiania FFmpeg).
- **Niedostępne w tej wersji:** Instant Replay (`INSTANT_REPLAY_RELEASED = false`) i przechwytywanie monitora (`LIVE_MONITOR_CAPTURE_RELEASED = false`) — ekran Start mówi to wprost.
- **Skąd obrazy (72):** 27 wyrenderowano w 057G z kodu tego commita (po renderze zmieniono treść kilku komunikatów o błędach oraz, w 057I, miejsce informacji o trwającym skanowaniu; żadnego z tych stanów na obrazach nie ma, a ponowny render Biblioteki po 057I dał ten sam panel boczny i pasek): 13 nowych (`editor-listen-*`, `editor-export-en*`, `editor-plan-en*`, `editor-plan-pl`, `editor-plan-small-150-pl`, `library-more-hevc-*`, `library-thumb-error-pl`) i 14 zmienionych (`start-recent-*`, `library-details-pl`, `library-details-en`, `library-details-open-pl`, `library-list-pl`, `player-en`, `player-small-150-tools-en`, `editor-export-step-pl`, `editor-small-150-pl`, `editor-ranges-en-small-150`, `editor-compact-timeline-en-small-150`). Pozostałe 45 pochodzi z wcześniejszych etapów (057F i dawniejszych; trzy są oznaczone „obraz sprzed 057D”). 31 z nich wyrenderowano w 057G ponownie dla porównania: 20 było identycznych, a 11 różniło się tylko datą plików lub stanem ładowania kafli, więc zostały wcześniejsze pliki. Czternastu dalszych widoków edytora nie renderowano ponownie.
- **Odsłuch, plan i potwierdzenie z 057G** pochodzą z jednej sesji edytora na klipie testowym, przełączanej między językami i rozmiarami okna. Parametry źródła i plan wyliczyła aplikacja z prawdziwego pliku.
- **Prawdziwy przepływ:** `editor-timeline-waves-pl` … `editor-queue-pl`, `editor-save-plan-pl`, `editor-save-result-pl` pochodzą z jednej sesji edytora na klipie testowym: wybór ścieżek i limit 10 MB → plan wyliczony przez aplikację → zapis → wynik (żadnej wartości planu nie podał test).

## Dane i prywatność

Każdy obraz powstał z wyjścia interfejsu na znanych danych fikcyjnych: fikcyjna lista okien, syntetyczne pliki, klip testowy wygenerowany z własnego wzoru ruchu i tonów. W żadnym kadrze nie ma prywatnych źródeł, listy okien systemu, monitorów, cudzych klipów, kont, schowka, pulpitu, gier ani dźwięku użytkownika. Miejsca na dysku roboczym są w obrazach zastąpione neutralną etykietą; sam produkt nadal pokazuje zwykłe ścieżki. Obrazy to płaskie PNG (RGBA, alfa = 255 w każdym pikselu) bez metadanych (tylko fragmenty IHDR, IDAT, IEND), każdy ≤ 1 000 000 bajtów, bezstratnie przekompresowany.

## Widoki

### Start

![instant-replay-details-pl, PL, 1360 × 820](screens/instant-replay-details-pl.png)

`instant-replay-details-pl.png` — szczegóły Instant Replay w zwykłej wersji: niedostępne, z powodem; okno wyśrodkowane; ustawienia długości widoczne.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Szczegóły.

![start-buffer-simulated-pl, PL, 1360 × 820](screens/start-buffer-simulated-pl.png)

`start-buffer-simulated-pl.png` — SYMULACJA: syntetyczny backend testowy, nic nie jest przechwytywane; bufor aktywny, przycisk „Zapisz ostatnie 1 min”, historia 5 min.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | symulacja | softrender, egui 0,37 |

Droga od uruchomienia: niedostępne w tej wersji (backend testowy).

![start-en, EN, 1360 × 820](screens/start-en.png)

`start-en.png` — ten sam widok po angielsku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: uruchom aplikację (pierwszy ekran), język angielski.

![start-history-and-save-pl, PL, 1360 × 820](screens/start-history-and-save-pl.png)

`start-history-and-save-pl.png` — tarcza otwiera dwa opisane pola: długość historii (bufora) i długość zapisywanego klipu.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → tarcza (napis „Historia · 5 min”).

![start-history-and-save-small-150-pl, PL, 1000 × 640](screens/start-history-and-save-small-150-pl.png)

`start-history-and-save-small-150-pl.png` — ta sama lista na małym oknie: mieści się w oknie i nie zasłania paska nawigacji.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → tarcza, okno 1000 × 640 przy skali 150 %.

![start-pl, PL, 1360 × 820](screens/start-pl.png)

`start-pl.png` — Start: stan („Niedostępne w tej wersji”), tarcza, skrót ustawień i zdanie „Z ostatnich 5 min zapiszesz 5 min”.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: uruchom aplikację

![start-recent-en, EN, 1360 × 820](screens/start-recent-en.png)

`start-recent-en.png` — Ten sam widok po angielsku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: uruchom aplikację

![start-recent-pl, PL, 1360 × 820](screens/start-recent-pl.png)

`start-recent-pl.png` — Start z trzema własnymi klipami testowymi i ich miniaturami.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: uruchom aplikację

![start-recent-small-150-en, EN, 1000 × 640](screens/start-recent-small-150-en.png)

`start-recent-small-150-en.png` — Małe okno 150 %, angielski.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: uruchom aplikację

![start-recent-small-150-pl, PL, 1000 × 640](screens/start-recent-small-150-pl.png)

`start-recent-small-150-pl.png` — Małe okno 150 %: przyciski mieszczą się w karcie; miniatury są niżej (strona się przewija).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: uruchom aplikację

![start-small-150-pl, PL, 1000 × 640](screens/start-small-150-pl.png)

`start-small-150-pl.png` — Start w oknie 1000 × 640 przy skali 150 % (667 × 427 punktów): niższy nagłówek i zmniejszona tarcza zamiast zniknięcia.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: uruchom aplikację w oknie 1000 × 640 przy skali 150 %.

### Biblioteka

![library-add-folder-pl, PL, 1360 × 820](screens/library-add-folder-pl.png)

`library-add-folder-pl.png` — Rozwinięte „Dodaj folder”: wybór folderu albo ścieżka (fikcyjna „Klipy-demo”). Część kafli w chwili zdjęcia jeszcze się ładuje (pliki syntetyczne nie mają obrazu).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → Dodaj folder

![library-details-en, EN, 1360 × 820](screens/library-details-en.png)

`library-details-en.png` — Ten sam panel po angielsku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → klip → Szczegóły

![library-details-open-pl, PL, 1360 × 820](screens/library-details-open-pl.png)

`library-details-open-pl.png` — Panel szczegółów na syntetycznych plikach: plik, tagi, notatka.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → klip → Szczegóły

![library-details-pl, PL, 1360 × 820](screens/library-details-pl.png)

`library-details-pl.png` — Szczegóły we własnym panelu po prawej, z przyciskiem zamknięcia.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → klip → Szczegóły

![library-details-small-150-en, EN, 1000 × 640](screens/library-details-small-150-en.png)

`library-details-small-150-en.png` — Małe okno, angielski.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → klip → Szczegóły

![library-details-small-150-pl, PL, 1000 × 640](screens/library-details-small-150-pl.png)

`library-details-small-150-pl.png` — Panel szczegółów na małym oknie (długie wartości ucięte, całość w dymku).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → klip → Szczegóły

![library-empty-pl, PL, 1360 × 820](screens/library-empty-pl.png)

`library-empty-pl.png` — pusta biblioteka mówi, co zrobić; nic nie jest ukryte ani usuwane.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka (bez dodanego folderu).

![library-en, EN, 1360 × 820](screens/library-en.png)

`library-en.png` — ten sam widok po angielsku. Część kafli w chwili zdjęcia jeszcze się ładuje (pliki syntetyczne nie mają obrazu).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Library, język angielski.

![library-list-pl, PL, 1360 × 820](screens/library-list-pl.png)

`library-list-pl.png` — ta sama biblioteka w układzie listy.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → Lista.

![library-more-hevc-en, EN, 1360 × 820](screens/library-more-hevc-en.png)

`library-more-hevc-en.png` — Menu „More” z włączonym przełącznikiem HEVC; żaden klip nie jest otwarty. Klip HEVC nie ma miniatury.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Library → More

![library-more-hevc-pl, PL, 1360 × 820](screens/library-more-hevc-pl.png)

`library-more-hevc-pl.png` — Ten sam widok po polsku: przełącznik „Tryb eksperymentalny FFmpeg (HEVC)” dostępny bez otwierania klipu.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → Więcej

![library-pl, PL, 1360 × 820](screens/library-pl.png)

`library-pl.png` — Biblioteka na syntetycznych plikach bez ramek obrazu (karty bez miniatur). Część kafli w chwili zdjęcia jeszcze się ładuje (pliki syntetyczne nie mają obrazu).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka

![library-selected-en, EN, 1360 × 820](screens/library-selected-en.png)

`library-selected-en.png` — Ten sam widok po angielsku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → klip

![library-selected-pl, PL, 1360 × 820](screens/library-selected-pl.png)

`library-selected-pl.png` — Zaznaczony klip: wyraźne „Otwórz klip” i „Edytuj klip”.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → klip

![library-selected-small-150-en, EN, 1000 × 640](screens/library-selected-small-150-en.png)

`library-selected-small-150-en.png` — Małe okno, angielski.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → klip

![library-selected-small-150-pl, PL, 1000 × 640](screens/library-selected-small-150-pl.png)

`library-selected-small-150-pl.png` — Zaznaczony klip na małym oknie.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → klip

![library-small-150-panel-pl, PL, 1000 × 640](screens/library-small-150-panel-pl.png)

`library-small-150-panel-pl.png` — panel „Widoki i foldery” rozwinięty na małym oknie.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Widoki i foldery.

![library-small-150-pl, PL, 1000 × 640](screens/library-small-150-pl.png)

`library-small-150-pl.png` — małe okno: niższy nagłówek, najpierw klipy; widoki i foldery schowane w nazwanym panelu „Widoki i foldery”. Część kafli w chwili zdjęcia jeszcze się ładuje (pliki syntetyczne nie mają obrazu).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka, okno 1000 × 640 przy skali 150 %.

![library-thumb-error-pl, PL, 1360 × 820](screens/library-thumb-error-pl.png)

`library-thumb-error-pl.png` — Celowo ucięty plik testowy: karta mówi „uszkodzony”, a podsumowanie skanowania liczy jeden uszkodzony plik. Pozostałe klipy są sprawne.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka (w folderze jest uszkodzony plik)

![library-thumbs-en, EN, 1360 × 820](screens/library-thumbs-en.png)

`library-thumbs-en.png` — Ten sam widok po angielsku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka

![library-thumbs-pl, PL, 1360 × 820](screens/library-thumbs-pl.png)

`library-thumbs-pl.png` — Trzy różne własne klipy testowe z prawdziwymi miniaturami; po lewej tylko nawigacja, foldery, widoki, kolekcje i „Dodaj folder”.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka

![library-thumbs-small-150-en, EN, 1000 × 640](screens/library-thumbs-small-150-en.png)

`library-thumbs-small-150-en.png` — Małe okno 150 %, angielski.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka

![library-thumbs-small-150-pl, PL, 1000 × 640](screens/library-thumbs-small-150-pl.png)

`library-thumbs-small-150-pl.png` — Małe okno 150 %.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka

### Odtwarzacz

![player-en, EN, 1360 × 820](screens/player-en.png)

`player-en.png` — Ten sam widok po angielsku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → Otwórz klip

![player-pl, PL, 1360 × 820](screens/player-pl.png)

`player-pl.png` — Odtwarzacz z długą nazwą pliku; nagłówek i sterowanie na całą szerokość.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → Otwórz klip

![player-small-150-en, EN, 1000 × 640](screens/player-small-150-en.png)

`player-small-150-en.png` — Małe okno, angielski.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → Otwórz klip

![player-small-150-pl, PL, 1000 × 640](screens/player-small-150-pl.png)

`player-small-150-pl.png` — Małe okno 150 %, narzędzia zamknięte.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → Otwórz klip

![player-small-150-tools-en, EN, 1000 × 640](screens/player-small-150-tools-en.png)

`player-small-150-tools-en.png` — Narzędzia otwarte, angielski.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Narzędzia

![player-small-150-tools-pl, PL, 1000 × 640](screens/player-small-150-tools-pl.png)

`player-small-150-tools-pl.png` — Narzędzia otwarte: dzielą środek z obrazem, nagłówek i sterowanie zostają na całą szerokość (bez nakładania).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Narzędzia

### Nagrywanie

![recording-chosen-pl, PL, 1360 × 820](screens/recording-chosen-pl.png)

`recording-chosen-pl.png` — SYMULACJA: wybrane zminimalizowane okno z fikcyjnej listy; powód odmowy stoi przed danymi technicznymi. Podgląd okna systemowego nie był sprawdzany.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | symulacja | softrender, egui 0,37 |

Droga od uruchomienia: Start → Nagrywanie → wiersz okna

![recording-pl, PL, 1360 × 820](screens/recording-pl.png)

`recording-pl.png` — lista okien po lewej (wszystkie 5 widoczne), podgląd i akcja po prawej; stan początkowy „Wybierz okno”, „Tylko obraz” widoczne, bez automatycznego wyboru.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Nagrywanie.

![recording-small-150-pl, PL, 1000 × 640](screens/recording-small-150-pl.png)

`recording-small-150-pl.png` — ten sam ekran na małym oknie: węższa lista okien.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Nagrywanie, okno 1000 × 640 przy skali 150 %.

### Ustawienia

![settings-pl, PL, 1360 × 820](screens/settings-pl.png)

`settings-pl.png` — otwarte menu ustawień (cztery pozycje: język, skróty klawiszowe, Instant Replay, o programie); zawartość okien ustawień poza zakresem obrazu.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Ustawienia.

### Edytor i eksport

![editor-export-limit-pl, PL, 1360 × 820](screens/editor-export-limit-pl.png)

`editor-export-limit-pl.png` — SYMULACJA odczytu parametrów: eksport z twardym limitem 10 MB.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | symulacja | softrender, egui 0,37 |

Droga od uruchomienia: … → eksport → maksymalny rozmiar pliku

![editor-export-small-150-pl, PL, 1000 × 640](screens/editor-export-small-150-pl.png)

`editor-export-small-150-pl.png` — Krok eksportu na małym oknie z długą nazwą (prawdziwy odczyt parametrów).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Zapis i eksport… → eksport

![editor-export-step-pl, PL, 1360 × 820](screens/editor-export-step-pl.png)

`editor-export-step-pl.png` — osobny szeroki krok „Zapis i eksport” z parametrami odczytanymi z klipu testowego; najpierw plik i folder, parametry formatu pod rozwinięciem.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Zapis i eksport… → eksport

![editor-file-pl, PL, 1360 × 820](screens/editor-file-pl.png)

`editor-file-pl.png` — wybór ścieżek do pliku: „Ścieżka 1 · 50% na stałe”, „bez zmiany”, ścieżka 3 „nie trafi do pliku”; ostrzeżenie o ponownym kodowaniu dźwięku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Do pliku.

![editor-listen-pl, PL, 1360 × 820](screens/editor-listen-pl.png)

`editor-listen-pl.png` — zakładka Odsłuch: głośność całości (tu 32 %) i wyciszenie całości nad ścieżkami. Dotyczą tylko podglądu, nie zmieniają pliku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Edytuj klip → Odsłuch

![editor-listen-small-150-pl, PL, 1000 × 640](screens/editor-listen-small-150-pl.png)

`editor-listen-small-150-pl.png` — Odsłuch na małym oknie: głośność całości widoczna od razu, ścieżki niżej (kolumna się przewija). Czas pod podglądem łamie się na dwa wiersze.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Edytuj klip → Odsłuch

![editor-plan-mix-pl, PL, 1360 × 820](screens/editor-plan-mix-pl.png)

`editor-plan-mix-pl.png` — SYMULACJA odczytu parametrów: plan „1 tor, miks” wymienia swoje źródła.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | symulacja | softrender, egui 0,37 |

Droga od uruchomienia: … → Dźwięk: jeden miks → Wytnij i zapisz…

![editor-plan-no-audio-pl, PL, 1360 × 820](screens/editor-plan-no-audio-pl.png)

`editor-plan-no-audio-pl.png` — SYMULACJA odczytu parametrów: plan bez dźwięku mówi „bez dźwięku” i nie wymienia AAC.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | symulacja | softrender, egui 0,37 |

Droga od uruchomienia: … → Dźwięk: bez dźwięku → Wytnij i zapisz…

![editor-plan-pl, PL, 1360 × 820](screens/editor-plan-pl.png)

`editor-plan-pl.png` — plan eksportu z trzema osobnymi ścieżkami, wyliczony z parametrów klipu testowego.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → eksport → Wytnij i zapisz…

![editor-plan-small-150-pl, PL, 1000 × 640](screens/editor-plan-small-150-pl.png)

`editor-plan-small-150-pl.png` — to samo potwierdzenie na małym oknie: tekst się przewija, przyciski „Zapisz”, „Dodaj do kolejki” i „Anuluj” pozostają widoczne.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → eksport → Wytnij i zapisz…

![editor-queue-pl, PL, 1360 × 820](screens/editor-queue-pl.png)

`editor-queue-pl.png` — pasek postępu z anulowaniem i jedno oczekujące zadanie w kolejce eksportu; wyjście z edytora jest wtedy zablokowane.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | obraz sprzed 057D | softrender, egui 0,37 |

Droga od uruchomienia: … → Zapisz, potem drugi plik → Dodaj do kolejki.

![editor-save-plan-pl, PL, 1360 × 820](screens/editor-save-plan-pl.png)

`editor-save-plan-pl.png` — „Co zostanie zapisane” przed zapisem: kodek, rozdzielczość, ścieżki, limit rozmiaru, skutek dla każdej ścieżki, nazwa pliku; wymaga potwierdzenia. Ten sam widok przedstawia plan z osobnymi torami.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | obraz sprzed 057D | softrender, egui 0,37 |

Droga od uruchomienia: … → Zapis i eksport… → Wytnij i zapisz….

![editor-save-result-pl, PL, 1360 × 820](screens/editor-save-result-pl.png)

`editor-save-result-pl.png` — zakończony eksport: liczba bajtów zmierzonego pliku, „Oryginał pozostał bez zmian”, przycisk otwarcia wyniku. Wiersz ze ścieżką pliku zastępuje maska prywatności galerii; dalsza część tego wiersza nie jest widoczna.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | obraz sprzed 057D | softrender, egui 0,37 |

Droga od uruchomienia: … → Zapisz.

![editor-small-150-file-pl, PL, 1000 × 640](screens/editor-small-150-file-pl.png)

`editor-small-150-file-pl.png` — Zakładka Do pliku na małym oknie: szeroki krok zapisu po lewej. Narysowano bez nowych uruchomień FFmpeg.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Do pliku.

![editor-small-150-pl, PL, 1000 × 640](screens/editor-small-150-pl.png)

`editor-small-150-pl.png` — edytor na małym oknie z jednym zakresem: podgląd, transport, kolumna narzędzi (przewijana), oś czasu z miniaturami i falami.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Edytuj klip, okno 1000 × 640 przy skali 150 %.

![editor-timeline-waves-pl, PL, 1360 × 820](screens/editor-timeline-waves-pl.png)

`editor-timeline-waves-pl.png` — stan przed wyborem: brak zakresów, miniatury i przebiegi trzech ścieżek (cisza w innym miejscu każdej, ciszej od 4. sekundy), przyciski „+” i „−”.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Biblioteka → klip → Edytuj klip.

![editor-two-ranges-pl, PL, 1360 × 820](screens/editor-two-ranges-pl.png)

`editor-two-ranges-pl.png` — Dwa zakresy; „Początek” i „Koniec” nad polami, łączny czas, nazwy ścieżek obok przebiegów.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Edytuj klip → „Dodaj zakres w kursorze (A)” dwa razy

### Edytor po angielsku i niższa oś czasu

![editor-ranges-en, EN, 1360 × 820](screens/editor-ranges-en.png)

`editor-ranges-en.png` — zakładka zakresów po angielsku, miniatury i przebiegi.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Library → clip → Edit clip.

![editor-file-en, EN, 1360 × 820](screens/editor-file-en.png)

`editor-file-en.png` — zakładka „To file” po angielsku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → To file.

![editor-listen-en, EN, 1360 × 820](screens/editor-listen-en.png)

`editor-listen-en.png` — zakładka „Listen”: głośność i wyciszenie całości nad ścieżkami.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Edit clip → Listen.

![editor-listen-en-small-150, EN, 1000 × 640](screens/editor-listen-en-small-150.png)

`editor-listen-en-small-150.png` — ta sama zakładka na małym oknie.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Edit clip → Listen.

![editor-export-en, EN, 1360 × 820](screens/editor-export-en.png)

`editor-export-en.png` — ustawienia eksportu po angielsku z parametrami odczytanymi z klipu testowego.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Save and export… → export.

![editor-export-en-small-150, EN, 1000 × 640](screens/editor-export-en-small-150.png)

`editor-export-en-small-150.png` — ustawienia eksportu na małym oknie; dalsza część jest niżej (kolumna się przewija).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Save and export… → export.

![editor-plan-en, EN, 1360 × 820](screens/editor-plan-en.png)

`editor-plan-en.png` — „What will be saved”: plan eksportu po angielsku, wyliczony z parametrów klipu testowego.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → export → Cut and save…

![editor-plan-en-small-150, EN, 1000 × 640](screens/editor-plan-en-small-150.png)

`editor-plan-en-small-150.png` — potwierdzenie na małym oknie: „Save”, „Add to queue” i „Cancel” pozostają widoczne, tekst się przewija.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → export → Cut and save…

![editor-ranges-en-small-150, EN, 1000 × 640](screens/editor-ranges-en-small-150.png)

`editor-ranges-en-small-150.png` — małe okno, pełna oś czasu; przyciski „Original / Selected ranges” są odsłonięte.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Library → clip → Edit clip.

![editor-compact-timeline-en-small-150, EN, 1000 × 640](screens/editor-compact-timeline-en-small-150.png)

`editor-compact-timeline-en-small-150.png` — to samo okno po „Smaller timeline”: niski pasek z miniaturami i przebiegami, więcej miejsca na podgląd i narzędzia.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Smaller timeline.

![editor-file-en-small-150, EN, 1000 × 640](screens/editor-file-en-small-150.png)

`editor-file-en-small-150.png` — małe okno, „To file”.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → To file.

## Czego w galerii brakuje

- otwarty klip HEVC: sprawdza to test, a w kadrze galerii jest tylko przełącznik;
- nowsze obrazy kolejki, wyniku i planu z limitem rozmiaru (obecne powstały przed 057D);
- okna ustawień po angielsku, reguły kolekcji inteligentnych, „O programie” i okno niezapisanych zmian.

## Znane braki widoczne na obrazach

- W interfejsie angielskim po polsku zostają m.in. reguły i kolekcje inteligentne, część błędów odtwarzacza, „O programie” i okno niezapisanych zmian; tych widoków tu nie ma. Nazwy plików i folderów są danymi demonstracyjnymi i nie są tłumaczone.
- Małe okno edytora z pełną osią czasu: oś zajmuje około połowy okna, a podgląd jest niski; niższą oś włącza przycisk („Zmniejsz oś”). Po polsku czas pod podglądem łamie się na dwa wiersze.
- `editor-file-en-small-150`, `editor-small-150-file-pl`: pusta przestrzeń nad czasem filmu.
- Nie sprawdzano podglądu prawdziwego okna (DWM).

## Jak galeria powstaje

Obrazy zapisuje test interfejsu przez bramkę pochodzenia: obraz nie powstaje, gdy w kadrze jest ścieżka z literą dysku, UNC, ścieżka rozszerzona Windows, adres `file:`, ścieżka profilu, adres e-mail, tytuł okna spoza zbioru fikcyjnego, tekstura nieposiadana przez aplikację albo folder biblioteki spoza folderu roboczego. Każdy plik został obejrzany w pełnym rozmiarze przed dodaniem.
