# ADR — Architecture Decision Records

Format ADR w MomentForge (jeden plik = jedna decyzja, numeracja rosnąca `NNNN-slug.md`):

```text
# ADR NNNN — Tytuł
Status: Proposed | Accepted | Superseded by NNNN | Rejected
Data: RRRR-MM-DD   Decydent: właściciel / koordynator / agent (rekomendacja)
## Kontekst   ## Opcje   ## Decyzja (lub Rekomendacja)   ## Konsekwencje   ## Weryfikacja / warunki ponownej oceny
```

Reguły: ADR ze statusem `Proposed` nie jest decyzją ostateczną. Zatwierdza właściciel/koordynator. Zmiana decyzji = nowy ADR zastępujący stary. Rejestr zbiorczy: [../DECISIONS.md](../DECISIONS.md).

| ADR | Tytuł | Status |
|---|---|---|
| [0001](0001-record-architecture-decisions.md) | Rejestrowanie decyzji, język, repozytorium | **Accepted** (potwierdzony przez koordynatora 2026-11-30) |
| [0002](0002-rust-anything.md) | Rust Anything — nie wykorzystywać | **Accepted** (koordynator, 2026-11-30) |
| [0003](0003-licensing-policy.md) | Polityka licencyjna FFmpeg/kodeków/UI | **Accepted** jako kierunek polityki (konfiguracja i zgodność prawna niezatwierdzone; licencja aplikacji otwarta) |
| [0004](0004-technology-direction.md) | Kierunek technologiczny do weryfikacji PoC | **Proposed** (zatwierdzony wyłącznie jako plan badawczy Phase 01) |
| [0005](0005-process-control-and-thread-metric.md) | Kontrola drzewa procesów testowych i metryka wątków (P01-0R) | **Accepted** dla poc/measurement-harness |
| [0006](0006-windows-bindings-p01-a.md) | Wiązania Windows dla PoC P01-A (windows vs windows-sys) | **Proposed** (decyzja badawcza) |
| [0007](0007-capture-lifecycle-scheduling-time.md) | Cykl życia źródła capture, scheduler klatek i podstawa czasu (P01-AR) | **Proposed** (reguły z PoC; izolacja procesowa = propozycja) |
| [0008](0008-capture-process-isolation.md) | Izolacja procesowa przechwytywania: Supervisor + Capture Worker (D-022) | **Accepted** jako kierunek ograniczonego PoC (nie ostateczna architektura; pierwotna przyczyna ALPC nadal niewyjaśniona) |
| [0009](0009-hardware-encoding-path.md) | Ścieżka kodowania sprzętowego w PoC P01-D: Media Foundation (asynchroniczne sprzętowe MFT) (D-034) | **Accepted** jako ścieżka badawcza PoC (D-036); nie ostateczna architektura kodowania — natywne NVENC/AMF pozostają kandydatami |
| [0010](0010-playback-backend-poc.md) | Backend odtwarzacza w PoC P01-G: Media Foundation Source Reader (D-039) | **Accepted jako kandydat badawczy** (koordynator, Task 008; nie ostateczny backend) — wybór badawczy PoC; FFmpeg/libav i libmpv pozostają kandydatami; HEVC wymaga decyzji |
| [0011](0011-hevc-backend-ffmpeg-lgpl.md) | Dodatkowy backend HEVC: FFmpeg/libav w konfiguracji LGPL (D-040) | **Proposed** — rekomendacja badawcza po spike'u; bez migracji i integracji |
| [0012](0012-ui-framework-egui.md) | Technologia UI: egui/eframe 0.37.0 + wgpu jako kandydat (D-042) | **Proposed** — rekomendacja badawcza po P01-H; Slint/iced tylko z dokumentacji |
| [0013](0013-library-storage-sqlite.md) | Magazyn biblioteki klipów: SQLite przez rusqlite (D-048) | **Accepted** (wybór biblioteki — właściciel; szczegóły do przeglądu) |
| [0014](0014-process-split-library-player-editor.md) | Podział na procesy: biblioteka / odtwarzacz / edytor / worker nagrywania (D-049) | **Proposed** — rekomendacja; bez implementacji |
| [0015](0015-container-probe-hardening.md) | Sonda metadanych: utwardzony parser kontenerów jako bramka przed MF (D-050) | **Accepted** jako zasada `media-core` (do przeglądu) |
| [0016](0016-thumbnail-service-and-cache.md) | Usługa miniatur i pamięci podręczne: ograniczone kolejki i limity bajtowe (D-051) | **Accepted** jako zasada; limit dysku — propozycja |
| [0017](0017-data-location-and-native-folder-dialog.md) | Lokalizacja danych aplikacji i natywne okno wyboru folderu (D-057) | **Accepted** jako zasada `library-app` (do przeglądu) |
| [0018](0018-clip-identity-user-data-and-migrations.md) | Tożsamość klipu, dane użytkownika poza wierszami indeksu, migracje schematu (D-055) | **Accepted** jako zasada `library` (do przeglądu) |
| [0019](0019-player-architecture-and-audio-output.md) | Architektura odtwarzacza, wielościeżkowe audio, WASAPI w trybie współdzielonym (D-060) | **Rekomendowana** (Task 011, do przeglądu) |
| [0020](0020-decode-isolation-minimal-safeguards.md) | Izolacja dekodowania: minimalne zabezpieczenia w procesie, bez procesu pomocniczego (D-061) | **Rekomendowana** (Task 011, do przeglądu) |
| [0021](0021-clip-identity-fp2.md) | Tożsamość klipu v2 (`fp2`), egzemplarz a treść (D-062; uzupełnia 0018) | **Rekomendowana** (Task 011, do przeglądu) |
| [0022](0022-second-decoder-backend-hevc-plan.md) | Drugi backend dekodowania (HEVC): plan Phase 03-B (D-063) | **Proponowany** — wymaga zgody właściciela |
| [0023](0023-ffmpeg-backend-in-shared-player-model.md) | Backend FFmpeg (HEVC, D3D11VA) w modelu odtwarzacza, w procesie (D-064; uzupełnia 0022) | **Rekomendowany** (Task 012, do przeglądu) |
| [0024](0024-exact-rational-timeline.md) | Dokładny wymierny model czasu i indeks pakietów; rozstrzyga L-71 (D-067) | **Rekomendowany** (Task 013, do przeglądu) |
| [0025](0025-multi-range-edit-model.md) | Model edycji wielu zakresów: niedestrukcyjny, półotwarte rozłączne zakresy, historia, ścieżki audio (D-068) | **Rekomendowany** (Task 013, do przeglądu) |
| [0026](0026-fast-and-exact-save-modes.md) | Tryby zapisu: szybki (stream copy, zrealizowany) i dokładny (odroczony do 04-B) (D-069) | **Rekomendowany** (Task 013, do przeglądu) |
| [0027](0027-output-file-safety.md) | Bezpieczeństwo pliku wyjściowego: plik tymczasowy, weryfikacja, publikacja bez nadpisania, anulowanie, awaria (D-070) | **Rekomendowany** (Task 013, do przeglądu) |
| [0028](0028-ffmpeg-in-window-and-remux.md) | FFmpeg w oknie (tryb eksperymentalny), remux i utwardzenie FFI; rozliczenie odchylenia od 0022 (D-071) | **Rekomendowany** (Task 013, do przeglądu) |
| [0029](0029-local-publication-check.md) | Lokalna kontrola warunków publikacji PUB-R01 (D-073) | **Rekomendowany** (Task 014, do przeglądu) |
| [0030](0030-exact-save-and-encoder-choice.md) | Zapis dokładny (do klatki) i wybór enkodera: NVENC domyślny, Media Foundation opcjonalny (D-075; rozwija 0026) | **Rekomendowany** (Task 014, do przeglądu) |
| [0031](0031-helper-process-isolation.md) | Proces pomocniczy dla zapisu dokładnego (Job Object), badanie izolacji skanu/remuxu/odtwarzacza (D-076) | **Rekomendowany** (Task 014, do przeglądu) |
| [0032](0032-crash-recovery-registry.md) | Rejestr zapisów w toku i odzyskiwanie po awarii; częściowy sukces wielu klipów (D-077; rozstrzyga L-81) | **Rekomendowany** (Task 014, do przeglądu) |
| [0033](0033-smart-rendering-plan.md) | Inteligentne renderowanie — wyłącznie plan (D-078) | **Proponowany** — nie zaimplementowany |
| [0034](0034-ffi-loading-hardening.md) | Utwardzenie ładowania FFmpeg i walidacja ABI (D-079; domyka L-82) | **Rekomendowany** (Task 014, do przeglądu) |
| [0035](0035-export-model-and-size-control.md) | Model eksportu i kontrola rozmiaru pliku: trzy obietnice jakości, limit w bajtach, pomiar i ≤ 3 próby (D-080) | **Rekomendowany** (Task 015, do przeglądu) |
| [0036](0036-capability-table-with-evidence.md) | Tabela możliwości z dowodem i wybór kodera (D-081) | **Rekomendowany** (Task 015, do przeglądu) |
| [0037](0037-media-helper-process-for-scan-and-remux.md) | Proces pomocniczy mediów: skan źródła i zapis szybki poza procesem okna (D-082; zmienia D-076) | **Rekomendowany** (Task 015, do przeglądu) |
| [0038](0038-resource-guard-res01.md) | Strażnik zasobów RES-01 dla kosztownych operacji (D-083) | **Rekomendowany** (Task 015, do przeglądu) |
| [0039](0039-game-discovery-and-source-selection-plan.md) | Wykrywanie gier, wybór źródła, profile i widoki biblioteki — wyłącznie plan (D-084) | **Proponowany** — nie zaimplementowany |
| [0040](0040-helper-artifact-sets-and-verified-launch.md) | Zestawy artefaktów i zweryfikowane uruchomienie `mf-mediahelper` (D-085; część L-95) | **Rekomendowany** (Task 016, do przeglądu) |
| [0041](0041-runtime-capability-resolution.md) | Rozstrzyganie tabeli możliwości w czasie działania (D-086; rozszerza 0036) | **Rekomendowany** (Task 016, do przeglądu) |
| [0042](0042-constant-rate-labelling-after-interleave.md) | Etykieta stałej częstotliwości po `interleave` (L-92, D-087) | **Rekomendowany** (Task 016, do przeglądu) |
| [0043](0043-audio-modes-and-mix-limiter.md) | Tryby audio eksportu i limiter miksu (D-088) | **Rekomendowany** (Task 016, do przeglądu) |
| [0044](0044-bounded-export-queue.md) | Ograniczona lokalna kolejka eksportu (D-089) | **Rekomendowany** (Task 016, do przeglądu) |
| [0045](0045-folder-scope-and-saved-views.md) | Zakres folderów i zapisane widoki biblioteki (D-090) | **Rekomendowany** (Task 017, stan roboczy) |
| [0046](0046-doc07-commit-delta.md) | Dwufazowe sprawdzanie liczby commitów DOC-07 (D-091) | **Rekomendowany** (Task 017, poprawka bramki) |
| [0047](0047-picture-count-and-mp4-without-edit-list.md) | Liczba obrazów wyniku eksportu i MP4 bez listy edycji (D-092, D-093) | **Rekomendowany** (Task 017-R) |
| [0048](0048-output-integrity-validation.md) | Integralność pliku wynikowego: przepisanie MP4 i walidacja przez dekodowanie (D-094, D-095, D-096) | **Rekomendowany** (Task 017-S) |
| [0049](0049-timeline-assets-helper-service.md) | Miniatury i przebiegi fali osi czasu jako ograniczone usługi z jednym helperem (D-098, D-099) | **Rekomendowany** (Task 017-T) |
| [0050](0050-autosave-and-folder-watcher.md) | Autosave opisu edycji, watcher folderów, wspólna weryfikacja zestawu FFmpeg, tożsamość klipu w edytorze (D-100…D-102, D-104, D-105) | **Rekomendowany** (Task 017-U) |
| [0051](0051-armed-overlapped-folder-watch.md) | Watcher folderów: uzbrojenie przy starcie, wywołanie nakładkowe, ograniczona kolejka, weryfikacja FFmpeg związana z folderem (D-106, D-107) | **Rekomendowany** (Task 017-V) |
| [0052](0052-delegated-publication-authorization.md) | Delegowana autoryzacja publikacji (D-109, D-112, L-134) | **Przyjęty** (Task 019) |
| [0053](0053-experimental-smart-render-and-access-proof.md) | Dowód punktów dostępu z tablic próbek i eksperymentalny moduł smart-render (D-123…D-126) | **Przyjęty jako eksperyment** (Task 021) |
| [0054](0054-safe-exact-seek-and-smart-render-publication.md) | Bezpieczny dokładny seek i kontrakt publikacji smart rendering (D-127…D-130) | **Przyjęty** (Task 022; smart rendering nadal eksperyment) |
| [0055](0055-clip-organization-and-smart-collections.md) | Organizacja klipów, kolekcje inteligentne i grupowanie (D-131…D-137) | **Przyjęty** (Task 023) |
| [0056](0056-hevc-source-and-evidence-integrity.md) | HEVC jako źródło edycji, integralność dowodu publikacji, rozdzielenie poprawności od czasu (D-139…D-143) | **Przyjęty** (Task 024) |
| [0057](0057-game-discovery-engine.md) | Silnik wykrywania gier: dowody zamiast nazw, tożsamość procesu, odpytywanie migawką (D-144…D-148) | **Przyjęty** (Task 025) |
| [0058](0058-recording-core-foundation.md) | Fundament silnika nagrywania: fragmentowany MP4 + surowe ścieżki audio, helper FFmpeg w Job Object, źródła syntetyczne (D-152, D-153) | **Przyjęty w ograniczonym zakresie** (Task 026; koordynator 2026-12-09, D-154: backend testowy, bez ostatecznego formatu/NVENC/licencji FFmpeg) |
| [0059](0059-window-capture-wgc.md) | Przechwytywanie jednego okna przez WGC (CreateForWindow) połączone z Recording Core; tożsamość źródła, jeden proces na sesję, slot według czasu przechwycenia (D-156…D-161) | **Przyjęty w ograniczonym zakresie** (Task 027) |
| [0060](0060-capture-slot-smoothing-and-trace.md) | Wygładzanie wyboru slotów, rozliczenie pojedynczych obrazów (ślad), weryfikacja historycznego manifestu (D-163…D-168) | **Przyjęty w ograniczonym zakresie** (Task 028; runda 2: D-170…D-175, `cap-g4` 228 PASS / 3 FAIL; runda 3: D-176…D-180, `cap-g5` 315 PASS / 0 FAIL, L-220 naprawione; runda 4: D-182…D-186, `cap-g6` 314 PASS / 1 FAIL; decyzja koordynatora 2026-12-10, D-187…D-189: zakres zaakceptowany z jawnym odstępstwem L-221 i ograniczoną gwarancją GDI; publikacja wstrzymana — L-226, D-190, potem uodpornienie testów D-191…D-193, publikacja ponownie wstrzymana — L-228, D-194, potem po decyzji D-195 commit 26; L-221, L-223 (odroczenie), L-224, L-227 otwarte) |
| [0061](0061-process-loopback-audio-capture.md) | Przechwytywanie dźwięku niezależnych procesów testowych (WASAPI process loopback, tryb drzewa INCLUDE), szew `AudioFeed`, tożsamość źródła, wspólna oś czasu, dowód z pliku (D-196…D-205) | **Przyjęty w ograniczonym zakresie** (D-203; Task 029 — WASAPI process loopback INCLUDE, własne procesy testowe; bez ostatecznej architektury źródeł, polityki FFmpeg, formatu końcowego i IPC) |
| [0062](0062-audio-drift-correction-and-source-resilience.md) | Ograniczona korekcja dryfu zegara źródeł audio, trwała utrata tożsamości, kontrakt aktywacji, pamięć drzewa, symulowane źródła niezależne, analiza na kanał (D-206…D-214) | **Przyjęty w ograniczonym zakresie** (D-215; Task 030 — Recording Core, estymacja dryfu, ograniczona korekcja, Catmull-Rom, rozliczanie próbek, utrata źródła, ograniczone bufory; bez korekcji fizycznego zegara mikrofonu) |
| [0063](0063-audio-source-trust-and-consent-model.md) | Docelowy model zaufania do źródeł audio i zgody użytkownika: zakresy zgody (jeden proces / drzewo / plik wykonywalny), launchery, śledzenie drzewa zdarzeniami, uchwyty przeciw ponownemu użyciu PID, nakładanie, odwołanie, granice bezwarunkowe (D-224) | **Proponowany** — kierunek przyjęty przez koordynatora (D-230); decyzje 1–7 proponowane (Task 031 §6; wyłącznie projekt, L-234 otwarte, brak implementacji dla dowolnych aplikacji) |
| [0064](0064-documentation-knowledge-structure.md) | Struktura wiedzy projektu: krótkie dokumenty startowe, jedno źródło stanu, obowiązkowy odczyt przed operacją, dosłowne archiwum z manifestem SHA-256, kontrola DOC-10 (D-232, D-237) | **Przyjęty** w zakresie wdrożonej organizacji wiedzy (D-238), 2026-12-11 |
| [0065](0065-common-capture-source-model.md) | Wspólny model źródła przechwytywania obrazu (gra, okno, monitor): tożsamość, dostępność, wybór, zgoda, sesja, utrata, odmowy; jeden silnik `recording-core`; backend okna testowego, kontrakty monitora i gry (D-239, D-240) | **Przyjęty** w zakresie zaimplementowanego i zweryfikowanego modelu (D-242), 2026-12-11 |
| [0066](0066-user-selected-window-picker.md) | Wybór okna przez użytkownika (Window Picker): lista okien bez przechwytywania, tożsamość okna bez nonce, `UserSelectedWindowPolicy`, stan UI po pierwszym obrazie | **Podjęty w fazie** (agent, Task 034), 2026-12-11; kierunek zaakceptowany przez koordynatora wyłącznie w zakresie zweryfikowanym (D-245, 2026-12-12); Task 034 zaakceptowany, commit 32 (D-246) |
| [0067](0067-configurable-global-hotkeys.md) | Konfigurowalne globalne skróty klawiszowe: czysty model konfiguracji, rejestrator `RegisterHotKey` na własnym wątku, wspólny kontrakt akcji nagrywania przycisków i skrótu | **Przyjęty w zakresie zweryfikowanym** (koordynator, akceptacja końcowa Task 035, D-249; potwierdzony D-252), 2026-12-12; uzupełnienie L-260 (D-247…D-249) |
| [0068](0068-user-selected-monitor-capture.md) | Monitor wybrany przez użytkownika: tożsamość źródła logicznego i celu fizycznego (sól sesji, odcisk, odcisk topologii), `UserSelectedMonitorPolicy`, backend WGC `CreateForMonitor` zablokowany stałą przed utworzeniem sesji do rzeczywistej weryfikacji (D-253, D-254) | **PRZYJĘTY w zakresie zaimplementowanym i zweryfikowanym** (koordynator, D-256; Task 036) — kod rozwojowy, blokada `LIVE_MONITOR_CAPTURE_RELEASED = false`; rzeczywiste przechwytywanie monitora `NOT RUN` |
| [0069](0069-localization-foundation.md) | Fundament lokalizacji (LOC-1): własny crate `localization`, zasoby `.lang` (angielski bazowy i zapasowy), wybór automatyczny według języka interfejsu użytkownika Windows, ustawienie Automatyczny / Polski / English bez restartu, stabilne identyfikatory `mf.*` (D-260…D-262) | **PRZYJĘTY w zakresie zweryfikowanym** (koordynator, D-266; Task 037) |
| [0072](0072-instant-replay-architecture.md) | Architektura Instant Replay: segmentowany bufor kołowy, zapis klipu bez zatrzymania przechwytywania, rozdzielenie od transportu znaczników czasu (D-305; Task 043) | **PROPONOWANY** (agent, 2026-12-16; do oceny koordynatora) |
| [0073](0073-window-preview-dwm-thumbnail.md) | Podgląd wybranego okna w selektorze: jedna natywna miniatura DWM, bez pikseli w aplikacji, kontroler jednej rejestracji (D-306; Task 044) | **PROPONOWANY** (agent, 2026-12-16; do oceny koordynatora) |
| [0074](0074-instant-replay-buffer-storage.md) | Bufor Instant Replay: model segmentów, kontrakt „Save Clip” `[T−X, T)` i nośnik RAM / dysk / hybryda (D-308; Task 046) | **PROPONOWANY** (agent, 2026-12-19; do oceny koordynatora) |
| [0075](0075-instant-replay-media-pipeline.md) | Potok medialny Instant Replay: ciągły multiplekser fMP4, zapis klipu przez sklejenie fragmentów, granice klipu (D-309; Task 047) | **PROPONOWANY** (agent, 2026-12-20; do oceny koordynatora) |
| [0076](0076-instant-replay-ui-hotkey-contract.md) | Instant Replay: kontrakt sterowania (przycisk i skrót), model stanów, bramka wydania (D-310; Task 048) | **PROPONOWANY** (agent, 2026-12-20; do oceny koordynatora) |
| [0077](0077-instant-replay-segment-writer.md) | Instant Replay: zapis segmentów przez nadzorowany proces FFmpeg LGPL (AVI przez stdin → fMP4), dowód kompletności fragmentu, adapter backendu (D-311; Task 049) | **PROPONOWANY** (agent, 2026-12-20; do oceny koordynatora) |
| [0078](0078-start-screen-and-navigation.md) | Ekran Start i pasek nawigacji (Start / Biblioteka / Nagrywanie), zimna paleta grafitu, uczciwy stan zablokowanej funkcji (D-314; Task 055) | **PROPONOWANY** (agent, 2026-12-21; do oceny koordynatora) |
