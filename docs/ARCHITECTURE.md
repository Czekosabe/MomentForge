# ARCHITECTURE — wstępna koncepcja architektury

**Status: KONCEPCJA WSTĘPNA (Phase 00). Nie jest zatwierdzoną architekturą.** Nie istnieje kod. Każdy wybór technologiczny to `[REKOMENDACJA]` do weryfikacji PoC w Phase 01 ([ROADMAP.md](ROADMAP.md)); uzasadnienia i źródła: [RESEARCH.md](RESEARCH.md). Wymagania: [REQUIREMENTS.md](REQUIREMENTS.md).

## 1. Zasady projektowe

1. **Modularność w jednym workspace Cargo**, wyraźne granice crate'ów, brak zależności cyklicznych; zależności tylko „w dół”.
2. **Dane płyną potokami z ograniczonymi buforami** (back-pressure), nie „kolejkami do nieskończoności” (P4).
3. **Ciężka praca poza UI** (P5); UI tylko renderuje stan i wysyła komendy.
4. **Izolacja ryzykownych komponentów** (natywne dekodery/enkodery, parsery plików) — procesem pomocniczym, jeśli PoC uzasadni; nie dodajemy wieloprocesowości „na zapas”.
5. **Własność zasobów jest jawna** (RAII dla uchwytów COM/GPU/FFmpeg); każdy zasób ma właściciela, limit i test wycieku.
6. **Niedestrukcyjność**: stan edycji = opis (EDL/projekt), media źródłowe tylko do odczytu.
7. **Czas jest jednym z bytów pierwszej kategorii**: jedna podstawa czasu (monotoniczny zegar QPC) dla A/V; konwersje do czasów kontenera na brzegu.

## 2. Widok warstwowy (proponowany podział crate'ów — nazwy robocze)

```text
                         ┌───────────────────────────────┐
                         │  app (bin): UI + orkiestracja │   <- proces główny
                         └──────────────┬────────────────┘
        ┌───────────┬───────────┬───────┴─────┬───────────┬────────────┐
        │ library   │ player    │ editor      │ export    │ recorder   │   <- funkcje (domena)
        │ (index,   │ (A/V sync,│ (EDL, undo, │ (kolejka, │ (źródła,   │
        │ thumbs,DB)│ mixer)    │ recovery)   │ size ctl) │ replay buf)│
        └─────┬─────┴─────┬─────┴──────┬──────┴─────┬─────┴──────┬─────┘
              │           │            │            │            │
        ┌─────┴───────────┴────────────┴────────────┴────────────┴─────┐
        │ media-core: probe, demux/mux, decode, encode, typy czasu,     │   <- fundament
        │ budżety zasobów, błędy, tracing, bufory ograniczone           │
        └───────┬───────────────────────┬──────────────────────┬────────┘
                │                       │                      │
        ┌───────┴──────┐        ┌───────┴───────┐      ┌───────┴────────┐
        │ ffmpeg-bridge│        │ capture-win   │      │ audio-win      │   <- adaptery platformy/FFI
        │ (FFI/proces) │        │ (WGC, DXGI,   │      │ (WASAPI,       │
        │              │        │  D3D11)       │      │  process loopb)│
        └──────────────┘        └───────────────┘      └────────────────┘
```

Uwagi: (a) `ffmpeg-bridge` może być procesem pomocniczym lub biblioteką — **decyzja po P01-D/F**; (b) `capture-win` i `audio-win` są jedynymi miejscami z dużą ilością `unsafe`/COM, ukrytymi za bezpiecznym API; (c) `media-core` nie zna UI; (d) `library` nie zależy od `recorder` (REQ-LIB-09, REQ-PLY-06 — aplikacja użyteczna bez silnika nagrywania).

## 3. Potoki danych (koncepcyjnie)

### 3.1. Nagrywanie (Capture → Encode → Mux)

```text
WGC/DXGI ──(tekstura D3D11, na GPU)──► konwersja kolorów (GPU) ──► enkoder HW ──► pakiety wideo ─┐
WASAPI źródło #1 ─► resampler ─► mixer grupy ─► enkoder audio (track 1) ─► pakiety audio 1 ────────┤
WASAPI źródło #N ─► resampler ─► mixer grupy ─► enkoder audio (track K) ─► pakiety audio K ────────┴─► muxer ─► segment/plik
        └ znaczniki czasu wszystkich źródeł w jednej podstawie QPC; korekcja dryfu na brzegu audio
```

