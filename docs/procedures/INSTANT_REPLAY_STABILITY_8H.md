# Plan rzeczywistego testu stabilności 8 h — Instant Replay (Phase 07) — NIE URUCHOMIONY

Status: **NOT RUN** (przygotowanie: Task 046–047, 2026-12-19). Polecenie koordynatora: plan, automatyczne zabezpieczenia i instrumentacja teraz; uruchomienie dopiero przed zamknięciem Phase 07. Symulacja modelu (`replay-buffer::sim`, 8 h symulowanych) **nie zastępuje** tego testu: nie obejmuje kodera, przechwytywania, dysku, sterowników ani GPU.

## 1. Cel i hipotezy do obalenia
1. Instant Replay działa 8 h bez wzrostu zasobów (pamięć prywatna, uchwyty, obiekty GDI/USER, pamięć GPU, liczba plików i bajtów bufora) poza ustalonym limitem.
2. Strata obrazów ≤ 0,5 % (limit) i ≤ 0,25 % (cel) — **limity nie zmieniają się** — na całej długości i w każdym oknie 10 min.
3. Każdy zapis klipu w trakcie testu jest dokładny (zakres `[T − X, T)`, pierwszy/ostatni obraz, długość, A/V, 3 niezależne ścieżki audio), bez zatrzymania przechwytywania.
4. Po 8 h, po awarii procesu i po restarcie: brak zbędnych plików, bufor w limicie, żaden segment bufora nie jest widoczny w bibliotece.

## 2. Scenariusz (wyłącznie własne, kontrolowane źródła)
- Źródło: okno testowe `mf-capwin` (animowane, znaczniki identyfikatorów obrazów) — **uwaga:** fixtura ma twardy limit 400 s; do 8 h wymagana jest wersja „soak” z jawnym, osobno zatwierdzonym limitem (np. 8 h 15 min) i tą samą ochroną (limit czasu życia, zamknięcie przez właściciela procesu), dodana PRZED uruchomieniem. Audio: trzy syntetyczne sygnały (gra, komunikator, mikrofon-symulowany), każdy rozróżnialny.
- Profil v1: 1080p60, H.264 NVENC 20 Mb/s, AAC 48 kHz, historia 5 min.
- Zapis klipu: co 7 min (≈ 68 zapisów), długości rotowane 15 s / 30 s / 1 / 2 / 5 min; co 10. zapis nakłada się z poprzednim; co 20. zapis wywołany tuż po zmianie długości historii.
- Zdarzenia: co 2 h zmiana źródła (nowa sesja), po 3 h kontrolowane zabicie kodera (własny proces), po 5 h zabicie procesu aplikacji i restart (bufor zostaje na dysku — ma być odrzucony jako nieaktualny), po 6 h wymuszony brak miejsca w katalogu bufora (kwota, nie pełny dysk systemowy).
- Warunek A/B: pierwsze 30 min bez Instant Replay (kontrola szumu środowiska), następnie 8 h z IR.

## 3. Instrumentacja (do dodania przed uruchomieniem; część istnieje)
- Próbkowanie co 10 s (`\Process V2(...)`: CPU, Working Set - Private, Handle Count; `\GPU Engine(...)`; `\GPU Process Memory`; wolne miejsce; bajty i liczba plików bufora; liczba przypięć i aktywnych zapisów z `Buffer::stats`).
- Dziennik zdarzeń aplikacji (`recorder_ui` / worker) z stanem IR i wynikami zapisów; sumy kontrolne zapisanych klipów.
- Weryfikacja każdego klipu niezależnym detektorem znaczników (jak L-298), nie tylko metadanymi kontenera.
- Kryterium nachylenia pamięci: regresja liniowa na oknie z wyłączeniem znanych skoków alokacji — **bez osłabiania progu 2,0 MiB/min** (L-299); skoki raportowane osobno.

## 4. Automatyczne zabezpieczenia (przerwanie testu bez szkody dla użytkownika)
- Przed startem i co 60 s: wolne miejsce ≥ 20 GB, commit < 80 %, brak procesów użytkownika w trybie pełnoekranowym i brak uruchomionych gier z listy wykrywania (`game-discovery`) — inaczej **przerwanie lub odroczenie**; test nigdy nie kończy cudzych procesów.
- Twardy limit czasu całego testu (8 h 30 min) przez obiekt zadania (`proc-job`, `KILL_ON_JOB_CLOSE`) — zabijane są wyłącznie własne procesy po PID + czasie utworzenia.
- Kwota katalogu bufora (`max_bytes` modelu) i oddzielny strażnik: bufor > 1,25 × limit → przerwanie z FAIL.
- Priorytet procesów testu niski; zakaz zmiany priorytetów cudzych procesów, zegarów GPU, ustawień Windows i NVIDIA.
- Bez wysyłania danych; wyniki w `perf-results/phase07-8h/<generacja>` zamrożone przez `freeze-measurement.ps1`.

