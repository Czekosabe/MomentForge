# PROJECT_STATE — aktualny, faktyczny stan projektu

**Jedyne nadrzędne źródło bieżącego statusu.** Inne dokumenty odsyłają tutaj zamiast powielać stan. Aktualizować na końcu każdego zadania (zastępując nieaktualne zdania, nie dopisując historii); historia stanu jest w [archiwum](archive/2026-12-11/PROJECT_STATE-to-2026-12-11.md) (dosłownie, do 2026-12-11) i w raportach faz. Nie traktować jako dowodu bez weryfikacji (protokół: [CLAUDE.md](../CLAUDE.md)). Punkt wznowienia: [HANDOFF.md](HANDOFF.md).

**Ostatnia aktualizacja:** 2026-12-11 — checkpoint **Documentation Consolidation** (po **Task 031**, przed Task 032): reorganizacja dokumentacji startowej z dosłownym archiwum i kontrolą DOC-10, uzupełnienie wymagań źródeł przechwytywania i skrótów klawiszowych; bez zmian kodu produktu.

| Pole | Wartość |
|---|---|
| Ostatnie zakończone zadanie | **Task 031** (jakość audio na zdarzeniach umieszczenia, L-240; przewidywalność bramek, L-241; ADR 0063 proponowany; procedury DIAGNOSE/RETRO) — zaakceptowany i opublikowany jako commit 29 `17e7e35` (D-228…D-231). Po nim checkpoint dokumentacyjny (ten wpis) |
| Bieżąca praca | checkpoint Documentation Consolidation ([raport](phases/DOCS_CONSOLIDATION.md)); następne zadanie: Task 032 (mikrofon) — **nierozpoczęte**, wymaga autoryzacji właściciela |
| Ostatni opublikowany commit | `17e7e35` (commit 29, `feat(audio): improve signal continuity and development verification`) = `origin/main` na starcie checkpointu |
| Faza produktu | rozwojowe checkpointy; **nie** gotowy produkt; Phase 06 (Recording Engine) w toku — szczegóły: [ROADMAP](ROADMAP.md) |

**Task 031 (2026-12-11):** zaakceptowany przez koordynatora z udokumentowanymi ograniczeniami (D-228…D-231): `aud-g5` 56 PASS / 1 FAIL zachowany (artefakt kodeka przy lukach, L-242; ograniczone odstępstwo D-229), ADR 0063 pozostaje proponowany, L-234, L-241, L-242 otwarte ([raport](phases/AUDIO_QUALITY_SOURCE_TRUST.md)).

## Git (stan faktyczny)