- Liczba źródeł i ścieżek **dynamiczna** (graf konfigurowany danymi: źródło → grupa → ścieżka).
- Rozróżnienie pojęć: *źródło* ≠ *ścieżka* ≠ *kanał* ≠ *miks* ([REQUIREMENTS.md §E](REQUIREMENTS.md#e-audio-engine-aud--krytyczne)).
- Utrata źródła (okno, urządzenie, proces) → zdarzenie, nie panika: ścieżka wypełniana ciszą/pominięta zgodnie z polityką, próba ponownego podłączenia z limitem prób i backoffem; stan widoczny dla użytkownika (REQ-CAP-07).

### 3.2. Instant Replay (bufor kołowy zakodowanych segmentów)

- Kodowanie w trybie ciągłym → segmenty o stałej długości (np. 1–5 s, `[WYMAGA-POC]`) z punktem rozpoczęcia (keyframe) na początku każdego segmentu.
- Przechowywanie: RAM, dysk lub hybryda — **wybór po pomiarach** (P01-E). Obowiązkowo: budżet bajtów i budżet czasu, usuwanie najstarszych, „pinning” segmentów używanych przez trwający zapis klipu, plik zapisu atomowy (tmp → rename).
- Zapis klipu: sklejenie segmentów (stream copy) bez ponownego kodowania; limity równoległych zapisów.
- Po awarii: segmenty na dysku z manifestem umożliwiają odzyskanie (REQ-REP-04).

### 3.3. Odtwarzanie

```text
plik ─► demux ─► dekoder wideo (HW→SW fallback jawny) ─► tekstura ─► UI (renderowanie)
        │
        └► dekodery audio (N ścieżek) ─► mixer (gain/mute/solo per ścieżka) ─► WASAPI render
zegar nadrzędny = zegar audio (lub systemowy przy braku audio); wideo dostosowuje się (drop/duplicate), VFR obsłużone przez PTS
```

### 3.4. Edycja i eksport

- **Projekt** (EDL): referencja do pliku źródłowego (ścieżka + odcisk: rozmiar/mtime/hash fragmentów), lista segmentów, per-ścieżka {gain, mute, solo, nazwa}, kadr/proporcje. Zapis atomowy + journal/autosave dla odzyskiwania sesji.
- **Eksport**: zadanie w kolejce → plan (stream copy vs przekodowanie; granice GOP) → wykonanie w procesie/wątku z limitem zasobów → plik tymczasowy → weryfikacja (`ffprobe`-podobna: czas, strumienie, rozmiar) → atomowy rename. Dla limitu rozmiaru: pętla **z górnym limitem prób** (parametr, np. 3) i marginesem; po wyczerpaniu — status `FAILED_SIZE_LIMIT` + propozycja zmian. Nigdy `SUCCESS` bez weryfikacji rozmiaru (REQ-EXP-06).

## 4. Kopiowanie klatek i pamięć GPU

Krytyczne dla P2/P3: nie przenosić surowych klatek 1080p/1440p/4K przez RAM bez potrzeby (1080p BGRA ≈ 8,3 MB/klatkę; 60 FPS ≈ 0,5 GB/s `[obliczenie arytmetyczne]`).

- Kierunek: *capture → konwersja → encode* w obrębie D3D11/GPU (tekstury); jawny licznik kopii w metrykach.
- W układach hybrydowych (iGPU+dGPU, jak na laptopie deweloperskim) możliwa konieczność kopii między adapterami — zmierzyć i udokumentować (R-03). **P01-A:** WGC działa na urządzeniu D3D11 utworzonym na dowolnym z dwóch adapterów (4 kombinacje render×capture, 100% unikalnych klatek 1080p60 w 20 s), ale koszt wewnętrznych kopii jest `UNVERIFIED` (niewidoczny z aplikacji).
- Wnioski z PoC P01-A dla warstwy capture (nie zatwierdzone, do ADR): (1) źródło może dostarczać **duplikaty** (do 2× nominalnego tempa; 10–20 kl./s dla treści statycznej) — deduplikacja obowiązkowa; (2) `GraphicsCaptureItem` tworzyć raz na okno (każde `CreateForWindow` zostawia uchwyt); (3) zamknięcie źródła wykrywać redundantnie (zdarzenie `Closed` nie nadeszło); (4) per-klatkowe diagnostyki muszą być ograniczone/agregowane; (5) tekstury z puli o stałej liczbie, każda klatka zwracana (`Close`), licznik żywych klatek jako metryka.
- Odtwarzacz: dekodowanie HW do tekstur; interop z warstwą renderującą UI (wgpu) — `[WYMAGA-POC]` (zero-copy vs jedna kopia GPU→GPU). Pula tekstur o stałej liczbie; backlog = utrata klatek **z liczeniem**, nie wzrost pamięci.

**Reguły z P01-AR (Task 004; [ADR 0007](adr/0007-capture-lifecycle-scheduling-time.md), Proposed):** klatka WGC zamykana natychmiast; gdy potrzebna dłużej — kopia GPU→GPU do tekstury z **ograniczonej puli** należącej do aplikacji (nie zero-copy, ~0,42 ms @1080p); scheduler trzyma jedną najnowszą klatkę, sloty wymierne i dokładne, bez serii nadrabiających, z jawnym raportem pominięć; tożsamość źródła (proces + HWND + PID + generacja) zamiast samego `IsWindow`; jeden element capture na zweryfikowane źródło; kotwica MTA; diagnostyka w stałej pamięci. Izolacja procesowa sesji = propozycja do decyzji koordynatora.

## 5. Budżety i polityki zasobów (zasada „brak nieograniczonych struktur”)

Każdy kanał/bufor/cache musi mieć: (1) limit liczbowy lub bajtowy, (2) politykę przepełnienia, (3) metrykę zajętości, (4) test obciążeniowy.

| Struktura | Limit (propozycja) | Polityka przepełnienia |
|---|---|---|
| Kolejka klatek capture→encoder | liczba klatek (np. 4–8, `[WYMAGA-POC]`) | drop najstarszej/najnowszej klatki + licznik `dropped_frames`; nigdy wzrost |
| Bufor audio per źródło | czas (np. 200–500 ms, `[WYMAGA-POC]`) | wstaw ciszę/pomiń + licznik zdarzeń |
| Bufor Instant Replay | bajty + sekundy | usuń najstarszy segment niepinowany; przy braku miejsca na dysku — komunikat i ograniczenie, nie crash |
| Cache miniaturek | bajty na dysku + liczba w RAM | LRU; budżet konfigurowalny |
| Cache dekodowanych klatek odtwarzacza | liczba klatek/bajty | LRU, czyszczone przy zamknięciu pliku |
| Kolejka eksportów | liczba zadań aktywnych (np. 1–2) | oczekiwanie; anulowanie sprząta pliki tymczasowe |
| Logi | rozmiar rotacji | rotacja, limit plików |

Konkretne wartości liczbowe pozostają `PROPOZYCJĄ` do czasu pomiarów ([PERFORMANCE.md](PERFORMANCE.md)).

## 6. Izolacja awarii

Matryca ryzyka procesowego (do rozstrzygnięcia w P01-F):

| Komponent | Ryzyko | Proponowana izolacja |
|---|---|---|
| Sondowanie/miniatury/dekodowanie nieznanych plików (FFmpeg na uszkodzonych danych) | crash/wyciek w kodzie natywnym | **proces pomocniczy** (lub `ffprobe`/`ffmpeg` CLI) z limitami i watchdogiem |
| Odtwarzacz (dekoder) | crash dekodera | rozważyć proces pomocniczy/wątek z `catch_unwind` jest **niewystarczające** dla błędów natywnych → proces |
| Capture + encode | awaria sterownika/utrata GPU | osobny proces „recorder host” (decyzja po pomiarze narzutu IPC i wpływu na FPS) — zaleta: crash UI nie przerywa nagrywania |
| Capture (PoC Task 005, D-022) | niszczenie MTA = awaria sesji (L-21); port ALPC na każdy nowy `GraphicsCaptureItem` (L-18) | **Supervisor + Capture Worker** (jeden aktywny worker, Job Object `KILL_ON_JOB_CLOSE`, sterowanie `STOP`/heartbeat bez klatek w IPC, bez automatycznych restartów) — [ADR 0008](adr/0008-capture-process-isolation.md); ograniczony PoC, nie ostateczna architektura (P01-F) |
| Edytor/biblioteka/UI | błędy logiczne | proces główny; autosave/journal |
| Baza SQLite | uszkodzenie | WAL, kopia, `integrity_check` przy starcie, odtwarzanie z indeksu plików |

Zasady: IPC z typowanym protokołem, wersjonowanie, limity rozmiaru komunikatów, watchdog + restart z limitem prób. **Złożoność wieloprocesowa wchodzi dopiero po ADR z pomiarami.**

## 7. Obsługa błędów i odzyskiwanie

- Błędy typowane z kontekstem; klasyfikacja: *recoverable* (retry/limit), *degraded* (fallback z informacją), *fatal dla zadania* (zadanie fail, aplikacja żyje), *fatal dla procesu* (restart usługi).
- Zapisy plików: tmp → fsync (gdzie uzasadnione) → atomowy rename. Journal dla projektów edycji i manifest dla segmentów replay.
- Przy starcie: skan niedokończonych zasobów (sesje, segmenty, tmp eksportu) → oferta odzyskania, **nigdy automatyczne usuwanie klipów** (P18).

## 8. Diagnostyka i telemetria lokalna

`tracing` do pliku lokalnego z rotacją; liczniki zasobów procesu (private bytes, working set, uchwyty), metryki potoków (dropped frames, zajętość buforów, dryf audio). **Zero telemetrii zdalnej** (P11/P17). Eksport diagnostyki tylko ręcznie przez użytkownika, z filtrowaniem danych osobistych.

## 9. Bezpieczeństwo i `unsafe`

- Polityka: `#![forbid(unsafe_code)]` w crate'ach domenowych; `unsafe` dozwolone wyłącznie w adapterach (`ffmpeg-bridge`, `capture-win`, `audio-win`) z komentarzem `SAFETY:`, testami i inwentarzem (bramka „unsafe”, [QUALITY_GATES.md](QUALITY_GATES.md)).
- Nie obchodzimy anti-cheat ani ochrony treści; nie wstrzykujemy kodu do procesów gier.
- Pliki multimedialne są **niezaufanym wejściem** (fuzzing/testy plików uszkodzonych — [TESTING.md](TESTING.md)).

## 10. Decyzje oczekujące (Phase 01+)

| ID | Pytanie | Rozstrzygnięcie |
|---|---|---|
| Q-ARCH-01 | Czy recorder działa w osobnym procesie? | P01-F + ADR |
| Q-ARCH-02 | FFmpeg przez biblioteki (jakie wiązania) czy proces CLI — gdzie? | P01-D/G + ADR |
| Q-ARCH-03 | UI framework | P01-H + ADR |
| Q-ARCH-04 | Format segmentów replay (MKV vs fMP4), RAM/dysk/hybryda | P01-E + ADR |
| Q-ARCH-05 | Odtwarzacz: własny pipeline vs libmpv | P01-G + ADR |
| Q-ARCH-06 | Polityka licencyjna FFmpeg/kodeków i licencja aplikacji | ADR 0003 (właściciel) |
| Q-ARCH-07 | Wiązania Windows (COM/WinRT) w adapterze capture: `windows` (RAII) vs `windows-sys` | [ADR 0006](adr/0006-windows-bindings-p01-a.md) — Proposed, decyzja badawcza z P01-A |
| Q-ARCH-09 | Izolacja procesowa sesji przechwytywania jako środek ograniczenia wzrostu uchwytów przy zmianie źródeł (A07R `switch-process`) — decyzja koordynatora | [ADR 0007 R5](adr/0007-capture-lifecycle-scheduling-time.md) — propozycja |
| Q-ARCH-08 | Zarządzanie procesami pomocniczymi (job object, start wstrzymany vs `PROC_THREAD_ATTRIBUTE_JOB_LIST`) | [ADR 0005](adr/0005-process-control-and-thread-metric.md) dla narzędzi testowych; dla aplikacji — P01-F |

Rejestr decyzji: [DECISIONS.md](DECISIONS.md).

## 11. Moduł nagrywania opcjonalny i zasoby na żądanie

Wynika z [REQ-MOD-01…04](REQUIREMENTS.md#k-moduł-nagrywania-opcjonalny-mod), [REQ-SCL-01…08](REQUIREMENTS.md#m-skalowalność-biblioteki-scl), [REQ-EDT-08…13](REQUIREMENTS.md#n-odtwarzacz-i-edytor--rozszerzenia-ply-07-edt-08). **Zasady projektowe (kierunek; weryfikacja pomiarem w kolejnych fazach, bez wyboru frameworka):**

1. **Podział na warstwy z jednokierunkową zależnością:** `media-core` (probe, metadane) → `library` (indeks, miniatury) → `player` → `editor` (EDL) → `export`; **`recording` jest osobnym, opcjonalnym modułem** zależnym od tych warstw, nigdy odwrotnie. Biblioteka, odtwarzacz, edytor i eksport kompilują się i działają bez `recording`.
2. **Wyłączony moduł nagrywania nie istnieje w czasie wykonania:** nie startuje capture worker, supervisor, sesja WGC, enkoder, strumienie audio (mikrofon/loopback) ani bufor Instant Replay; włączenie = uruchomienie procesów z [ADR 0008](adr/0008-capture-process-isolation.md) na żądanie, wyłączenie = zakończenie i potwierdzenie zwolnienia (brak procesów, uchwytów, VRAM). Weryfikuje to test „recording off” ([TESTING §6f](TESTING.md#6f-planowane-testy-i-benchmarki-wynikające-z-wymagań-task-007)).
3. **Indeks biblioteki:** magazyn metadanych (kandydat SQLite, REQ-LIB-16, decyzja po PoC) trzymany poza wątkiem UI; tożsamość pliku niezależna od wybranego folderu (kanoniczna ścieżka + identyfikator woluminu/pliku), by nakładające się foldery nie dublowały wpisów (REQ-LIB-13); stan „niedostępny” zamiast usuwania wpisu (REQ-LIB-12); aktualizacje **inkrementalne** per plik (REQ-SCL-05); skan uzgadniający o ograniczonym koszcie i niskim priorytecie.
4. **Potok miniaturek:** żądanie wynika z widocznego zakresu wirtualizowanej siatki (REQ-SCL-01), kolejka **ograniczona** i **anulowalna** (zadania poza widokiem są porzucane), ograniczona liczba równoległych dekodowań, cache RAM/VRAM/dysk z jawnymi limitami i metrykami (REQ-SCL-02…04), priorytet rozgrywki i aktywnego odtwarzania ponad zadaniami pomocniczymi (REQ-SCL-06).
5. **Model edycji (EDL):** projekt = opis, nie nowy plik. Wiele **niezależnych przedziałów** `[start, end)` na jednym źródle (lista dowolnej długości; REQ-EDT-08); operacje na ścieżkach audio per przedział; wynik = jeden połączony film albo N osobnych (REQ-EDT-11). Walidacja: puste przedziały odrzucane, nakładające się scalane z informacją ([D] REQ-EDT-13), kolejność chronologiczna jawna. Podgląd pomija niezaznaczone części (zależność od seek z P01-G, REQ-PLY-08/09).
6. **Dwa przepływy zapisu** (REQ-SAV-01…06) współdzielą EDL, ale nie ustawienia: **Tryb A** (stream copy na granicach klatek kluczowych, zachowanie parametrów, nowy plik w folderze źródłowym, bezkolizyjna nazwa) i **Tryb B** (pełne ustawienia, limit rozmiaru weryfikowany na pliku wynikowym, REQ-EXP-06). Oba: plik tymczasowy → weryfikacja → atomowy rename; oryginał nigdy nadpisany; usunięcie oryginału tylko po weryfikacji i jawnej zgodzie (REQ-SAF-01…04).
7. **Wewnętrzny format przechowywania** niezależny od eksportu (REQ-STO-01); kontener wewnętrzny nierozstrzygnięty do P01-E (REQ-STO-10); enkodery wybierane według rzeczywistych możliwości sprzętu, bez cichego fallbacku programowego (REQ-STO-04; zachowanie potwierdzone w P01-D).
## 12. Stan implementacji biblioteki (Phase 02-A, Task 009; wykonane lokalnie)

Zaimplementowane (jako `crates/`, nie PoC): **`media-core`** (model domenowy bez egui i backendu, utwardzony parser kontenerów, sonda bez dekodowania, budżety/anulowanie) → **`library`** (SQLite/WAL + migracje, skaner inkrementalny, `QueryService` z własnym połączeniem odczytu i generacjami żądań, `LibraryService` z wątkiem zapisującym, `ThumbService` z ograniczonymi kolejkami i cache bajtowym) → **`library-app`** (okno egui, adapter odtwarzania H.264 na `playback-poc`). Przepływ: UI nie dotyka bazy, plików ani dekodera — wysyła żądania do usług i odbiera wyniki w ograniczonych kolejkach; wątek UI nie sortuje (sortowanie w SQL). Granice zasobów: strony ≤ 24 × 128 wierszy, miniatury: kolejka ≤ 256, wyniki ≤ 64, tekstury ≤ 32 MiB, dysk ≤ 256 MiB (propozycja). Decyzje: [ADR 0013](adr/0013-library-storage-sqlite.md), [0015](adr/0015-container-probe-hardening.md), [0016](adr/0016-thumbnail-service-and-cache.md); **podział procesów** (okno biblioteki / odtwarzacz / edytor / worker nagrywania, proces tła **nie zbudowany**) — [ADR 0014](adr/0014-process-split-library-player-editor.md) (Proposed). Zmierzone koszty i problemy (pamięć dekodowania miniatur w procesie okna: L-52): [raport](phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md).

## 13. Stan implementacji odtwarzacza (Phase 03-A, Task 011; wykonane lokalnie)

Warstwy: `player` (model, miks, zegar, silnik; bez `unsafe`) → `audio-win` (WASAPI shared, jedyny `unsafe` audio) → `player-mf` (sesja MF: wideo + dekodery audio na ścieżkę) → adapter wątku odtwarzacza w `library-app` (komendy, skrzynka klatki, ograniczone zamknięcie). Zegar prezentacji = zegar urządzenia audio; synchronizacja mierzona wyłącznie na etapie prezentera. Decyzje: [ADR 0019](adr/0019-player-architecture-and-audio-output.md), [0020](adr/0020-decode-isolation-minimal-safeguards.md), [0021](adr/0021-clip-identity-fp2.md), [0022](adr/0022-second-decoder-backend-hevc-plan.md) (propozycja). Silnik jest gotowy do użycia w edytorze (pozycja, seek, ścieżki), ale nie zawiera przycinania ani eksportu.

## Backend dekodowania FFmpeg w modelu odtwarzacza (Task 012, ADR 0023)

`Session` (zegar audio, mikser, prezenter D3D11) jest niezależna od dekodera: wideo dostarcza implementacja `FrameSource` (Media Foundation: `VideoSource`; FFmpeg: `FfVideo` z `crates/player-ffmpeg`), audio implementacja `TrackSource` (`MfTrack`/`FfAudio`). Backend wybiera `OpenOptions.backend` — jawnie, bez cichego przełączania. FFmpeg: ładowanie dynamiczne czterech bibliotek z jawnego folderu (kontrola ABI i licencji LGPL), D3D11VA na urządzeniu aplikacji (tekstury bez kopii do pamięci systemowej), osobny demuxer na ścieżkę audio, `swresample` do stereo f32 48 kHz. Semantykę seeku (`Fast`/`ExactAtOrAfter`/`ExactInEffect`) realizuje wspólny, czysty `SeekSelector` (`crates/player/src/seek.rs`) na PTS w kolejności prezentacji — oba backendy podlegają tym samym testom względem referencji `ffprobe`. Kontrakt osi czasu dla edytora: `Session::{duration, position, seek_mode, seek_report, timeline}` (czas **źródła**; czas prezentacji z listą przedziałów zostanie zdefiniowany z edytorem, Phase 04). Pierwsza klatka po seeku nigdy nie jest odrzucana jako spóźniona.

## 14. Stan implementacji edytora (Phase 04-A, Task 013; wykonane lokalnie, checkpoint do przeglądu)

Warstwy (zależności tylko w dół; szczegóły: [raport fazy](phases/PHASE_04_A_MULTI_RANGE_EDITOR.md), ADR 0024–0028):

* **`crates/edit-core`** (`forbid(unsafe_code)`, bez zależności): `time` (dokładny `Time` i128, `TimeBase`, `Rounding`), `index` (`VideoIndex`/`AudioIndex`, punkty podziału, czyste starty), `range`/`edl` (`Document`, `Editor`, historia), `fastcut` (`plan_fast_save` → `FastSavePlan` albo lista blokerów), `plan` (`preview_step`), `savesafe` (`CancelToken`, `SourceGuard`, `TempFile`, `publish_no_clobber`, `run_save`). Czysta logika — testowana bez mediów i bez okna.
* **`crates/player-ffmpeg`**: skan pakietów i remux (`mux.rs`) obok dekodera; jedyne miejsce FFI FFmpeg (utwardzone: SHA-256 DLL, `DLL_LOAD_DIR`, whitelisty).
* **`crates/editor`** (`deny(unsafe_code)`; jedyny wyjątek `disk.rs`): spina skan, plan, remux i weryfikację (`open_for_edit`, `fast_save`), teksty po polsku (`describe`), niezależna weryfikacja odczytem (`verify`), narzędzie `mf-edittool` (CLI do scenariuszy).
* **`crates/library-app`**: `editor_ui` (panel edytora w CentralPanel: podgląd, oś czasu, lista zakresów, ścieżki, okno planu zapisu z postępem i anulowaniem), `video` (wątek odtwarzacza: `SetPlan` wykonuje `plan_step` na wątku odtwarzacza), `editor_script` (samotest w prawdziwym oknie).

Przepływy wątków: UI (egui) nigdy nie czeka na plik — skan idzie na wątku roboczym; zapis na wątku zapisu z jednomiejscową skrzynką postępu i `CancelToken`; odtwarzacz na własnym wątku z kanałem poleceń i jednomiejscową skrzynką klatek. Wybór backendu jawny (H.264 → Media Foundation; HEVC → FFmpeg tylko w trybie eksperymentalnym), brak cichego fallbacku.

Granice zaufania: oryginał tylko do odczytu; wynik powstaje wyłącznie jako nowy plik tymczasowy w folderze docelowym i jest publikowany bez nadpisania ([0027](adr/0027-output-file-safety.md)).

## 15. Stan implementacji zapisu dokładnego i niezawodności (Phase 04-B, Task 014; wykonane lokalnie, checkpoint do przeglądu)

Warstwy: `edit-core` (`exact` — czysty plan; `recovery` — rejestr zapisów; `savesafe` — protokół zapisu z rejestrem) → `editor` (`exact` — format, graf filtrów, uruchomienie kodera, `verify_exact` — odczyt zwrotny, `jobs` — tożsamość właściciela i sprzątanie) → `proc-job` (Job Object, uruchomienie wstrzymane, limity, anulowanie) → `library-app` (przełącznik szybki/dokładny, panel niedokończonych zapisów). Granica izolacji: **kodowanie w osobnym procesie** (przypięty `ffmpeg.exe`); skan, remux szybki i odtwarzacz FFmpeg w procesie okna (projekt izolacji: ADR 0031). Ładowanie bibliotek FFmpeg utwardzone (ADR 0034). Decyzje: D-075…D-079; ADR 0030–0034.

## Task 015 — eksport i proces pomocniczy mediów (Phase 05-A, lokalnie)

* **`export-core`** (czysty crate, `forbid(unsafe_code)`, zero zależności): żądanie eksportu → tabela możliwości z dowodem → geometria → budżet → kontroler rozmiaru → plan (estymacja ≠ gwarancja). Nie zna FFmpeg ani okna. [ADR 0035](adr/0035-export-model-and-size-control.md), [0036](adr/0036-capability-table-with-evidence.md).
* **`editor::export`** rozszerza potok zapisu dokładnego (nie powiela): `edit-core::plan_exact_save` → filtr (trim/concat + `scale`/`fps`) → proces kodujący w Job Object (`proc-job`) → plik tymczasowy → **pomiar zamkniętego pliku** (bajty, ładunek obrazu/dźwięku, narzut kontenera) → weryfikacja → publikacja bez nadpisywania → rejestr odzyskiwania. Pętla ≤ 3 prób zmienia wyłącznie bitrate obrazu.
* **`mf-mediahelper`** (proces pomocniczy, [ADR 0037](adr/0037-media-helper-process-for-scan-and-remux.md)): skan pliku źródłowego i szybki zapis (remux) poza procesem okna; protokół tekstowy (`editor::helperproto`), klient `editor::isolated`; Job Object kill-on-close, limity linii/czasu, anulowanie, ≤ 2 równolegle, brak cichego powrotu do ścieżki w procesie. Granice zaufania: pomocnik ma uprawnienia użytkownika (nie piaskownica); biblioteki FFmpeg ładowane z zapisywalnego folderu (FFI-R01, L-95).
* **UI:** `library-app/src/export_ui.rs` (panel eksportu w oknie edytora; podsumowanie, estymacja vs gwarancja, postęp, próba, anulowanie, wynik) — wątek roboczy, UI nie blokuje się.
* **Środowisko:** `scripts/resource-guard.ps1` (RES-01) chroni kosztowne operacje programistyczne; nie jest częścią aplikacji.

## Task 016 — eksport: możliwości, kolejka, helper (Phase 05-B, lokalnie)

* `Capabilities::builtin()` (dowód) → `resolve(&Environment)` (sonda `probe_environment`: obecność i uruchamianie kodera, wersja FFmpeg) — wspólne dla okna i `mf-edittool` (ADR 0041).
* `export_core::queue::ExportQueue` — czysty model (statusy, limit 16, jedno aktywne, anulowanie, zamknięcie aplikacji); wykonanie w oknie (`editor_ui`) przez `editor::export` (ADR 0044).
* `editor::helperguard` + `isolated::Isolation::new_verified` — helper uruchamiany tylko z zestawu artefaktów (ADR 0040); `proc-job` uruchamia z katalogiem roboczym helpera.
* Graf filtrów eksportu: `interleave → fps=N/D:eof_action=pass` (ścisłe CFR), audio: osobne / `amix`+`alimiter` / `anullsink` (ADR 0042, 0043).

## Task 025 — Game Discovery (silnik wykrywania gier; ADR 0057)

Crate `crates/game-discovery` (biblioteka `game_discovery`, CLI `mf-gamedisc`, narzędzie testowe `mf-fakewin`; **bez** przechwytywania, nagrywania i integracji z oknem — Phase 06). Warstwy, od najniższej: `model` (tożsamość procesu = PID + czas utworzenia, migawka) → `win` (jedyny moduł z `unsafe`: lista procesów, okien i okno pierwszoplanowe, wyłącznie odczyt i prawa `PROCESS_QUERY_LIMITED_INFORMATION`) → `paths`, `json`, `rules` (polityki, blacklista bezwzględna, plik reguł z zapisem atomowym) → `builtin` (zamknięte tabele: launchery, narzędzia pomocnicze, przeglądarki, nakładki, układy bibliotek sklepów, dowody Minecrafta) → `installed` (adaptery Steam i Epic nad wstrzykiwanym systemem plików; pozostałe launchery zgłaszane jako `Unsupported`) → `classify` (migawka + reguły + zainstalowane gry → kandydaci z dowodami, polityką i jawnymi notatkami) → `tracker` (sesje w czasie, ponowne użycie PID, histereza, przypięcie, wybór aktywnego źródła bez cichego fallbacku do pulpitu). Zależność zewnętrzna: wyłącznie `windows-sys 0.61.2` (już zablokowany); brak nowych pakietów. Koszt: jedna migawka co `interval` (domyślnie 1 s), pamięć ograniczona (≤ 8192 procesów, ≤ 4096 okien, ≤ 256 sesji, zdarzenia zwracane wywołującemu, nie kolejkowane).

## Task 026 — fundament silnika nagrywania (Phase 06-A; ADR 0058)

Crate `crates/recording-core` (biblioteka `recording_core`, narzędzie `mf-rec-synth`; `forbid(unsafe_code)`, jedyna zależność `proc-job`). **Nie przechwytuje** ekranu, mikrofonu ani dźwięku aplikacji: źródłami są generowane obraz (indeks klatki w płaskich blokach) i tony (kliknięcie na każdej pełnej sekundzie osi czasu). Potok: źródło (wątek) → `BoundedQueue` (jawna polityka przepełnienia, liczniki) → zapis w stałym tempie klatek (brakująca klatka = powtórzenie poprzedniego obrazu, liczone) → helper FFmpeg w Job Object (wideo, fragmentowany MP4 `*.part`) i surowe ścieżki PCM (audio, bez limitu liczby ścieżek) → przepisanie do zwykłego MP4 + manifest. `session` jest automatem stanów (źródło = PID + czas utworzenia + okno; utrata → okres łaski → bezpieczne zakończenie; inne okno nigdy nie jest przyjmowane); `segments` to księga z limitami i przypinaniem (model bufora Instant Replay, bez dotykania dysku); `recovery` planuje odzyskiwanie po awarii wyłącznie przez odczyt; `verify` niezależnie dekoduje gotowy plik i odczytuje wzorce źródła. Połączenie z prawdziwym przechwytywaniem (WGC), z Game Discovery (`Selection`) i z oknem biblioteki **nie istnieje** — kolejne kroki w [raporcie](phases/RECORDING_CORE_FOUNDATION.md).

## Task 027 — przechwytywanie jednego okna (Phase 06-B; ADR 0059)

`recording-core` dostał granicę `FrameFeed` (źródło obrazów z ograniczoną pulą buforów); `crates/capture-win` implementuje ją przez Windows Graphics Capture dla jednego okna z dowodem tożsamości (HWND, PID, czas utworzenia, znacznik, klasa, tytuł). Przechwytywanie jest oddzielone od kodowania i zapisu (kanał o pojemności 2 → kolejka `DropOldest` → pisarz o stałej liczbie klatek → helper kodera w Job Object); jeden proces roboczy na sesję; `recording-core` pozostaje bez `unsafe`. Szczegóły: [ADR 0059](adr/0059-window-capture-wgc.md), [raport](phases/WINDOW_CAPTURE_INTEGRATION.md).

## Task 029 — przechwytywanie dźwięku niezależnych procesów (Phase 06-C; ADR 0061)

- `recording-core::audio` (bez `unsafe`): cecha `AudioFeed` (źródło pakietów PCM z czasem `Instant`), `Placer` (oś czasu od `t0` obrazu, tolerancja 2 ms, liczone luki/nałożenia/rozgrzewka/po końcu/dopełnienie/przycięcie), `run_tracks` (jeden wątek dla wszystkich ścieżek, zapis z opóźnieniem 500 ms, ≤ 3 s pamięci na ścieżkę). `pipeline::run_live_with_audio` — źródła dźwięku startują przed koderem; ścieżki kończą się dokładnie na długości wideo; mux AAC na ścieżkę.
- `crates/audio-capture-win` (jedyne `unsafe` dla dźwięku): `identity` (PID + czas utworzenia, ścieżka, SHA-256 z listy dozwolonych, proces kontrolujący, konserwatywne drzewo), `loopback` (WASAPI process loopback wyłącznie INCLUDE, pętla zdarzeń, ograniczona kolejka, nadzorca tożsamości co 100 ms, przekazanie po późniejszej udanej kontroli), `analysis` (niezależna analiza pliku), narzędzia testowe `mf-audiogen`, `mf-audio-worker`, `mf-audio-drive`.
- Granice: brak mikrofonu, loopbacku urządzenia, trybu EXCLUDE i sterowania urządzeniami/głośnością (statyczna reguła źródeł w testach); brak UI wyboru źródła dźwięku.
