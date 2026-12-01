# ADR 0007 — Cykl życia źródła capture, scheduler klatek i podstawa czasu (P01-AR)

Status: **Proposed — reguły z PoC P01-AR, nie ostateczna architektura produktu** (ADR 0004 pozostaje Proposed; punkt „izolacja procesowa” poniżej jest **propozycją do decyzji koordynatora**).
Data: 2026-11-30 · Podstawa: [raport P01-AR](../phases/PHASE_01_P01_AR_CAPTURE_RELIABILITY.md), pomiary A03R–A15 na własnym oknie syntetycznym (WGC, jedno urządzenie, n = 1 na scenariusz).

## Kontekst
P01-A pokazało, że capture okna przez WGC działa (A03: 100% unikalnych klatek 1080p60), ale ujawniło: powtórne dostawy tych samych klatek, brak zdarzenia `Closed`, narastanie uchwytów przy kolejnych sesjach, niewyjaśnione narastanie pamięci i ujemne różnice względem `SystemRelativeTime`. P01-AR zbadało przyczyny i zbudowało ograniczony fundament pod przyszłe P01-D (enkoder).

## Reguły

### R1. Tożsamość źródła i wykrywanie utraty
Sesja jest ważna tylko dopóki: proces źródła działa (uchwyt otwarty od startu — PID nie może zostać użyty ponownie), `IsWindow(hwnd)`, okno nadal należy do tego PID i **niesie tę samą generację** (unikalny znacznik opublikowany przez źródło w tytule). `IsWindow` samo nie wystarcza (uchwyty są recyklingowane — dokumentacja). Kontrola co 50 ms, zmierzone wykrycie 38–63 ms (kryterium ≤ 2000 ms); zdarzenie `Closed` jest dodatkowym sygnałem, **nie** wymaganym (nie dotarło w 0 z 6 przebiegów diagnostycznych). Brak nowych klatek **nie** oznacza utraty źródła. Po utracie sesja kończy się z jawnym powodem (`window_gone`, `process_exited`, `window_pid_mismatch`, `window_generation_mismatch`, `source_closed_event`, `cancelled`, `duration_elapsed`) i nigdy nie przełącza się na inne okno o tym samym HWND. Ograniczenie: dla okien obcych (bez generacji) działają tylko reguły procesu/HWND/PID.

### R2. Własność i zwalnianie zasobów sesji
Wszystkie obiekty WinRT sesji (element, pool, sesja, tokeny zdarzeń) należą do jednej struktury z **idempotentnym** `shutdown` wywoływanym także z `Drop` (kolejność: wyrejestrowanie callbacków → zamknięcie sesji → zamknięcie poola → zwolnienie elementu). Klatki WGC są zamykane natychmiast po obsłużeniu; liczone są żywe klatki (0 na końcu każdej sesji w A03R–A15). Inicjalizacja ma punkty anulowania między etapami.

### R3. `GraphicsCaptureItem`: jeden na zweryfikowane źródło
Każdy NOWY element zostawia port `ALPC Port` do końca życia MTA procesu, choć obiekt jest niszczony (16/16 słabych referencji zwolnionych) — przyczyna po stronie komponentu systemowego, mechanizm niezweryfikowany. Ten sam element używany ponownie przez wiele sesji nie powoduje wzrostu. Reguła: **jeden element na aktywne, zweryfikowane źródło**, ponownie używany; przy zmianie tożsamości poprzedni jest zwalniany przed utworzeniem nowego; brak globalnego cache wszystkich okien. Pozostaje liniowy wzrost (+1 port na element) od liczby **różnych** źródeł w życiu procesu.

### R4. Kotwica MTA
Proces utrzymuje apartament MTA (`CoIncrementMTAUsage`). Bez niej zakończenie ostatniego wątku MTA niszczy apartament, a kolejna sesja (nowy wątek) kończy się naruszeniem ochrony pamięci (zbuforowane fabryki WinRT).

