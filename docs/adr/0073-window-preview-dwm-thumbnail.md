# ADR 0073 — Podgląd wybranego okna w selektorze: jedna natywna miniatura DWM, bez pikseli w aplikacji (D-306)

Status: **PROPONOWANY** (agent, Task 044, 2026-12-16; do oceny koordynatora). Dotyczy [REQ-PRV-01…04](../REQUIREMENTS.md) (D-304), [L-310, L-311](../KNOWN_ISSUES.md). Wynik badania Task 042 (`perf-results/task042/05-PODGLAD-OKIEN-STUDIUM.md`) i PoC DWM na własnych oknach. Raport: [WINDOW_PREVIEW_TASK044](../phases/WINDOW_PREVIEW_TASK044.md).

## Kontekst
Selektor okna (ADR 0066) pokazuje listę tekstową; kilka okien tego samego programu trudno rozróżnić. Wymaganie: żywy podgląd **jednego** wybranego okna, bez przechwytywania, zapisu na dysk, dźwięku i bez wpływu na wybór źródła nagrania.

## Źródła pierwotne (D-013)
Microsoft Learn, „DWM Thumbnail Overview”: `DwmRegisterThumbnail` **tworzy relację** źródło → okno docelowe i niczego nie rysuje; miniatura pojawia się po `DwmUpdateThumbnailProperties` z `DWM_THUMBNAIL_PROPERTIES` (flagi `DWM_TNP_RECTDESTINATION`, `DWM_TNP_VISIBLE`, `DWM_TNP_SOURCECLIENTAREAONLY`); kolejne wywołania zastępują zestaw właściwości. Aplikacja nie otrzymuje pikseli (kompozycja po stronie DWM). Zgłoszenie społeczności (nie dokumentacja oficjalna): miniatura rysuje się **nad** zawartością okna docelowego i nad kontrolkami dziecka. Zachowanie dla okien zminimalizowanych i chronionych oraz koszt GPU: **luka w dokumentacji** (nie zakładano).

## Decyzja (proponowana)
1. Nowy crate `window-preview` (`crates/window-preview`): `model` (czysty: dopasowanie z zachowaniem proporcji, przeliczenie punktów UI na piksele fizyczne), `controller` (automat jednej rejestracji, generyczny wobec backendu, testowalny na atrapie), `sys` (jedyny `unsafe`: `DwmRegisterThumbnail`, `DwmUpdateThumbnailProperties`, `DwmQueryThumbnailSourceSize`, `DwmUnregisterThumbnail`, `IsWindow`, `IsIconic`, `GetWindowDisplayAffinity`, `GetWindowThreadProcessId`; wpisy w [UNSAFE_INVENTORY](../UNSAFE_INVENTORY.md)).
2. Zasady kontrolera: najwyżej **jedna** rejestracja (poprzednia zwalniana **przed** nową); zwolnienie przy zamknięciu panelu, trybie monitora, zmianie wyboru i w `Drop`; `DwmUpdateThumbnailProperties` tylko przy zmianie rozmiaru źródła lub prostokąta; flaga „tylko obszar klienta” od rejestracji (rozmiar 640×360, nie 642×399; Task 042 W2); cel = HWND **i** PID właściciela (uchwyt użyty ponownie przez inny proces ⇒ „zamknięte”, nigdy podgląd cudzego okna); okno chronione przed przechwyceniem (`WDA ≠ NONE`), zminimalizowane, zamknięte lub niezarejestrowane ⇒ stan „niedostępny” z powodem; **brak jakiejkolwiek ścieżki wyboru innego okna lub pulpitu**.
3. Interfejs: panel 320×180 pt w selektorze (tryb okna), identyfikator `mf.rec.preview`, nazwa dostępnościowa „Podgląd wybranego okna: <stan lub tytuł>” (PL/EN, klucze `rec.preview.*`), zdarzenie `preview` w dzienniku (stan, bez tytułów). Miniatura jest **ukrywana**, gdy panel nie jest w pełni widoczny, otwarte jest wyskakujące menu egui albo inna warstwa egui zakrywa którykolwiek z pięciu punktów panelu (DWM rysuje nad zawartością).
4. Uchwyt okna głównego z `eframe::Frame` (`raw-window-handle` 0.6, już w `Cargo.lock`); brak uchwytu ⇒ „niedostępny”.
5. **Podgląd po najechaniu (REQ-PRV-03) NIE wchodzi do v1**: koszt miniatury DWM (CPU/GPU `dwm.exe`) pozostaje niezmierzony, a wymaganie dopuszcza wdrożenie tylko po potwierdzeniu kosztu i bezpieczeństwa. Mechanizm kontrolera (jedna miniatura, szybkie zwalnianie) jest gotowy pod ten wariant (kandydat: opóźnienie 400 ms, 320×180, jedna dodatkowa miniatura).
6. Odrzucone: osobna sesja WGC na okno listy (przechwytywanie, ryzyko dla Instant Replay, wymóg autoryzacji); piksele w aplikacji; zapas w postaci przechwycenia pulpitu.

## Konsekwencje i ryzyka
* **Poprawność wizualna miniatury NOT RUN** (obiektywny odczyt pikseli ekranu to przechwytywanie pulpitu — brak autoryzacji); potwierdzono wyłącznie API (HRESULT 0, rozmiar = obszar klienta, stany w dzienniku prawdziwej aplikacji). Status funkcji ograniczony: „stan API zweryfikowany, wygląd nieweryfikowany”.
* Kolejność Z względem wgpu/egui: opisana w literaturze jako „nad zawartością”, **niezweryfikowana obrazowo**; zabezpieczenia z pkt 3 są środkiem zaradczym, nie dowodem.
* Koszt CPU/GPU/pamięci `dwm.exe` i aplikacji: **NOT RUN** (wymaga animowanego źródła i poprawnie dobranych liczników; lekcja W6 z Task 042); zmierzono wyłącznie brak wycieków uchwytów, obiektów GDI i USER w 200 cyklach i górną granicę jednej rejestracji.
* DPI inne niż bieżące (125 %, 150 %): przeliczenie zweryfikowane arytmetycznie (testy jednostkowe); **rzeczywista zmiana skali systemu NOT RUN** (zmiana ustawień Windows wymaga zgody).
* Okno główne zminimalizowane lub niewidoczne: miniatura znika razem z oknem docelowym (nie testowano obrazowo).
