# Galeria interfejsu MomentForge — podgląd wersji roboczej

**Podgląd wersji roboczej na danych demonstracyjnych.**

| Pole | Wartość |
|---|---|
| Etap | Task 057–057C — kandydat kodu 052–057 (lokalny, **kod jeszcze nieopublikowany**: obrazy pokazują wygląd, którego nie ma na `main`) |
| Bazowy commit (poprzedni opublikowany) | `398460aa51c5165c2d9925e1e2738ca646245375` |
| Render | własny render CPU (`softrender`) kształtów `egui` 0.37 aplikacji, dane fikcyjne; **to nie jest zrzut ekranu ani okna systemu** — antyaliasing i kolory warstwy systemowej mogą się różnić |

Stały adres tej galerii: `https://github.com/Czekosabe/MomentForge/blob/main/docs/ui-review/README.md`. Adres przypięty do konkretnego commita podaje raport zadania (nie zapisuje się go w plikach galerii).

## Co działa, co jest symulowane, co niedostępne

- **Działa** (na danych demonstracyjnych): wszystkie widoki oznaczone „działa” poniżej, w tym odtwarzacz i edytor z prawdziwym procesem pomocniczym na wygenerowanym klipie testowym.
- **Symulowane:** `start-buffer-simulated-pl` — syntetyczny backend testowy Instant Replay; nic nie jest przechwytywane ani buforowane.
- **Niedostępne w tej wersji:** Instant Replay (`INSTANT_REPLAY_RELEASED = false`) i przechwytywanie monitora (`LIVE_MONITOR_CAPTURE_RELEASED = false`) — ekran Start mówi to wprost.
- **Skąd obrazy:** 31 obrazów wyrenderowano w 057C z obecnego kodu kandydata (wszystkie ekrany Start, Biblioteka, Nagrywanie, Ustawienia i edytor). Cztery obrazy odtwarzacza (`player-*`) pochodzą z 057; widoku odtwarzacza od tamtej pory nie zmieniano.

## Dane i prywatność

Każdy obraz powstał z wyjścia interfejsu na znanych danych fikcyjnych: fikcyjna lista okien, syntetyczne pliki, klip testowy wygenerowany z własnego wzoru ruchu i tonów. W żadnym kadrze nie ma prywatnych źródeł, listy okien systemu, monitorów, cudzych klipów, kont, schowka, pulpitu, gier ani dźwięku użytkownika. Miejsca na dysku roboczym są w obrazach zastąpione neutralną etykietą; sam produkt nadal pokazuje zwykłe ścieżki. Obrazy to płaskie PNG (RGBA, alfa = 255 w każdym pikselu) bez metadanych (tylko fragmenty IHDR, IDAT, IEND), każdy ≤ 1 000 000 bajtów, bezstratnie przekompresowany.

## Widoki

### Start

![Start, PL, 1360 × 820](screens/start-pl.png)

`start-pl.png` — cały ekran Start: jedno oznaczenie stanu („Niedostępne w tej wersji” z „Nic nie jest przechwytywane ani buforowane”), tarcza, trzy karty, osobno „Historia · Klip”.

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

`start-small-150-pl.png` — Start w oknie 1000 × 640 przy skali 150 % (667 × 427 punktów): niższy nagłówek i zmniejszona tarcza zamiast zniknięcia.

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

`start-history-and-save-small-150-pl.png` — ta sama lista na małym oknie: mieści się w oknie i nie zasłania paska nawigacji.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → tarcza, okno 1000 × 640 przy skali 150 %.

![Instant Replay, szczegóły, PL, 1360 × 820](screens/instant-replay-details-pl.png)

`instant-replay-details-pl.png` — szczegóły Instant Replay w zwykłej wersji: niedostępne, z powodem; okno wyśrodkowane; ustawienia długości widoczne.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Szczegóły.

![Start, bufor aktywny — SYMULOWANE, PL, 1360 × 820](screens/start-buffer-simulated-pl.png)