## 5. Kryteria PASS / FAIL (zamrażane przed uruchomieniem)
- Strata obrazów ≤ 0,5 % całość i w każdym oknie 10 min (cel 0,25 % raportowany osobno); powtórzenia obrazów ≤ 0,5 %.
- Pamięć prywatna: nachylenie ≤ 2,0 MiB/min po wyłączeniu jawnych skoków; handle/GDI/USER: brak trendu (≤ 1 na godzinę); pamięć GPU: brak trendu.
- Bufor: bajty ≤ limit w każdej próbce; liczba plików = liczbie segmentów modelu; po zatrzymaniu 0 plików.
- Zapisy: 100 % z poprawną długością ±1 ramka AAC (21,33 ms) i dokładnością granic wg ustalonych w Task 047; zapisy skrócone dozwolone tylko po zdarzeniach (zmiana źródła, restart, brak miejsca) i oznaczone.
- Audio: brak przesłuchu, dryf ścieżek ≤ 21,33 ms na klip.

## 6. Czego plan nie obejmuje
Rzeczywiste gry, mikrofon, dźwięk systemu, pulpit — wymagają osobnej autoryzacji właściciela. Wynik testu na źródłach syntetycznych nie jest dowodem stabilności pod grą (ryzyko: rywalizacja o GPU/encoder).

## 7. Stan automatyzacji (Task 051, 2026-12-20) — próba rzeczywista nadal NIE URUCHOMIONA

- Silnik + generator: `crates/replay-engine/tests/soak_it.rs`; uruchomienie `scripts/run-replay-soak.ps1` (`-Mode Smoke` 135 s: PASS; `-Mode Full` wymaga `-DecisionId` i `MF_SOAK_FULL`, inaczej odmowa). Próbnik: `scripts/sample-replay-cost.ps1` (CPU, pamięć, uchwyty, I/O, GPU, VRAM drzewa procesów).
- **Dwa różne harmonogramy** (nie mylić): `Every` — zapis co 7 min ⇒ **68 zapisów** w 8 h; `Count` — **100 zapisów** równomiernie (co ≈ 288 s). Co 10. zapis nakłada się na poprzedni; długości 15/30/60/120/300 s.
- Strażnicy w teście: twardy limit czasu (8 h 30 min), wolne miejsce ≥ 20 GB, bufor ≤ 1,25 × limit; po przebiegu: jeden koder, 0 odrzuconych fragmentów, 0 przypięć, 0 resztek; każdy klip wg zamrożonej reguły `[T−X, T)`.
- **Nie zautomatyzowane (do dodania przed próbą):** zdarzenia co 2/3/5/6 h (zmiana źródła, zabicie kodera, zabicie aplikacji, brak miejsca), warunek A/B (30 min bez IR), strażnik gier/pełnego ekranu, analiza audio każdego klipu (w teście tylko obrazy), źródło `mf-capwin` (okno WGC; adapter jest tylko w teście `capture-win`). Źródło próby w Task 051 = generator w potoku.

## 8. Uzupełnienie Task 052–055 (2026-12-21; D-314, L-344) — plan na papierze, próba nadal NOT RUN

Próba pełna i każda seria krótszych przebiegów mająca ją zastąpić wymagają osobnej zgody właściciela związanej z planem i zakresem (konkretny `DecisionId` w [DECISIONS.md](../DECISIONS.md); agent go nie wpisuje). Źródła: tylko generator syntetyczny i własne okno testowe; bez gier, pulpitu, mikrofonu, dźwięku systemu.

- **Harmonogram:** 68 zapisów co 7 min (klipy 30 s / 300 s naprzemiennie, co 10. zapis dwa nakładające się w odstępie 10 s); czas planu 9 h 15 min z zapasem na zdarzenia. Zdarzenia: rotacja źródła co 2 h, awaria kodera w 3 h, awaria procesu w 5 h, brak miejsca w 6 h; **stała kolejność przy jednoczesności:** zmiana źródła → awaria kodera → awaria procesu → brak miejsca.
- **Licznik obrazu:** wzorzec v2 (24 bity + sesja 8 bitów + CRC-8); 8 h × 3600 s × 60 = 1 728 000 obrazów < 2^24, zawinięcie nie występuje; granice licznika sprawdzone na zegarze przyspieszonym (`pattern_it`, harmonogram na zegarze wirtualnym).
- **Sędzia i strażnicy:** sędzia niezależny (`tests/common/judge.rs`: obraz po obrazie, trzy ścieżki audio, `[T−X, T)`, tolerancja końca audio jedna ramka AAC); nadzór zewnętrzny `Invoke-MfSupervised` (limit twardy = czas planu + 3600 s dla Full, tętno `soak.csv`); ≥ 20 GiB wolnego, pamięć < 80 %, brak gry / pełnego ekranu, 1,25× rezerwy bufora = tylko awaryjne zatrzymanie.
- **Warunki przed osobną zgodą:** (1) cele czasowe zapisu 300 s spełnione albo jawnie odstąpione (L-341); (2) rozstrzygnięty lub zaakceptowany koszt przechwytywania okna (L-347); (3) krótkie próby ≤ 600 s i `restart_it` zaliczone na kodzie końcowym, rejestr sierot pusty; (4) wolne ≥ 20 GiB, brak gry, zasilanie sieciowe, bez zmiany ustawień systemu przez agenta; (5) `DecisionId` z hashem planu i zakresem.