### R5. Izolacja procesowa — **zatwierdzona jako kierunek ograniczonego PoC (D-022, Task 005; zob. [ADR 0008](0008-capture-process-isolation.md))**; treść poniżej to oryginalna propozycja z P01-AR
Sesja przechwytywania w procesie potomnym na źródło usuwa wzrost uchwytów związany z nowymi elementami (A07R `switch-process`: stałe 117/117/117 uchwytów w procesie nadrzędnym przez 20 źródeł). To środek **ograniczenia**, nie usunięcia przyczyny; koszt: start procesu na źródło, IPC dla enkodera, złożoność. Nie wolno ukrywać wycieku restartami aplikacji.

### R6. Klatki i tekstury
Klatka WGC nie jest trzymana bezterminowo. Gdy potrzebna jest dłużej, kopiowana (GPU→GPU, `CopyResource`) do tekstury **należącej do aplikacji** z **ograniczonej puli** (4); `Lease` zwraca teksturę, zmiana rozmiaru tworzy nową generację puli; wyczerpanie puli = klatka niekopiowana + licznik. Brak kopiowania pełnych klatek do RAM; **nie jest to zero-copy** (1 kopia GPU na przybycie ~0,42 ms @1080p w testowym układzie; kopie wewnętrzne systemu: `UNVERIFIED`).

### R7. Scheduler klatek
Źródło dostarcza w swoim tempie; scheduler trzyma jedną najnowszą klatkę; sloty wyznaczane wymiernie i dokładnie (bez dryfu, `60000/1001` bez błędu), PTS ściśle rosnące; CFR powtarza ostatnią klatkę przy bezczynnym źródle; spóźniony tick daje **jedną** klatkę i jawny raport pominiętych slotów (brak serii nadrabiającej); VFR jako osobna polityka; po końcu źródła nic nie jest generowane. Scheduler **nie deduplikuje** i nie porównuje pikseli: powtarzanie id przez API nie jest defektem (decyzja koordynatora 2026-11-30). Id syntetyczne tylko do walidacji.

### R8. Podstawa czasu
Rozróżniane: czas źródła, prezentacji, kompozytora, przybycia, pobrania, schedulera, przyszły PTS enkodera. Zmierzone: `SystemRelativeTime` jest **późniejszy** niż callback (100% dostaw, p50 −14,1 ms) i niż `Present` źródła (p50 +18,1 ms) — nie jest miarą opóźnienia ani czasu przechwycenia. Jako oś czasu strumienia używać QPC chwili przybycia + PTS slotów schedulera; znaczniki surowe zachowywać (jednostki, konwersja `raw·freq/10⁷`, QPF 10 MHz zapisywany w raportach).

### R9. Diagnostyka ograniczona
Domyślna ścieżka nie ma struktur rosnących z czasem: histogramy o stałym rozmiarze, licznik id O(1), kolejki i pula z twardymi limitami; szczegółowy log klatek jest osobnym, domyślnie wyłączonym trybem z limitem wierszy (strumieniowo na dysk). Kwantyle przybliżone (błąd ≤ 1/32 ms), min/max dokładne.

## Konsekwencje
- Warstwa capture produktu ma wdrożyć R1–R4 i R6–R9; R5 wymaga decyzji koordynatora.
- A04R (zarejestrowane kryterium serii powtórzeń) i A11R (p95 ticku harnessu) zakończyły się FAIL — zob. raport §8.2 i §11; nie zmieniają reguł powyżej.
- R-03, R-04, R-08 pozostają **otwarte** (brak testów na grach, pełnoekranowym trybie wyłącznym i anty-cheat; brak pomiaru wpływu na FPS gry).
- Ograniczenia ważności: jedno urządzenie (Windows 11 — R-19), jedno okno syntetyczne, n = 1 przebieg 10-minutowy na scenariusz; P01-D (kodowanie) i P01-C (synchronizacja audio) nie rozpoczęte.