`start-buffer-simulated-pl.png` — SYMULACJA: syntetyczny backend testowy, nic nie jest przechwytywane; bufor aktywny, przycisk „Zapisz ostatnie 1 min”, historia 5 min.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | SYMULOWANE | softrender, egui 0,37 |

Droga od uruchomienia: niedostępne w tej wersji (backend testowy).

### Biblioteka

![Biblioteka, PL, 1360 × 820](screens/library-pl.png)

`library-pl.png` — tryb przeglądania: nagłówek (tytuł, „Szukaj klipów…”, Filtry, sortowanie, Siatka/Lista, Więcej), drugi wiersz (widok, liczba wyników, Odśwież, Zaznacz, Grupuj), lewa kolumna widoków i trzy karty 16:9; bez kolumny po prawej, gdy nic nie jest zaznaczone.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka.

![Biblioteka, zaznaczony klip, PL, 1360 × 820](screens/library-details-pl.png)

`library-details-pl.png` — zaznaczony klip: pasek akcji (Otwórz klip, Edytuj klip, Pokaż w Eksploratorze, Szczegóły).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → kliknij klip.

![Biblioteka, szczegóły klipu, PL, 1360 × 820](screens/library-details-open-pl.png)

`library-details-open-pl.png` — szczegóły rozwinięte pod klipami: plik, ścieżki audio, tagi, notatka.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → kliknij klip → Szczegóły.

![Biblioteka, układ listy, PL, 1360 × 820](screens/library-list-pl.png)

`library-list-pl.png` — ta sama biblioteka w układzie listy.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → Lista.

![Biblioteka, dodawanie folderu, PL, 1360 × 820](screens/library-add-folder-pl.png)

`library-add-folder-pl.png` — dostęp do folderów: rozwinięte „Dodaj folder i dane aplikacji” (wybór folderu albo ścieżka — tu fikcyjna „Klipy-demo”).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka → Dodaj folder i dane aplikacji.

![Biblioteka, pusta, PL, 1360 × 820](screens/library-empty-pl.png)

`library-empty-pl.png` — pusta biblioteka mówi, co zrobić; nic nie jest ukryte ani usuwane.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka (bez dodanego folderu).

![Biblioteka (EN), EN, 1360 × 820](screens/library-en.png)

`library-en.png` — ten sam widok po angielsku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| EN | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Library, język angielski.

![Biblioteka, małe okno 150 %, PL, 1000 × 640](screens/library-small-150-pl.png)

`library-small-150-pl.png` — małe okno: niższy nagłówek, najpierw klipy; widoki i foldery schowane w nazwanym panelu „Widoki i foldery”.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Biblioteka, okno 1000 × 640 przy skali 150 %.

![Biblioteka, małe okno 150 %, panel rozwinięty, PL, 1000 × 640](screens/library-small-150-panel-pl.png)

`library-small-150-panel-pl.png` — panel „Widoki i foldery” rozwinięty na małym oknie.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Widoki i foldery.

### Nagrywanie

![Nagrywanie ręczne, PL, 1360 × 820](screens/recording-pl.png)

`recording-pl.png` — lista okien po lewej (wszystkie 5 widoczne), podgląd i akcja po prawej; stan początkowy „Wybierz okno”, „Tylko obraz” widoczne, bez automatycznego wyboru.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Nagrywanie.

![Nagrywanie, małe okno 150 %, PL, 1000 × 640](screens/recording-small-150-pl.png)

`recording-small-150-pl.png` — ten sam ekran na małym oknie: węższa lista okien.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Start → Nagrywanie, okno 1000 × 640 przy skali 150 %.

### Ustawienia

![Ustawienia, PL, 1360 × 820](screens/settings-pl.png)

`settings-pl.png` — otwarte menu ustawień (cztery pozycje: język, skróty klawiszowe, Instant Replay, o programie); zawartość okien ustawień poza zakresem obrazu.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa (tylko menu) | softrender, egui 0,37 |

Droga od uruchomienia: Start → Ustawienia.

