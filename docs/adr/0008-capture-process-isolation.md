# ADR 0008 — Izolacja procesowa przechwytywania: Supervisor + Capture Worker (D-022)

Status: **Accepted jako kierunek ograniczonego PoC** (decyzja koordynatora D-022, Task 005) — **nie jest ostateczną architekturą produktu** (rozstrzygnięcie po P01-F). Nie twierdzimy, że izolacja usuwa pierwotną przyczynę zachowania ALPC (L-18).
Data: 2026-12-01 · Decydent: koordynator (kierunek PoC); implementacja i pomiary: agent · Podstawa: [raport końcowy](../phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md), [ADR 0007](0007-capture-lifecycle-scheduling-time.md) R3/R5.

## Kontekst

Każdy nowy `GraphicsCaptureItem` zostawiał port `ALPC Port` do końca życia MTA procesu, choć obiekt elementu był niszczony (L-18); niszczenie całego MTA powodowało awarię kolejnej sesji (L-21). Dotychczasowe dane: dodatkowe porty po `CreateForWindow`, wzrost przy kolejnych elementach, **brak kumulacji** w zbadanym scenariuszu procesu potomnego, niestabilność przy niszczeniu MTA. **Nie potwierdzono, że przyczyną jest błąd Windows.** Koordynator: nie tolerować nieograniczonego wzrostu uchwytów ALPC w procesie długotrwałym; zatwierdzić izolację procesową jako kierunek PoC.

## Decyzja

Dwa procesy, jeden aktywny worker:

| Rola | Odpowiedzialność |
|---|---|
| **Supervisor** (`mf-supervisor`, biblioteka `capture_poc::supervisor`) | weryfikuje autoryzowane źródło **w chwili startu** (proces, HWND, PID, wymagana generacja); uruchamia własnego workera w `Job Object` z `KILL_ON_JOB_CLOSE` (proces tworzony wstrzymany → przypisanie → wznowienie); monitoruje heartbeat i postęp; żąda kontrolowanego zakończenia (`STOP`), po czasie łaski kończy **wyłącznie job workera**; potwierdza zakończenie procesu i pusty job; zachowuje powód; zwalnia uchwyty (RAII); **nie restartuje** i **nie uruchamia kolejnego workera** bez nowej autoryzacji; process-wide guard „maks. jeden aktywny worker” |
| **Capture Worker** (`mf-worker`, `capture_poc::worker`) | kotwica MTA, D3D11/WinRT, **jeden** `GraphicsCaptureItem` na zweryfikowane źródło (`ItemMode::Reuse`), WGC, Frame Scheduler, ograniczona pula tekstur (≤ 4), wykrywanie utraty źródła (co 50 ms), zwolnienie własnych zasobów, kontrolowany koniec; żyje tylko w zakresie jednej autoryzowanej sesji; odmawia startu bez znanej generacji |

Kanał sterujący ([`ipc.rs`](../../poc/capture-poc/src/ipc.rs)): tekstowe linie przez potoki stdin/stdout workera, każda ≤ 512 B; supervisor → worker: `STOP` (koniec wejścia = supervisor zniknął, worker kończy sam); worker → supervisor: `HELLO`, `HB <postęp> <ms>` co 250 ms (postęp = licznik iteracji pętli capture, rośnie co ≤ 50 ms, stoi przy zawieszeniu), `ERROR`, `ENDED reason=… live_frames=… leased_textures=…`. **Żadne klatki wideo ani tekstury nie przechodzą przez IPC.** Kolejka zdarzeń po stronie supervisora ograniczona (256, heartbeat porzucany przy przepełnieniu i liczony).

Reguły zakończenia: (1) najpierw `STOP`; (2) po `grace` (domyślnie 3 s) `TerminateJobObject` — worker i jego potomkowie, nic poza tym; aplikacja źródłowa użytkownika i obce procesy nigdy nie są kończone; (3) zawsze: potwierdzenie wyjścia, pusty job, zwolnienie uchwytów procesu/wątków/jobu/potoków, zapis powodu; (4) po utracie źródła worker kończy sesję i **nie przechwytuje innego okna**; (5) brak nieograniczonych restartów. Przyszły enkoder P01-D może działać w tym samym workerze (brak transportu tekstur między procesami). Nie wymaga uprawnień administratora; wykorzystuje istniejące Job Object i RAII z `mf-harness` ([ADR 0005](0005-process-control-and-thread-metric.md)).

## Dokumentacja pierwotna (D-013; odczytana w całości 2026-12-01, [RESEARCH.md](../RESEARCH.md))

- *Job Objects*: „closing the last job object handle terminates all associated processes” przy `KILL_ON_JOB_CLOSE`; domyślnie procesy potomne `CreateProcess` należą do jobu; przynależność jest trwała; bez `BREAKAWAY_OK` dziecko nie może się uwolnić.
- *Terminating a Process*: przy zakończeniu procesu uchwyty obiektów jądra są zamykane automatycznie (obiekty żyją, dopóki istnieją inne uchwyty); `TerminateProcess` **nie** wywołuje powiadomień DLL ani procedur zakończenia i nie kończy procesów potomnych; zalecane zakończenie kooperatywne → stąd `STOP` przed terminacją. Dokumentacja nie opisuje zasobów GPU/WinRT — zwolnienie pamięci GPU workera jest **niezmierzone** (zakres niewiedzy w raporcie).
- *Screen capture*: element może być powiązany z wieloma sesjami po zgodzie; `Recreate` odrzuca istniejące klatki; klatek nie wolno przechowywać po zwrocie do puli; strona nie opisuje `Closed`, apartamentu ani ponownego użycia elementu po zatrzymaniu sesji — polegamy na własnych pomiarach.

## Opcje odrzucone

Tolerowanie +1 portu ALPC na każdy nowy element w jednym długim procesie (sprzeciw koordynatora: nieograniczony wzrost); restart całej aplikacji (ukrywa wyciek); zasoby capture w procesie UI (awaria przy niszczeniu MTA, L-21); usługa Windows / RPC / sieć (poza zakresem PoC).

## Konsekwencje

- Koszt: start procesu workera na źródło (zmierzony czas do pierwszego postępu, [raport](../phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md)), prosty protokół sterujący, dwa pliki binarne w pomiarach.
- Ryzyko otwarte: pierwotna przyczyna ALPC niewyjaśniona; zasoby GPU/jądra systemowe nie są przypisywalne do PoC z poziomu aplikacji; model nie był testowany z grą, pełnym ekranem wyłącznym ani anty-cheatem (R-03/R-04/R-08).
- `mf-fake-worker` (`src/bin`) to wyłącznie test double protokołu do testów integracyjnych supervisora bez GPU; `SourceCheck::SkippedForFakeWorkerTests` istnieje tylko dla niego — prawdziwy worker sam odmawia startu bez generacji.

## Weryfikacja / warunki ponownej oceny

Testy: `cargo test -p capture-poc` (w tym `tests/supervisor_fake.rs`, 13 przypadków cyklu życia bez GPU), scenariusze A06F/A07R2-B/A09F/A13F w `scripts/run-task005.ps1`. Ponowna ocena po P01-F, przy dodaniu enkodera (P01-D) lub gdy pojawi się zewnętrzne źródło wyjaśniające zachowanie ALPC.