Gałąź: `main`; jedyne zdalne repozytorium `origin` = `https://github.com/Czekosabe/MomentForge.git` (publiczne, bez licencji, GitHub Actions wyłączone).
Liczba commitów: 30
**Uwaga do liczby commitów:** liczba 30 zakłada commit 30 = ten checkpoint (`docs: consolidate project knowledge and extend capture requirements`); stan sprzed commitu = 29, kontrola DOC-07 przed commitem z `-CommitDelta 1`. Historia wcześniejszych liczników i commitów 1–29: [archiwum stanu](archive/2026-12-11/PROJECT_STATE-to-2026-12-11.md#git-stan-faktyczny), [BASELINES.md](BASELINES.md), `git log`.

## Stan komponentów (kod w `crates/`, eksperymenty w `poc/`)

| Obszar | Komponenty | Stan |
|---|---|---|
| Biblioteka | `media-core`, `library`, `library-app` (`mf-library`) | checkpoint rozwojowy: SQLite, skaner, watcher, miniatury, widoki, tagi/notatki/kolekcje (Task 009–023); otwarte obserwacje stabilności L-204, L-211, L-228 (do weryfikacji przed wydaniem) |
| Odtwarzacz | `player`, `player-mf`, `player-ffmpeg`, `audio-win` | H.264 (Media Foundation), HEVC eksperymentalnie przez FFmpeg LGPL (L-178), wiele ścieżek audio |
| Edytor i eksport | `edit-core`, `editor`, `export-core`, `proc-job` | wiele zakresów, zapis szybki i dokładny, eksport z limitem rozmiaru (MP4/MKV × H.264/HEVC + AAC, NVENC); smart rendering wyłącznie eksperyment CLI (D-120, D-125) |
| Wykrywanie gier | `game-discovery` (`mf-gamedisc`) | silnik i CLI (Task 025, ADR 0057); **bez integracji z UI i nagrywaniem**; L-184…L-188; rzeczywisty test gry (D-149) NOT RUN |
| Nagrywanie | `recording-core` | automat sesji, fragmentowany zapis odporny na awarię, recovery, polityki miejsca (Task 026, ADR 0058); helper FFmpeg bez weryfikacji zestawu artefaktów (L-192); granice odzyskiwania L-201 |
| Przechwytywanie obrazu | `capture-win` | WGC **wyłącznie okna własnego procesu testowego** (tożsamość: PID + czas utworzenia + HWND + klasa + nonce); test `source_rule.rs` zakazuje ścieżek monitora/pulpitu; 1080p60 zweryfikowane tylko dla kontrolowanego źródła D3D (L-205, odstępstwo GDI L-221; Task 027–028) |
| Przechwytywanie dźwięku | `audio-capture-win` (+ `recording-core` audio) | WASAPI process loopback INCLUDE **własnych procesów testowych**, osobne ścieżki, wspólna oś czasu; korekcja dryfu sprawdzona na zegarach symulowanych (Task 029–031; ADR 0061, 0062); mikrofon: brak |
| Wybór źródła, monitor, skróty, Instant Replay, UI nagrywania | — | **nie istnieją w produkcie**; wymagania: [REQUIREMENTS §W](REQUIREMENTS.md#w-źródła-przechwytywania-i-skróty-klawiszowe-wymagania-właściciela-2026-12-11), plan: [ROADMAP](ROADMAP.md#phase-06--recording-engine) |

## Autoryzacje i ograniczenia przed rzeczywistymi źródłami

- **Autoryzowane:** źródła syntetyczne; okno własnego procesu testowego (WGC); dźwięk własnych procesów testowych (process loopback INCLUDE, ≤ 300 s ciągłego przebiegu). Jednorazowo w tym checkpoincie (polecenie koordynatora, przygotowanie Task 032): odczyt listy urządzeń wejściowych audio bez otwierania strumieni — **wykonany i zużyty; nie jest stałą autoryzacją**.
- **Nieautoryzowane (wymagają osobnej zgody):** mikrofon (Task 032 — osobna, wyraźna zgoda właściciela), pulpit/monitor, cudze i prywatne okna (także ich enumeracja z zapisem tytułów), dźwięk systemu, loopback urządzenia, EXCLUDE, gry i aplikacje użytkownika.
- **Warunki przed rzeczywistymi aplikacjami:** L-234 (tożsamość drzewa procesów przy odpytywaniu; projekt docelowy ADR 0063 — proponowany, D-230), L-236 (zakres niezbadany), L-192 (weryfikacja helpera FFmpeg), D-149 (rzeczywisty test gry przed integracją wykrywania z nagrywaniem), L-205/L-221 (zakres gwarancji obrazu), L-230 (zegar process loopback nieobserwowalny).
- **Bramki i proces:** L-241 (pełne `test-gates` na granicy 1200 s; pojedynczy przebieg do 1800 s tylko za zgodą), L-242 (artefakt AAC przy lukach; odstępstwo D-229).

Pełne rejestry: [KNOWN_ISSUES.md](KNOWN_ISSUES.md) (ryzyka R-01…R-19 i ograniczenia L-xx), [DECISIONS.md](DECISIONS.md).

## Wyniki bramek (ostatnie)

- Task 031 (commit 29): pełne `test-gates` i `quality.ps1 -Mode full -Strict` PASS przed publikacją; dowody lokalne `perf-results/task031/` ([raport §15](phases/AUDIO_QUALITY_SOURCE_TRUST.md)).
- Ten checkpoint: wyniki w [raporcie](phases/DOCS_CONSOLIDATION.md) (bez wpisywania skrótu drzewa, w którym raport się znajduje).

## Środowisko (skrót; źródło: [ENVIRONMENT.md](ENVIRONMENT.md))

Windows 11 Pro · Ryzen 5 5600H (6C/12T) · 31,4 GiB RAM · RTX 3060 Laptop 6 GiB + iGPU AMD · 2× NVMe · Rust 1.100.1 (przypięty, bez zmiany PATH; `scripts/env.ps1`) · cargo-audit/cargo-deny lokalnie w `tools/` · FFmpeg LGPL n8.1.x w `tools/` (narzędzie; nie publikowane) · FFmpeg GPL (tylko dev/wyrocznia).

## Blokery i następny krok

1. Task 032 (pierwsze rzeczywiste niezależne źródło audio — mikrofon) wymaga osobnej, wyraźnej autoryzacji właściciela (urządzenie, łączny limit czasu, zgoda lub brak zgody na sygnał testowy z głośników); propozycja: [HANDOFF](HANDOFF.md).
2. Licencja aplikacji nierozstrzygnięta (D-011) — nie blokuje rozwoju.
3. Kolejność dalszych prac (źródła przechwytywania, Instant Replay, skróty, wykrywanie gier, UI): [ROADMAP — kolejność](ROADMAP.md#proponowana-kolejność-realizacji-do-decyzji-koordynatora); każdy krok wyłącznie na osobne polecenie.
