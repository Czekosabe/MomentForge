# ADR 0026 — Tryby zapisu: szybki (stream copy) i dokładny (D-069)

Status: **REKOMENDOWANY — szybki zapis zrealizowany w Task 013; zapis dokładny ODROCZONY do Phase 04-B**. Data: 2026-12-03.

## Decyzja

1. **„Wytnij i zapisz” = zapis szybki**: kopiowanie pakietów (FFmpeg remux, bez dekodowania i bez kodowania). Obraz, kodek i ścieżki audio pozostają bitowo takie jak w źródle (porównanie sum CRC pakietów w scenariuszach). Zero nowych enkoderów i bibliotek.
2. **Brak cichej zmiany granic.** Plan (`plan_fast_save`) liczy rzeczywiste granice: zapis zaczyna się od **czystego startu** (klatka kluczowa bez obrazów wiodących), więc początek może wypaść wcześniej (`Cover`, domyślnie) albo później (`Inside`) niż wybrano; koniec wypada na granicy punktu podziału. Okno pokazuje **przed zapisem** rzeczywiste granice i różnicę (czas i liczbę klatek) i wymaga potwierdzenia „Zapisz mimo różnic”; przy cięciu dokładnym potwierdzenie nazywa się „Zapisz”. Przycisk nigdy nie ukrywa przybliżonego cięcia.
3. Pakiety audio kopiuje się, gdy ich **początek** leży w wycinku obrazu; pakietów audio się nie ucina. Przesunięcia startu ścieżek są zachowane (w MP4 jako lista edycji w skali czasu filmu — `movie_timescale` = NWW skal strumieni, bo domyślne 1000 zaokrągla do ms).
4. Przy łączeniu zakresów (`Joined`) znaczniki czasu są przesuwane przez dokładny `Time`; przeskalowania niedokładne są **liczone i raportowane**. Matroska ma ziarno 1 ms (zaokrąglenie zliczane — L-79).
5. **Blokery szybkiego zapisu** (jawne komunikaty, nic nie jest zapisywane): brak zakresów; ścieżka o nieznanym położeniu; wtopienie głośności; ścieżki brak w źródle; zakres bez klatki / bez czystego startu (strumienie open-GOP); VFR z powtórzonymi PTS (odrzucony przy skanie).
6. **Metadane**: lista dozwolonych kluczy strumienia (`language`, `title`/`name`, niegeneryczny `handler_name`); metadane kontenera nie są przenoszone (w tym `STEELSERIES_META*`); raport „przeniesione / ponownie wyliczone przez muxer / pominięte” jest częścią wyniku.
7. **Zapis dokładny (ponowne kodowanie H.264/AAC, inteligentne renderowanie)** nie jest częścią Task 013: wymaga enkodera i decyzji licencyjnych (LGPL bez x264 — kodek sprzętowy MF/NVENC byłby jedyną dopuszczalną drogą bez zgody na nową bibliotekę). Plan: raport fazy, sekcja „Phase 04-B”.

## Konsekwencje

* Użytkownik dostaje szybki, bezstratny zapis z uczciwym raportem różnic; dokładność do klatki wymaga fazy 04-B.
* MP4 wyjściowy ma `moov` na końcu (bez `faststart`) — jak nagrania GG; L-80.
