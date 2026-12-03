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
