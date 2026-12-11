# ROADMAP — fazy, zależności, kryteria akceptacji

Źródło prawdy dla planu faz. Stan faktyczny: [PROJECT_STATE.md](PROJECT_STATE.md). Bramki: [QUALITY_GATES.md](QUALITY_GATES.md). Wymagania: [REQUIREMENTS.md](REQUIREMENTS.md).

**Reguły przekrojowe**
- Kolejna faza startuje **wyłącznie** na osobne zadanie zatwierdzone przez właściciela lub koordynatora. Ukończenie fazy nie uruchamia następnej.
- Pomiary wydajności i testy odporności są wykonywane **od Phase 01** (nie odkładane do Phase 08); Phase 08 je pogłębia (długotrwałe, stres, regresje).
- Faza kończy się raportem w `docs/phases/PHASE_XX_*.md`, aktualizacją `PROJECT_STATE.md`/`HANDOFF.md` i zaliczeniem bramek (PASS lub uzasadnione `BLOCKED`/`N/A` zaakceptowane przez koordynatora).
- Kolejność faz jest propozycją: wyniki PoC (Phase 01) mogą ją zmienić (np. Phase 06 przed 03).

| Faza | Nazwa | Zależy od | Status |
|---|---|---|---|
| 00 | Project Foundation | — | **ZAMKNIĘTA 2026-11-30 (zatwierdzona przez koordynatora)** — zob. [phases/PHASE_00_FOUNDATION.md](phases/PHASE_00_FOUNDATION.md#zamknięcie-phase-00) |
| 01 | Technical Proof of Concept | 00 + zgoda na instalację Rust (udzielona, D-010) | **W TOKU — P01-0 wykonane** (toolchain + measurement harness + quality gate v1; raport: [phases/PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md](phases/PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md), oczekuje na przegląd koordynatora); **P01-0R wykonane; P01-A, P01-AR i Task 005 wykonane (niezatwierdzone; [raport końcowy](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md)); P01-B…P01-Z NOT STARTED** |
| 02 | Media Core & Library | 01 | **W TOKU** — 02-A checkpoint rozwojowy opublikowany (D-053); 02-B (Task 010) opublikowana jako checkpoint rozwojowy; LIB-14R FAIL |
| 03 | Media Player | 02 (probe/media-core), 01-G | **WYKONANA jako checkpoint rozwojowy** (03-A, 03-A2, 03-B; Task 011–013; dopracowanie seeku w Task 020–022) — nie ukończony produkt |
| 04 | Clip Editor | 03 | **WYKONANA jako checkpoint rozwojowy** (04-A zapis szybki, 04-B zapis dokładny; Task 013–014; UX w Task 017–019) |
| 05 | Export Engine | 02, 04 | **WYKONANA jako checkpoint rozwojowy** (05-A silnik eksportu, 05-B domknięcie; Task 015–016) |
| 06 | Recording Engine | 01 (wyniki PoC), 02 | **W TOKU — 06-A (fundament `recording-core`, źródła syntetyczne; Task 026, opublikowany) i 06-B (przechwytywanie jednego okna testowego przez WGC, Task 027, opublikowany jako commit 25; stabilizacja 1080p60 na kontrolowanym źródle D3D, Task 028, zaakceptowana z udokumentowanymi ograniczeniami — D-187; niestabilność testów usunięta — D-191/D-192; publikowana jako commit 26 po ponownej próbie bramek — D-195) wykonane jako kandydaci rozwojowi; 06-C (dźwięk własnych procesów testowych, process loopback INCLUDE, Task 029) warunkowo zaakceptowany (D-203), publikowany jako commit 27; 06-D (zegar, korekcja dryfu na zegarach symulowanych, odporność źródeł, Task 030) zaakceptowany (D-215), publikowany jako commit 28; dźwięk gier, gry, Instant Replay, UI, integracje: NOT STARTED** |
| 07 | Instant Replay | 06 | NOT STARTED |
| 08 | Performance & Reliability | 02–07 | NOT STARTED |
| 09 | Release & Integrations | 08 | NOT STARTED |

*Stan bieżący (2026-12-07):* kolumna „Status” dla faz 01–02 zawiera wpisy historyczne z czasu ich realizacji. Poza numeracją faz rozwijano bibliotekę i edytor (Task 017–024: UX, praktyczna walidacja, smart rendering jako eksperyment, **organizacja biblioteki — tagi, notatki, kolekcje ręczne i inteligentne, grupowanie, operacje zbiorcze; Task 023, [raport](phases/ADVANCED_LIBRARY_ORGANIZATION.md)**). **Game Discovery — silnik wykrywania gier (klasyfikacja z dowodów, tożsamość procesu, reguły i blacklista, tracker sesji i wybór źródła; Task 025, [raport](phases/GAME_DISCOVERY.md), ADR 0057) opublikowany jako samodzielny crate z CLI (commit 23), bez integracji z UI i bez nagrywania; rzeczywisty test gry ([instrukcja](MANUAL_GAME_DETECTION_TEST.md)) jest warunkiem wejściowym przed integracją z nagrywaniem (D-149).** Nagrywanie (06; konsument wyboru źródła z Game Discovery), Instant Replay (07), integracja wykrywania z oknem biblioteki/zasobnikiem/autostartem i instalator pozostają niezaczęte i wymagają osobnych zadań.

---

## Phase 00 — Project Foundation

- **Zakres:** inicjalizacja repo; dokumentacja trwała; audyt środowiska; analiza technologii; wstępna architektura; strategia testów i wydajności; bramki; analiza Rust Anything.
- **Zależności:** brak.
- **Produkty:** struktura dokumentów (`docs/`), `CLAUDE.md`, `AGENTS.md`, `.gitignore`, `scripts/check-docs.ps1`, `ENVIRONMENT.md`, `RESEARCH.md`, ADR 0001–0003, raport fazy.
- **Kryteria akceptacji:** wszystkie pliki z listy istnieją i mają treść merytoryczną; `check-docs.ps1` = PASS; logo nienaruszone (hash); brak kodu produkcyjnego; brak commitów/pushy; propozycja Phase 01 z mierzalnymi kryteriami.
- **Ryzyka:** błędne wnioski z wtórnych źródeł (łagodzone: etykiety i PoC).
- **Start:** zadanie od właściciela. **Koniec:** raport i handoff; zatrzymanie.

## Phase 01 — Technical Proof of Concept

- **Zakres:** PoC rozstrzygające niewiadome (szczegółowa propozycja: [phases/PHASE_00_FOUNDATION.md §Propozycja Phase 01](phases/PHASE_00_FOUNDATION.md#propozycja-phase-01)): przechwytywanie obrazu; audio per proces; mikrofon; synchronizacja A/V; zapis wielościeżkowy; enkodery HW; wstępne pomiary; test jednoczesnego odtwarzania ścieżek; walidacja UI/renderowania wideo; ocena izolacji procesowej i licencji.
- **Zależności:** zgoda właściciela na instalację toolchaina Rust (`rustup`, MSVC) i na uruchamianie przechwytywania ekranu/audio w kontrolowanych testach; zamknięcie/odnotowanie GG podczas pomiarów.
- **Produkty:** kod PoC w `poc/` (jednorazowy, oznaczony — **nie** produkcyjny), skrypty pomiarowe, raport z wynikami **rzeczywistymi** w `PERFORMANCE.md`, ADR dla każdego rozstrzygnięcia, zaktualizowane `RESEARCH.md`/`ARCHITECTURE.md`.
- **Kryteria akceptacji:** każde PoC ma zdefiniowane mierzalne kryteria PASS/FAIL (w propozycji); wyniki zapisane z datą/sprzętem/poleceniem; niewiadome R-xx oznaczone jako rozstrzygnięte lub nadal otwarte z uzasadnieniem.
- **Ryzyka:** R-01…R-08 (zob. [KNOWN_ISSUES.md](KNOWN_ISSUES.md#rejestr-ryzyk-i-niewiadomych)).
- **Start:** zadanie zatwierdzone + toolchain. **Koniec:** raport, ADR, decyzje architektoniczne gotowe do zatwierdzenia przez koordynatora.
- **P01-AR (Task 004) ✔ wykonane, niezatwierdzone:** [raport](phases/PHASE_01_P01_AR_CAPTURE_RELIABILITY.md) — fundament przechwytywania (scheduler, tożsamość źródła, ograniczona pamięć); FAIL zachowane: A04R, A07R `same-item`, A11R; AR-03 (uchwyty przy zmianie źródła) otwarte. Rekomendowane dalej: decyzje koordynatora (izolacja procesowa, kryteria A04R), potem P01-D.
- **Task 005 (2026-12-01) ✔ wykonane, niezatwierdzone, bez commita:** [raport końcowy](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md) — izolacja procesowa capture (Supervisor + Worker, [ADR 0008](adr/0008-capture-process-isolation.md), D-022 zatwierdzona jako kierunek PoC), nowe kryteria A04R2/A07R2/A11R2, manifest pomiarowy (Q-18), rewalidacja H01–H10 i capture na zamrożonym buildzie. **PASS:** A03F, A15F, A06F, A07R2-A/B, A08F, A09F, A11R2, A12, A13F, A14F, H01–H05; **FAIL (zachowane):** A04R2 (1 pominięty slot), H10@1000 ms ×3 (koszt odczytu wątków zależny od systemu); **NOT RUN:** A10F. AR-03 spełnione jako ograniczenie zasobów w zatwierdzonym modelu procesowym (ryzyko pierwotnej przyczyny L-18 otwarte). Domknięte w Task 006 część A: **A04R3 PASS, H10R PASS** (D-031), lokalny commit fundamentu; A10F przeniesione do P01-D.
- **Task 006 (2026-12-01):** część A ✔ (capture domknięte i zacommitowane, A04R3/H10R PASS). **Część B — P01-D ✔ wykonane, niezatwierdzone, niezacommitowane:** [raport](phases/PHASE_01_P01_D_HARDWARE_ENCODING.md), [ADR 0009](adr/0009-hardware-encoding-path.md) (Proposed): dwie działające sprzętowe ścieżki H.264 (NVENC, AMD VCN) zintegrowane z workerem, V4 potwierdzone, test 10 min PASS; **FAIL:** D04 AMD→AMD, formalnie D07–D10 (usterka skryptu, dane poprawne). Nie zmierzono: czas GPU konwersji, HEVC przez worker, VMAF, B-klatki. P01-B/C/E–F NIE rozpoczęte.
- **Task 008 (2026-12-01):** **P01-G domknięcie ograniczone** (G09R PASS, tożsamość ścieżek/FPS/offsety, HEVC spike przez FFmpeg LGPL jako narzędzie, L-38 warunkowo — **bez commita**, [raport §17](phases/PHASE_01_P01_G_PLAYBACK.md#17-domknięcie-p01-g--task-008-część-a-2026-12-01)) i **P01-H wykonane, niezatwierdzone** ([raport](phases/PHASE_01_P01_H_UI_PERFORMANCE.md), [ADR 0012](adr/0012-ui-framework-egui.md): egui/eframe 0.37.0 + wgpu jako kandydat; biblioteka 100–50 000 płynna, wideo 1080p60 w oknie z kopią GPU→CPU→GPU). **Następny krok wg priorytetu właściciela:** produkcyjna biblioteka/odtwarzacz (osobne zadanie) po decyzjach: akceptacja P01-G i HEVC, zero-copy, rozdzielenie procesów.
- **Task 007 część C (2026-12-01):** **P01-G ✔ wykonane, niezatwierdzone, kod niezacommitowany:** [raport](phases/PHASE_01_P01_G_PLAYBACK.md), [ADR 0010](adr/0010-playback-backend-poc.md) (Proposed): Media Foundation Source Reader; G01–G12 PASS; sprzętowe dekodowanie H.264 1080p60 (V4 na obu GPU), seek dokładny p95 114 ms, mikser 1–8 ścieżek; **HEVC nieobsługiwane na tej maszynie (decyzja otwarta)**; bez okna i bez urządzenia audio (poza zakresem PoC). **Następny w kolejce: P01-H** (UI/biblioteka) — tylko na osobne zadanie.
- **Kolejność Phase 01 po Task 007 (potwierdzona przez właściciela 2026-12-01, [D-036](DECISIONS.md)):** P01-D (domknięcie ograniczone) → **P01-G** (odtwarzanie i mikser) → **P01-H** (UI i wirtualna biblioteka) → dopiero potem P01-B, P01-C, P01-E, P01-F → P01-Z. Powód: priorytet produktowy właściciela to biblioteka, szybki odtwarzacz, edytor i eksport; nagrywanie jest opcjonalnym modułem ([REQ-MOD-01…04](REQUIREMENTS.md#k-moduł-nagrywania-opcjonalny-mod)). **Żaden etap nie jest usunięty.** Wymagania produktowe: [FEATURE_BACKLOG.md](FEATURE_BACKLOG.md).
- **Stan (2026-11-30, przed P01-AR):** P01-0 ✔ (toolchain, harness, Quality Gate v1) · **P01-0R ✔** (hardening harnessu: [raport](phases/PHASE_01_P01_0R_HARNESS_HARDENING.md)) · **P01-A ✔ wykonane** (capture obrazu na własnym oknie testowym i jednym monitorze: [raport](phases/PHASE_01_P01_A_VIDEO_CAPTURE.md); A03 PASS, A04/A06/A07 FAIL zachowane; niezacommitowane) · P01-B…P01-Z NIE rozpoczęte. Phase 01 nie jest ukończona.

## Phase 02 — Media Core & Library

- **Zakres:** `media-core` (probe, typy, błędy, budżety), indeksowanie folderów, watcher + skan uzgadniający, metadane, miniaturki z limitami cache, SQLite, wirtualizowana lista, duże biblioteki.
- **Zależności:** Phase 01 (wybór FFmpeg-bridge/izolacji, UI).
- **Produkty:** crate'y `media-core`, `library`; migracje DB; testy na korpusie plików (w tym uszkodzonych); pomiary biblioteki 10k/100k pozycji (syntetycznych).
- **Akceptacja:** REQ-LIB-01…09; indeksowanie 100 000 plików bez blokowania UI i bez nieograniczonego wzrostu RAM (próg w [PERFORMANCE.md](PERFORMANCE.md)); brak kopiowania plików; gate quality = PASS dla wszystkich kontroli właściwych.
- **Ryzyka:** R-09 (metadane/uszkodzone pliki), R-10 (cache), niespójność watcher/rzeczywistość.

- **Stan (2026-12-02): Phase 02-A wykonana i opublikowana jako checkpoint rozwojowy (D-053), nie zamknięta** — zakres: media-core, SQLite, skaner (ręczny rescan), sonda, miniatury, UI biblioteki (lista/siatka, sortowanie, filtry), odtwarzanie H.264 bez dźwięku. Phase 02-A (Task 009): **LIB-01…11, 13, 15 PASS; LIB-12 FAIL** (przyrost pamięci prywatnej +29,4 MiB w 8 cyklach otwierania, próg 20 MiB; uchwyty stałe); **LIB-14 FAIL** (cold: 114,3 % > 110 %, niestabilne 120,8/106,7/114,3 %); N/A: zimny dysk; NOT RUN: ocena wizualna UI i czas do widocznych miniatur. **Nie zrealizowano:** watcher systemu plików, natywny wybór folderu, tagi, wielokrotny wybór, „Pokaż w Eksploratorze”, pomiary 100 000 pozycji (zmierzono 50 000 rekordów syntetycznych i 1000 plików), proces tła. Raport: [PHASE_02_A_MEDIA_CORE_LIBRARY.md](phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md); ADR 0013–0016.

- **Stan (2026-12-02, Task 010): Phase 02-B zaakceptowana jako checkpoint rozwojowy i opublikowana (Task 011 część A)** — [raport](phases/PHASE_02_B_LIBRARY_RELIABILITY.md). **LIB-12R, 16–27 PASS (LIB-18 proces pomocniczy N/A, ocena wizualna LIB-24 NOT RUN); LIB-14R FAIL** (maksimum procesu okna 958,6 / 903,0 MiB wobec < 800; sam renderer ≈ 452 MiB). Historyczne FAIL LIB-12 i LIB-14 z Task 009 bez zmian. Rozwiązane z Phase 02-A: dane użytkownika po usunięciu folderu, lokalizacja danych, natywny wybór folderu, cache 256 MiB. **Otwarte przed zamknięciem Phase 02:** koszt renderera ≈ 452 MiB (L-56), uchwyty (L-57), przegląd wzrokowy UI (L-58), watcher systemu plików, tagi, „Pokaż w Eksploratorze”, klucz miniatury po tożsamości (L-59). Następna faza wymaga osobnego zadania.

## Phase 03 — Media Player

**Status (Task 011, 2026-12-02):** Phase 03-A wykonana jako checkpoint rozwojowy (opublikowana w Task 012 część A): odtwarzacz H.264 z wieloma ścieżkami audio w oknie biblioteki; PLY-13 (rzeczywiste klipy) i LIB-14R2 FAIL — zob. [raport Phase 03-A](phases/PHASE_03_A_MEDIA_PLAYER_AUDIO.md). Phase 03-B (HEVC / drugi backend, ADR 0022) — propozycja, wymaga zgody. Edytor (Phase 04) nie rozpoczęty.

- **Zakres:** odtwarzanie, HW decode z jawnym fallbackiem, seek/frame-step/prędkość, VFR, wielościeżkowe miksowanie audio (gain/mute/solo), kontrola zasobów, odporność na uszkodzone pliki.
- **Zależności:** Phase 02; rozstrzygnięcie Q-ARCH-05.
- **Akceptacja:** REQ-PLY-01…06; test 1000× otwórz/zamknij bez trendu wzrostu zasobów; seek p95 poniżej budżetu (po pomiarze); brak crashu na korpusie uszkodzonych plików.
- **Ryzyka:** R-05 (zero-copy), A/V sync przy VFR.

**Aktualizacja Task 012 (2026-12-02, lokalnie):** 03-A2 (dokładność seeku, diagnoza dźwięku GG) i 03-B (backend FFmpeg: HEVC, D3D11VA) wykonane **lokalnie jako checkpoint do przeglądu**: PLY-03R, HEVC-01…05, EDIT-PRE-01, PLY-13R-A PASS; PLY-13R-V i LIB-14R2 FAIL (zachowane). Backend nie jest podłączony do okna biblioteki; dystrybucja FFmpeg nierozstrzygnięta. Phase 04 wymaga osobnego zadania.


## Phase 04 — Clip Editor

**Status (Task 014, 2026-12-03, lokalnie, do przeglądu koordynatora): Phase 04-B** — zapis dokładny do klatki (H.264 + AAC, NVENC/Media Foundation, proces pomocniczy), rejestr i odzyskiwanie niedokończonych zapisów, utwardzenie FFI, lokalna kontrola publikacji, stabilizacja Q-10; [raport](phases/PHASE_04_B_ACCURATE_SAVE_RELIABILITY.md). **Nie oznacza ukończenia Phase 04:** ocena ręczna interakcji (L-84), izolacja skanu/remuxu/odtwarzacza (ADR 0031), inteligentne renderowanie (ADR 0033, plan), trwałość listy zakresów, miniatury osi czasu i przebiegi falowe pozostają. Nagrywanie (Phase 05) wymaga osobnego zadania.

**Status (Task 013, 2026-12-03, lokalnie, do przeglądu koordynatora):** Phase 04-A wykonana jako **checkpoint rozwojowy**: edytor wielu zakresów z podglądem połączonym, ustawieniami ścieżek audio i **zapisem szybkim** (kopiowanie pakietów, bez cichej zmiany granic), protokół bezpiecznego zapisu, FFmpeg jako jawny tryb eksperymentalny w oknie (HEVC), model czasu wymiernego (rozstrzyga L-71) — [raport](phases/PHASE_04_A_MULTI_RANGE_EDITOR.md). **Niezrealizowane:** zapis dokładny (BLOCKED → Phase 04-B), miniatury osi czasu (NOT RUN), trwałość listy zakresów, automatyczna interakcja myszą (NOT RUN, L-84). Phase 04-B (zapis dokładny, odzyskiwanie niedokończonych zapisów, parser kontenera w `media-core`) wymaga osobnego zadania.

- **Zakres:** oś czasu, przycinanie, wycinanie ze środka, undo/redo, wizualizacja audio (waveform), niedestrukcyjna edycja (EDL), zapis/odzyskiwanie projektów.
- **Zależności:** Phase 03.
- **Akceptacja:** REQ-EDT-01…07; test „kill procesu → odzyskanie sesji”; źródło nigdy zmodyfikowane (test hash przed/po).
- **Ryzyka:** wydajność timeline/waveform dla długich nagrań (cache waveform z limitem).

## Phase 05 — Export Engine

**Opublikowany checkpoint `0b20bed` (Task 017-T B/C + 017-U + 017-V; commit 15, 2026-12-06, `feat(ux): add timeline previews, edit recovery and reliable library watching`; akceptacja koordynatora: etap rozwojowy, nie gotowość produkcyjna):** do poniższego dochodzi stabilizacja watchera (L-129 zawężone, nie zamknięte; ADR 0051), `test-gates` 87/87 na bieżącym drzewie i regresje na `task017v-g3` (EDT-PROJECT-01 8/8, UX-FINAL-01 17/17, C9 3/3); otwarte: L-102, L-118, L-129, L-130 (UX-RES-01 nadal FAIL). Nie jest to ukończony produkt; brak testów na prawdziwych nagraniach i pełnej obsługi HEVC/VFR/HDR/godzinnych źródeł.
**Task 017-T B/C, 017-U (OPUBLIKOWANE w `0b20bed`):** miniatury i przebiegi fali osi czasu, autosave opisu edycji z odzyskiwaniem po awarii (REQ-EDT-06), watcher folderów biblioteki (REQ-LIB-02), UX-FINAL-01 17/17 PASS w prawdziwym oknie na materiale syntetycznym; UX-RES-01 nadal FAIL; granice L-128…L-130.

**Status Phase 05-B (Task 016, 2026-12-05; opublikowana jako część `e90a2f9`, do przeglądu koordynatora):** tabela możliwości rozstrzygana w czasie działania i zweryfikowana dla MP4/MKV × H.264/HEVC + AAC (NVENC), tryby audio (osobne/miks/brak), presety, kolejka, L-92 naprawione dla CFR, zestawy artefaktów helpera, rejestr budżetu. Niezweryfikowane: AV1/WebM/Opus, `hevc_mf`, Main10/HDR, VFR. Raport: `docs/phases/PHASE_05_B_EXPORT_COMPLETION.md`.

> **Smart rendering (Task 020–022):** wykonalność, bezpieczny dowód punktów dostępu, walidator v2.1 i kontrakt publikacji CLI zrealizowane jako **eksperyment**; ocena końcowa (Task 022): rekomendacja **B** — poprawny, ale całość 1,5–1,9× zapisu dokładnego (cel ≤ 1,25×); brak funkcji użytkowej ani opcji w UI. Dalszy rozwój (tańsza walidacja w Rust) tylko na osobne zadanie. Game Discovery, nagrywanie i Instant Replay — nierozpoczęte.

> **Library & Editor UX — Practical Desktop Workflow:** pierwsze wykonanie opublikowane w `e90a2f9`/`0b20bed`, dopracowane w Task 019 (motyw, poprawki edytora) i Task 020 (układ biblioteki i edytora, okno „O MomentForge”, seek podglądowy; **lokalnie, czeka na publikację**). Widoki biblioteki z REQ-LIB-24…27 częściowo wdrożone; Game Discovery, nagrywanie i Instant Replay pozostają w fazach 06–07 i wymagają osobnych zadań. **Smart rendering:** PoC laboratoryjny wykonany w Task 020 (wykonalny dla źródeł z zamkniętym GOP; weryfikator ma luki — [raport](phases/SEEK_SMART_UX.md), D-120); dalszy rozwój wyłącznie jako eksperymentalny moduł, osobne zadanie.

**Status po Task 016–017-T A (OPUBLIKOWANE w `e90a2f9`, commit 14, `feat(export): close export engine, add output integrity validation and library views`):** domknięcie eksportu (formaty, tryby audio, kolejka), widoki folderów i edytor w oknie (Task 016–017), naprawa liczby obrazów (L-105), integralność wyników (przepisanie MP4, walidacja przez dekodowanie, L-108/L-109/L-113/L-114), bezpieczna nawigacja i „Otwórz wynik” (L-111). (Miniatury i fale osi czasu: Task 017-T B/C, autosave/odzyskiwanie i watcher: Task 017-U — opublikowane w `0b20bed`, patrz niżej. **Task 018** — praktyczna walidacja na prawdziwych nagraniach i oficjalna ikona ([raport](phases/PRACTICAL_MEDIA_VALIDATION.md)) oraz **Task 019** — dopracowanie edytora, motyw, efektywność mediów, delegowana publikacja ([raport](phases/PRACTICAL_REFINEMENT.md)) — publikowane razem jako commit 16.) Poza zakresem do osobnych zadań: rozpoznawanie gier, nagrywanie, Instant Replay, pełna obsługa VFR/HEVC jako źródła eksportu (kryteria: KNOWN_ISSUES L-115).

**Status (Task 015, 2026-12-05, wspólny checkpoint rozwojowy Task 013 + 014 + 015, OPUBLIKOWANY w `a1f76a6` 2026-12-06): Phase 05-A** — silnik eksportu (`export-core`, `editor::export`, `mf-edittool export`, panel w oknie) z trzema trybami jakości, **twardym limitem rozmiaru** (pomiar zamkniętego pliku, ≤ 3 próby, brak publikacji ponad limit; H.264 + AAC w MP4 na NVENC, dowód sprzętu licznikiem GPU), izolacja skanu i szybkiego zapisu w procesie pomocniczym (FFI-ISO-01), strażnik zasobów RES-01. Pomiary generacji `task015-g3` na materiale syntetycznym: EXP-01…14 PASS; limity poniżej dolnej granicy kodera nie dają pliku (L-93). **Niezrealizowane:** HEVC/MKV (NotVerified), kolejka eksportów, presety (poza „własnym limitem”), ręczna ocena panelu, Phase 05-B (smart rendering), publikacja. Raport: [PHASE_05_A](phases/PHASE_05_A_EXPORT_ENGINE.md). **Wykrywanie gier, wybór źródeł, profile, widoki biblioteki i autostart: wyłącznie plan** ([ADR 0039](adr/0039-game-discovery-and-source-selection-plan.md), REQUIREMENTS §U) — przypisane do faz nagrywania (Phase 06+) po osobnym zadaniu.


- **Zakres:** stream copy, przekodowanie, HW encode, ścieżki osobno/miks, limit rozmiaru (wieloprzebiegowo, ograniczone próby), kolejka, anulowanie, walidacja wyniku.
- **Zależności:** Phase 02, 04.
- **Akceptacja:** REQ-EXP-01…08; macierz limit rozmiaru {10,25,50,100 MB, własny} × {proste, dynamiczne wideo}: **100% wyników SUCCESS ma rozmiar ≤ limitu**, a niemożliwe przypadki dają `FAILED_SIZE_LIMIT` z propozycją; brak nieskończonej pętli (test z limitem prób).
- **Ryzyka:** R-06 (różnice enkoderów HW w kontroli bitrate), licencje kodeków (R-11).

## Phase 06 — Recording Engine

> **Stan (Task 026, 2026-12-08):** krok 06-A „fundament” wykonany: `crates/recording-core` (automat sesji, kolejka, stała liczba klatek, fragmentowany zapis odporny na awarię, ścieżki audio bez limitu, księga segmentów, recovery, polityki miejsca i rozmiaru) zweryfikowany na źródłach syntetycznych — [raport](phases/RECORDING_CORE_FOUNDATION.md), [ADR 0058](adr/0058-recording-core-foundation.md). **Nie istnieje:** rzeczywiste przechwytywanie (WGC), przechwytywanie audio, integracja z Game Discovery/UI, Instant Replay. Weryfikacja końcowa 2026-12-09 (D-154, D-155): obsługa błędu zapisu/braku miejsca (symulowana), granice odzyskiwania po awarii (L-201), pomiar końcowej generacji `rec-g3`. Plan kolejnych kroków: raport §11 i **propozycja** [Phase 06-B](phases/PHASE_06B_PROPOSAL.md) (pierwsze przechwycenie własnego okna testowego przez ten sam Recording Core; **niezatwierdzona, nierozpoczęta**).

- **Zakres:** pełny silnik nagrywania (obraz+audio wielościeżkowe), konfiguracja źródeł, profile gier/aplikacji, kontrola rozmiaru + estymator, odporność na zmiany/utratę źródeł, wykrywanie gier.
- **Zależności:** Phase 01 (PoC), 02.
- **Akceptacja:** REQ-CAP-*, REQ-AUD-*, REQ-SIZE-*; scenariusze: odłączenie mikrofonu, restart Discorda/gry, zmiana urządzenia, zmiana rozdzielczości — bez restartu aplikacji; brak podwójnego nagrywania.
- **Ryzyka:** R-01, R-02, R-03, R-04, R-07.

## Phase 07 — Instant Replay

- **Zakres:** bufor kołowy zakodowanych segmentów, globalne skróty, pinning segmentów, odzyskiwanie po awarii, zachowanie przy pełnym dysku, wykrywanie gier.
- **Zależności:** Phase 06.
- **Akceptacja:** REQ-REP-01…06; 8-godzinny test bez trendu wzrostu pamięci (metodologia: [PERFORMANCE.md §5](PERFORMANCE.md#5-metodologia-wykrywania-wycieków)); 100× zapis klipu pod rząd; zapełnienie dysku → przewidywalne zachowanie.

## Phase 08 — Performance & Reliability

- **Zakres:** testy długotrwałe, stres, symulacje awarii, profilowanie pamięci/GPU, optymalizacja, regresje; wszystkie scenariusze z [PERFORMANCE.md](PERFORMANCE.md#6-scenariusze).
- **Zależności:** Phase 02–07.
- **Akceptacja:** budżety zatwierdzone na podstawie pomiarów lub świadomie zmienione (ADR); brak otwartych błędów krytycznych w [KNOWN_ISSUES.md](KNOWN_ISSUES.md).

## Phase 09 — Release & Integrations

- **Zakres:** dystrybucja Windows, instalator, wersjonowanie, kontrolowane aktualizacje, **powrót do poprzedniej stabilnej wersji**, opcjonalne integracje z portalami (Discord, YouTube) — wyłącznie opt-in.
- **Zależności:** Phase 08; decyzja licencyjna aplikacji (ADR 0003).
- **Akceptacja:** instalacja/aktualizacja/rollback przetestowane na czystym Windows; audyt licencji pakietu; brak telemetrii w buildzie (test sieciowy: brak połączeń bez opt-in).

> **Stan (Task 028, 2026-12-09):** krok 06-B nadal otwarty — poprawka wyboru slotów usuwa przyczynę L-205 dla źródła D3D w krótkich przebiegach, ale bieg 300 s i postoje zapisu do kodera (L-214, L-215) blokują akceptację 1080p60 ([raport](phases/CAPTURE_PERFORMANCE_1080P60.md)); kolejne kroki (przechwytywanie dźwięku, gry, Instant Replay) wyłącznie na osobne polecenie.

> **Stan (Task 028 runda 2, 2026-12-09):** krok 06-B nadal otwarty — przebiegi 1080p60 D3D (3 × 30 s i 300 s), 720p30/1080p30, 720p60 D3D, start/stop, bezpieczeństwo źródła i kontrolowane przeciwciśnienie kodera spełniają zarejestrowane kryteria (`cap-g4`, 228 PASS), ale **para regresyjna 720p60 na źródle GDI nie przeszła (3 × FAIL, L-221)**; akceptacja zablokowana do decyzji koordynatora ([raport](phases/CAPTURE_STABILIZATION_R2.md)). L-220 do naprawy przed nagrywaniem treści rzeczywistej. Kolejne kroki wyłącznie na osobne polecenie.

> **Stan (Task 028 — Deterministic Test Hardening, 2026-12-10, D-191…D-193):** L-225/L-226 rozwiązane zmianami wyłącznie testowymi (kod produkcyjny bez zmian, `cap-g6` ważne); pierwsza próba bramek końcowych: `test-gates` P0 FAIL w 2 testach `library-app` spoza zakresu zmian (L-228, D-194); po decyzji D-195 krok 06-B publikowany jako commit 26 po zaliczeniu ponownych bramek ([raport rundy 4 §12](phases/CAPTURE_FINAL_FIXES_R4.md)). Pozostałe ustalenia poniżej bez zmian.

> **Stan (Task 031, 2026-12-11, warunkowo zaakceptowany przez koordynatora — D-228…D-231; commit 29):** D-225 rozliczone ograniczonym odstępstwem D-229 (45 dB wyłącznie dla artefaktów własnego sygnału przy lukach AAC 128k; próg izolacji źródeł 60 dB); jakość audio na zdarzeniach umieszczenia (L-240: wygładzanie rampami 10 ms, wyłącznie własne próbki ścieżki; `aud-g5` 56 PASS / 1 FAIL zachowany — artefakt kodeka przy lukach, L-242), przewidywalność `test-gates` (L-241), projekt modelu zaufania do źródeł audio ([ADR 0063](adr/0063-audio-source-trust-and-consent-model.md), proponowany; L-234 otwarte — warunek przed rzeczywistymi aplikacjami), procedury pracy DIAGNOSE/RETRO. Bez nowych źródeł przechwytywania. [Raport](phases/AUDIO_QUALITY_SOURCE_TRUST.md).

> **Stan (Task 030, 2026-12-10, zaakceptowany przez koordynatora z udokumentowanymi ograniczeniami — D-215; commit 28):** krok **06-D** wykonany — obserwowalność zegara (wynik negatywny `IAudioClock` dla process loopback, L-230), ograniczona korekcja dryfu sprawdzona na zegarach symulowanych, odporność na awarie źródła (symulacja), L-237/L-238 rozwiązane; `aud-g4`: 48 PASS / 1 FAIL (kontrola bez korekcji, L-240); [raport](phases/AUDIO_CLOCK_RESILIENCE.md), [ADR 0062](adr/0062-audio-drift-correction-and-source-resilience.md) (przyjęty w ograniczonym zakresie); L-240 odroczone do Task 031 (D-216). Mikrofon, gry i aplikacje prywatne — nieautoryzowane.

> **Stan (Task 029, 2026-12-10, warunkowo zaakceptowany przez koordynatora — D-203; commit 27):** krok **06-C** wykonany — przechwytywanie dźwięku własnych procesów testowych przez WASAPI process loopback (tryb drzewa INCLUDE), osobne ścieżki, wspólna oś czasu z obrazem, dowód z pliku (`aud-g3`: 23 + 4 PASS); [raport](phases/PROCESS_AUDIO_CAPTURE.md), [ADR 0061](adr/0061-process-loopback-audio-capture.md). Rekomendowany następny etap: [propozycja Task 030 / Phase 06-D](phases/PHASE_06D_AUDIO_PROPOSAL.md) — obserwowalny zegar i odporność urządzenia (mikrofon wyłącznie po osobnej autoryzacji). Dalej wyłącznie na osobne polecenia: polityka bezpieczeństwa źródeł dowolnych aplikacji (L-234), UI wyboru źródła dźwięku, D-149 (rzeczywisty test gry), długi przebieg dryfu (≥ 30 min), 4/8 źródeł, Instant Replay.

> **Stan (Task 028 — decyzja koordynatora, 2026-12-10, D-187…D-189):** krok 06-B zaakceptowany przez koordynatora dla bieżącego checkpointu z udokumentowanymi ograniczeniami; publikacja jako commit 26 wstrzymana — końcowy Strict 2 × FAIL w Q-07 (testy zależne od czasu, L-226, D-190): 1080p60 zweryfikowane **wyłącznie na kontrolowanym źródle D3D** (`cap-g6`: 3 × 30 s 0,056 / 0 / 0 %, 300 s 0 %); wynik `cap-g6` 314 PASS / 1 FAIL zachowany, jawne odstępstwo dla pary GDI 720p60 nr 6 (L-221), ograniczony zakres gwarancji GDI (od chwili dostarczenia obrazu). Bez testów gier, bez rzeczywistego audio, bez pomiaru szkło → plik ([raport rundy 4 §10](phases/CAPTURE_FINAL_FIXES_R4.md)). **Następny krok: 06-C — niezależne, wielościeżkowe przechwytywanie dźwięku kontrolowanych procesów testowych (Task 029), wyłącznie na osobne polecenie; [propozycja](phases/PHASE_06C_AUDIO_PROPOSAL.md).** D-149 nadal warunkiem integracji wykrywania gier z nagrywaniem.

> **Stan (Task 028 runda 4, 2026-12-09):** krok 06-B nadal otwarty — L-225, L-222 i L-223 rozliczone, `cap-g6`: 314 PASS / 1 FAIL (para regresyjna GDI 720p60 nr 6, L-221); akceptacja i publikacja wstrzymane do decyzji koordynatora ([raport](phases/CAPTURE_FINAL_FIXES_R4.md)). Kolejne kroki wyłącznie na osobne polecenie.

> **Stan (Task 028 runda 3, 2026-12-09):** krok 06-B nadal otwarty do oceny koordynatora — `cap-g5`: 315 PASS / 0 FAIL, L-220 naprawione (dokładne porównanie dostaw), otwarte L-223 (obraz z rozgrzewki), L-224, L-221 ([raport](phases/CAPTURE_FINAL_VERIFICATION.md)); kolejne kroki (przechwytywanie dźwięku, gry, Instant Replay) wyłącznie na osobne polecenie.

> **Stan (Task 027, 2026-12-09):** krok 06-B wykonany lokalnie: `crates/capture-win` + granica `FrameFeed`; nagranie okna własnego procesu testowego zweryfikowane (raport [WINDOW_CAPTURE_INTEGRATION](phases/WINDOW_CAPTURE_INTEGRATION.md)). Task 028 (wyłącznie na osobne polecenie): Capture Performance & 1080p60 Stabilization — najpierw ustalenie przyczyny L-205, potem stabilizacja i pomiar opóźnień etapów (zakres: [raport §11](phases/WINDOW_CAPTURE_INTEGRATION.md)); D-149 (rzeczywisty test gry) pozostaje warunkiem integracji wykrywania gier z nagrywaniem; **bez** audio i UI.