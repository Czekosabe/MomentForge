# PROJECT_STATE — aktualny, faktyczny stan projektu

**Jedyne nadrzędne źródło bieżącego statusu.** Inne dokumenty odsyłają tutaj zamiast powielać stan. Aktualizować na końcu każdego zadania (zastępując nieaktualne zdania, nie dopisując historii); historia stanu jest w [archiwum](archive/2026-12-11/PROJECT_STATE-to-2026-12-11.md) (dosłownie, do 2026-12-11) i w raportach faz. Nie traktować jako dowodu bez weryfikacji (protokół: [CLAUDE.md](../CLAUDE.md)). Punkt wznowienia: [HANDOFF.md](HANDOFF.md).

**Ostatnia aktualizacja:** 2026-12-11 — **Task 033** (Phase 06-F, wspólny model źródła przechwytywania; ADR 0065) wykonany lokalnie, do oceny koordynatora; przed nim akceptacja checkpointu Documentation Consolidation i zmiana kolejności ROADMAP (D-238).

| Pole | Wartość |
|---|---|
| Ostatnie zakończone zadanie | **Task 033** (Phase 06-F: wspólny model źródła — wybór, zgoda, start, utrata, odmowy; backend okna testowego; generacja `src-g2` 130 PASS / 0 FAIL) — wykonany lokalnie, **bez commita**, do oceny koordynatora ([raport](phases/COMMON_SOURCE_MODEL.md)). Poprzednio: checkpoint Documentation Consolidation — zaakceptowany i opublikowany jako commit 30 `cb77846` (D-238) |
| Bieżąca praca | Task 033 zakończony lokalnie — czeka na ocenę koordynatora (commit i push dopiero po niej); następny preferowany etap: 06-G ręczny wybór okna — **nierozpoczęty**, wyłącznie na osobne polecenie. Task 032 (06-E mikrofon) odroczony (D-238) |
| Ostatni opublikowany commit | `cb77846` (commit 30, `docs: consolidate project knowledge and extend capture requirements`) = `origin/main` na starcie Task 033 |
| Faza produktu | rozwojowe checkpointy; **nie** gotowy produkt; Phase 06 (Recording Engine) w toku — szczegóły: [ROADMAP](ROADMAP.md) |

**Task 033 (2026-12-11, Phase 06-F):** wspólny model źródła przechwytywania (ADR 0065, D-239, D-240) wykonany lokalnie — wykrycie, wybór, zgoda (domyślnie odmowa), start, utrata, odmowy; backend wyłącznie okna własnego procesu testowego (`WgcFeed::open` `pub(crate)`); monitor i gra — kontrakty bez backendu. Generacja `src-g2`: 130 PASS / 0 FAIL (wybór A/B dowiedziony na zdekodowanym pliku, zamknięcie, odtworzenie okna, nowy proces, minimalizacja, 13 odmów, regresja 1080p60). Pełne `test-gates` PASS po jednym autoryzowanym ponownym przebiegu (D-241; pierwszy przerwany — L-251). **Bez commita i pusha — czeka na końcową akceptację koordynatora** ([raport](phases/COMMON_SOURCE_MODEL.md); L-249, L-250, L-251).

**Checkpoint Documentation Consolidation (2026-12-11):** zaakceptowany przez koordynatora (D-238): ADR 0064 przyjęty w zakresie wdrożonej organizacji wiedzy, D-237 przyjęta, przekroczenie rozmiarów dokumentów startowych zaakceptowane (L-244); L-245, L-247, L-248 pozostają; bez kolejnej reorganizacji dokumentacji. **Kolejność (D-238):** teraz 06-F (Task 033); 06-E (Task 032, mikrofon) odroczona do dostępności fizycznego mikrofonu i osobnej autoryzacji (bez Sonar jako zastępstwa, bez włączania wyłączonych urządzeń i zmian ustawień Windows, bez angażowania właściciela).

## Git (stan faktyczny)