### Odtwarzacz i edytor

![Odtwarzacz i mikser, PL, 1360 × 820](screens/player-and-mixer-pl.png)

`player-and-mixer-pl.png` — prawdziwy klip testowy (wzór ruchu z numerami klatek i trzema ścieżkami dźwięku): obraz, pasek czasu bezpośrednio pod obrazem, prawy panel z zakładkami Dźwięk / Notatki i tagi / Informacje.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Biblioteka → kliknij klip → Otwórz klip → Odtwarzaj.

![Odtwarzacz, zakładka Informacje, PL, 1360 × 820](screens/player-info-pl.png)

`player-info-pl.png` — zakładka Informacje: plik, kodek, dekoder.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Informacje.

![Odtwarzacz, małe okno 150 %, PL, 1000 × 640](screens/player-small-150-pl.png)

`player-small-150-pl.png` — małe okno: obraz i sterowanie, narzędzia w panelu otwieranym na żądanie.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Biblioteka → klip → Otwórz klip, okno 1000 × 640 przy skali 150 %.

![Odtwarzacz, małe okno 150 %, narzędzia, PL, 1000 × 640](screens/player-small-150-tools-pl.png)

`player-small-150-tools-pl.png` — panel narzędzi otwarty (dźwięk, notatki i tagi, informacje).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Narzędzia.

![Edytor, przebiegi dźwięku, PL, 1360 × 820](screens/editor-timeline-waves-pl.png)

`editor-timeline-waves-pl.png` — stan przed wyborem: brak zakresów, miniatury i przebiegi trzech ścieżek (cisza w innym miejscu każdej, ciszej od 4. sekundy), przyciski „+” i „−”.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: Biblioteka → klip → Edytuj klip.

![Edytor, dwa zakresy, PL, 1360 × 820](screens/editor-two-ranges-pl.png)

`editor-two-ranges-pl.png` — jeden podgląd, jeden transport, narzędzia po prawej w zakładkach Zakresy / Odsłuch / Do pliku, oś czasu z miniaturami i falami u dołu; dwa zakresy (0–2 s i 4–6 s).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Edytuj klip, „Dodaj zakres w kursorze (A)” dwa razy, czasy wpisane w polach.

![Edytor, zakładka Odsłuch, PL, 1360 × 820](screens/editor-listen-pl.png)

`editor-listen-pl.png` — wyciszenie, solo i głośność ścieżek w podglądzie (ścieżka 1 ściszona do 50%); plik się nie zmienia.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Odsłuch.

![Edytor, zakładka Do pliku, PL, 1360 × 820](screens/editor-file-pl.png)

`editor-file-pl.png` — wybór ścieżek do pliku: „Ścieżka 1 · 50% na stałe”, „bez zmiany”, ścieżka 3 „nie trafi do pliku”; ostrzeżenie o ponownym kodowaniu dźwięku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Do pliku.

![Edytor, eksport z limitem rozmiaru, PL, 1360 × 820](screens/editor-export-limit-pl.png)

`editor-export-limit-pl.png` — zakładka Do pliku w trybie eksportu: format, kodek, rozdzielczość, klatki i twardy limit 10 MB (kolumna przewinięta).

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Zapis i eksport… → eksport → maksymalny rozmiar pliku.

![Edytor, plan zapisu, PL, 1360 × 820](screens/editor-save-plan-pl.png)

`editor-save-plan-pl.png` — „Co zostanie zapisane” przed zapisem: kodek, rozdzielczość, ścieżki, limit rozmiaru, skutek dla każdej ścieżki, nazwa pliku; wymaga potwierdzenia.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Zapis i eksport… → Wytnij i zapisz….

![Edytor, plan „bez dźwięku”, PL, 1360 × 820](screens/editor-plan-no-audio-pl.png)

`editor-plan-no-audio-pl.png` — plan przy opcji „bez dźwięku” mówi wprost: „Plik bez dźwięku: żadna ścieżka do niego nie trafi.”

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Dźwięk: bez dźwięku → Wytnij i zapisz….

![Edytor, plan „jeden miks”, PL, 1360 × 820](screens/editor-plan-mix-pl.png)

`editor-plan-mix-pl.png` — plan przy opcji „jeden miks”: ścieżki 1 i 2 „w jednym miksie”, ścieżka 3 nie trafi do pliku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Dźwięk: jeden miks → Wytnij i zapisz….

![Edytor, trwający zapis i kolejka, PL, 1360 × 820](screens/editor-queue-pl.png)

`editor-queue-pl.png` — pasek postępu z anulowaniem i jedno oczekujące zadanie w kolejce eksportu; wyjście z edytora jest wtedy zablokowane.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Zapisz, potem drugi plik → Dodaj do kolejki.

![Edytor, wynik zapisu, PL, 1360 × 820](screens/editor-save-result-pl.png)

`editor-save-result-pl.png` — zakończony eksport: liczba bajtów zmierzonego pliku, „Oryginał pozostał bez zmian”, przycisk otwarcia wyniku.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1360 × 820 px | 100 % | 1360 × 820 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Zapisz.

![Edytor, małe okno 150 %, PL, 1000 × 640](screens/editor-small-150-pl.png)

`editor-small-150-pl.png` — edytor na małym oknie z jednym zakresem: podgląd, transport, kolumna narzędzi (przewijana), oś czasu z miniaturami i falami.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Edytuj klip, okno 1000 × 640 przy skali 150 %.

![Edytor, małe okno 150 %, Do pliku, PL, 1000 × 640](screens/editor-small-150-file-pl.png)

`editor-small-150-file-pl.png` — zakładka Do pliku na małym oknie.

| Język | Rozmiar obrazu | Skala | Rozmiar logiczny (punkty egui) | Stan | Render |
|---|---|---|---|---|---|
| PL | 1000 × 640 px | 150 % | 667 × 427 | działa | softrender, egui 0,37 |

Droga od uruchomienia: … → Do pliku.

## Znane braki widoczne na obrazach

- Miniatury w Bibliotece i na ekranie Start to zastępniki: pliki demonstracyjne (798 B) nie mają ramek obrazu, stąd „Nie udało się wczytać miniatury” lub „Ładowanie…” i „0 MB”. Na małym oknie napis dotyka krawędzi karty.
- `library-en`: nagłówek i paski są po angielsku, lewa kolumna i część napisów nadal po polsku (`tylko`, `available`, ucięte `…unchan…`).
- `start-small-150-pl`: przyciski „Otwórz Bibliotekę” i „Szczegóły” wystają kilka pikseli poza dolną krawędź karty.
- Zakładka „Do pliku” nie mieści się w kolumnie narzędzi; kolumna jest przewijana, więc każdy obraz pokazuje jej fragment.
- Małe okno (150 %): na eksport i jego pola **nie ma obrazu**. W 057C wykryto, że szerokie pola „Nazwa”/„Folder” rozpychały kolumnę narzędzi i obraz nachodził na nią; szerokość pól ograniczono, a `editor-small-150-file-pl` nie pokazuje już nachodzenia. Widoku eksportu na małym oknie po poprawce nie wyrenderowano.
- Błąd zbyt małego limitu rozmiaru ma w polskim interfejsie fragment po angielsku (KNOWN_ISSUES); nie ma go na obrazach.
- Brak w galerii: wybór prawdziwego okna w Nagrywaniu i zawartość okien ustawień.

## Jak galeria powstaje

Obrazy zapisuje test interfejsu przez bramkę pochodzenia: obraz nie powstaje, gdy w kadrze jest ścieżka z literą dysku, UNC, ścieżka rozszerzona Windows, adres `file:`, ścieżka profilu, adres e-mail, tytuł okna spoza zbioru fikcyjnego, tekstura nieposiadana przez aplikację albo folder biblioteki spoza folderu roboczego. Każdy plik został obejrzany w pełnym rozmiarze przed dodaniem (obrazy `player-*` w 057).