Gałąź: `main`; jedyne zdalne repozytorium `origin` = `https://github.com/Czekosabe/MomentForge.git` (publiczne, bez licencji, GitHub Actions wyłączone).
Liczba commitów: 31
**Uwaga do liczby commitów:** liczba 31 zakłada commit 31 = Task 033 (publikacja dopiero po ocenie koordynatora); stan faktyczny przed commitem = 30 (`cb77846`), kontrola DOC-07 przed commitem z `-CommitDelta 1`. Historia wcześniejszych liczników i commitów 1–29: [archiwum stanu](archive/2026-12-11/PROJECT_STATE-to-2026-12-11.md#git-stan-faktyczny), [BASELINES.md](BASELINES.md), `git log`.

## Stan komponentów (kod w `crates/`, eksperymenty w `poc/`)

| Obszar | Komponenty | Stan |
|---|---|---|
| Biblioteka | `media-core`, `library`, `library-app` (`mf-library`) | checkpoint rozwojowy: SQLite, skaner, watcher, miniatury, widoki, tagi/notatki/kolekcje (Task 009–023); otwarte obserwacje stabilności L-204, L-211, L-228 (do weryfikacji przed wydaniem) |
| Odtwarzacz | `player`, `player-mf`, `player-ffmpeg`, `audio-win` | H.264 (Media Foundation), HEVC eksperymentalnie przez FFmpeg LGPL (L-178), wiele ścieżek audio |
| Edytor i eksport | `edit-core`, `editor`, `export-core`, `proc-job` | wiele zakresów, zapis szybki i dokładny, eksport z limitem rozmiaru (MP4/MKV × H.264/HEVC + AAC, NVENC); smart rendering wyłącznie eksperyment CLI (D-120, D-125) |
| Wykrywanie gier | `game-discovery` (`mf-gamedisc`) | silnik i CLI (Task 025, ADR 0057); **bez integracji z UI i nagrywaniem**; L-184…L-188; rzeczywisty test gry (D-149) NOT RUN |
| Nagrywanie | `recording-core` | automat sesji, fragmentowany zapis odporny na awarię, recovery, polityki miejsca (Task 026, ADR 0058); helper FFmpeg bez weryfikacji zestawu artefaktów (L-192); granice odzyskiwania L-201 |
| Przechwytywanie obrazu | `capture-win` | WGC **wyłącznie okna własnego procesu testowego** (tożsamość: PID + czas utworzenia + HWND + klasa + nonce); test `source_rule.rs` zakazuje ścieżek monitora/pulpitu; 1080p60 zweryfikowane tylko dla kontrolowanego źródła D3D (L-205, odstępstwo GDI L-221; Task 027–028; regresja Task 033 PASS, wrażliwość na obciążenie L-250); od Task 033 otwierane wyłącznie przez backend okna wspólnego modelu źródła (`WgcFeed::open` `pub(crate)`) |
| Przechwytywanie dźwięku | `audio-capture-win` (+ `recording-core` audio) | WASAPI process loopback INCLUDE **własnych procesów testowych**, osobne ścieżki, wspólna oś czasu; korekcja dryfu sprawdzona na zegarach symulowanych (Task 029–031; ADR 0061, 0062); mikrofon: brak |
| Model źródła | `recording-core::source`, `capture-win::source_window` | wspólny model gry/okna/monitora: tożsamość, dostępność, wybór, zgoda (domyślnie odmowa), start, utrata, odmowy (Task 033, ADR 0065); backend tylko dla okna testowego; monitor i gra — kontrakty bez backendu (L-249) |
| Lista okien, monitor, skróty, Instant Replay, UI nagrywania | — | **nie istnieją w produkcie**; wymagania: [REQUIREMENTS §W](REQUIREMENTS.md#w-źródła-przechwytywania-i-skróty-klawiszowe-wymagania-właściciela-2026-12-11), plan: [ROADMAP](ROADMAP.md#phase-06--recording-engine) |

## Autoryzacje i ograniczenia przed rzeczywistymi źródłami

- **Autoryzowane:** źródła syntetyczne; okno własnego procesu testowego (WGC; od Task 033 wybór jednego z kilku własnych okien testowych przez wspólny model źródła); dźwięk własnych procesów testowych (process loopback INCLUDE, ≤ 300 s ciągłego przebiegu). Jednorazowo w tym checkpoincie (polecenie koordynatora, przygotowanie Task 032): odczyt listy urządzeń wejściowych audio bez otwierania strumieni — **wykonany i zużyty; nie jest stałą autoryzacją**.
- **Nieautoryzowane (wymagają osobnej zgody):** mikrofon (Task 032 — osobna, wyraźna zgoda właściciela), pulpit/monitor, cudze i prywatne okna (także ich enumeracja z zapisem tytułów), dźwięk systemu, loopback urządzenia, EXCLUDE, gry i aplikacje użytkownika.
- **Warunki przed rzeczywistymi aplikacjami:** L-234 (tożsamość drzewa procesów przy odpytywaniu; projekt docelowy ADR 0063 — proponowany, D-230), L-236 (zakres niezbadany), L-192 (weryfikacja helpera FFmpeg), D-149 (rzeczywisty test gry przed integracją wykrywania z nagrywaniem), L-205/L-221 (zakres gwarancji obrazu), L-230 (zegar process loopback nieobserwowalny).
- **Bramki i proces:** L-241 (pełne `test-gates` na granicy 1200 s; pojedynczy przebieg do 1800 s tylko za zgodą), L-251 (przerwanie długiego przebiegu przez środowisko, przyczyna nieustalona), L-242 (artefakt AAC przy lukach; odstępstwo D-229).

Pełne rejestry: [KNOWN_ISSUES.md](KNOWN_ISSUES.md) (ryzyka R-01…R-19 i ograniczenia L-xx), [DECISIONS.md](DECISIONS.md).

## Wyniki bramek (ostatnie)

- Task 031 (commit 29): pełne `test-gates` i `quality.ps1 -Mode full -Strict` PASS przed publikacją; dowody lokalne `perf-results/task031/` ([raport §15](phases/AUDIO_QUALITY_SOURCE_TRUST.md)).
- Checkpoint Documentation Consolidation (commit 30): wyniki w [raporcie](phases/DOCS_CONSOLIDATION.md).
- Task 033: pomiar `src-g2` 130 PASS / 0 FAIL; pierwszy pełny `test-gates` przerwany przez środowisko — `NOT RUN`, 718 s, przyczyna nieustalona (L-251); ponowny przebieg (D-241): **142 przypadki, 0 niezgodnych, kod 0** (991 s); integralność dowodów (rejestr generacji, manifest `src-g2`, migawki) PASS; końcowy Strict na drzewie końcowym — [raport §9](phases/COMMON_SOURCE_MODEL.md#9-bramki-i-dowody-końcowe) (bez skrótu drzewa, w którym raport się znajduje).

## Środowisko (skrót; źródło: [ENVIRONMENT.md](ENVIRONMENT.md))

Windows 11 Pro · Ryzen 5 5600H (6C/12T) · 31,4 GiB RAM · RTX 3060 Laptop 6 GiB + iGPU AMD · 2× NVMe · Rust 1.100.1 (przypięty, bez zmiany PATH; `scripts/env.ps1`) · cargo-audit/cargo-deny lokalnie w `tools/` · FFmpeg LGPL n8.1.x w `tools/` (narzędzie; nie publikowane) · FFmpeg GPL (tylko dev/wyrocznia).

## Blokery i następny krok

1. Ocena Task 033 przez koordynatora; commit 31 i push wyłącznie po niej (PUBLICATION.md).
1a. Task 032 (06-E mikrofon) odroczony (D-238): wymaga dostępnego aktywnego fizycznego mikrofonu i osobnej autoryzacji właściciela; propozycja: [HANDOFF](HANDOFF.md).
2. Licencja aplikacji nierozstrzygnięta (D-011) — nie blokuje rozwoju.
3. Kolejność dalszych prac (źródła przechwytywania, Instant Replay, skróty, wykrywanie gier, UI): [ROADMAP — kolejność](ROADMAP.md#kolejność-realizacji-d-238); każdy krok wyłącznie na osobne polecenie.
