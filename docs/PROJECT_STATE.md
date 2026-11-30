# PROJECT_STATE — aktualny, faktyczny stan projektu

Źródło prawdy o tym, **co faktycznie istnieje**. Aktualizować na końcu każdego zadania. Nie traktować jako dowodu aktualności bez weryfikacji (protokół: [CLAUDE.md](../CLAUDE.md)). Punkt wznowienia: [HANDOFF.md](HANDOFF.md).

**Ostatnia aktualizacja:** 2026-11-30 (Task 003: koniec części A — P01-0R; część B — P01-A w toku)

## Faza

| Pole | Wartość |
|---|---|
| Faza zamknięta | **Phase 00 — Project Foundation: ZAMKNIĘTA, zatwierdzona przez koordynatora, data zamknięcia 2026-11-30** ([raport](phases/PHASE_00_FOUNDATION.md#zamknięcie-phase-00)); baseline: commit w [BASELINES.md](BASELINES.md) |
| Faza bieżąca | **Phase 01 — Technical Proof of Concept: W TOKU.** Wykonane: **P01-0** (toolchain, harness, Quality Gate v1) i **P01-0R** (hardening harnessu — [raport](phases/PHASE_01_P01_0R_HARNESS_HARDENING.md), bramka przeszła). **P01-A (capture obrazu) w toku** — [raport](phases/PHASE_01_P01_A_VIDEO_CAPTURE.md). **P01-B…P01-Z NIE rozpoczęte.** Phase 01 nie jest ukończona |
| Ostatnie zakończone zadanie | Task 002 — Phase 00 Closure & P01-0; Task 003 część A (P01-0R) zakończona |

## Git (stan faktyczny)

Gałąź: `main`
Liczba commitów: 2
Zdalne repozytorium: brak
Uwagi: commit 1 = baseline Phase 00 (D-012); commit 2 = `feat(poc): establish validated measurement harness and quality gates` (kod i dokumentacja P01-0 + P01-0R; zgoda właściciela D-017; hashe: `git log --oneline`). Bez push. **Prace P01-A (`poc/capture-poc`, `scripts/run-p01a.ps1`, wpis w `Cargo.toml`/`Cargo.lock`) są niezacommitowane** — commit P01-A wymaga odrębnej zgody. Skrypt `scripts/check-docs.ps1` porównuje linię „Liczba commitów” z rzeczywistością.

## Zawartość repozytorium (poza baseline)

- Logo: `assets/branding/Logo MomentForge.png` — **nietknięte** (SHA-256 w [BRANDING.md](BRANDING.md), kontrole Q-03/DOC-04/G0-04).
- Kod **eksperymentalny** (nie produkcyjny): `poc/toolchain-smoke`, `poc/measurement-harness` (`mf-harness`, `mf-target`); workspace `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` (rustc **1.100.1**), `clippy.toml`, `deny.toml`.
- Skrypty: `env.ps1`, `check-docs.ps1` (tryby Historical/Current), `quality.ps1` (quick/full/measure, `-Strict`, `-ToolsDir`, `-Scenarios`), `run-p010-measurements.ps1`, `test-gates.ps1` (32 przypadki), `install-cargo-tools.ps1`.
- Dokumentacja: komplet Phase 00 + [MANUAL_REVIEWS.md](MANUAL_REVIEWS.md), [DEPENDENCIES.md](DEPENDENCIES.md), [UNSAFE_INVENTORY.md](UNSAFE_INVENTORY.md), [BASELINES.md](BASELINES.md), raporty P01-0 i P01-0R, ADR 0005 (Accepted) i 0006 (Proposed).
- Surowe pomiary: `perf-results/` oraz narzędzia `tools/` (lokalnie, ignorowane przez Git).

## Środowisko (skrót; źródło: [ENVIRONMENT.md](ENVIRONMENT.md))

Windows 11 Pro (konfiguracja środowiska: R-19) · Ryzen 5 5600H (6C/12T) · 31,4 GiB RAM · RTX 3060 Laptop 6 GiB + iGPU AMD (+ Microsoft Basic Render Driver) · 2× NVMe · **Rust 1.100.1 / cargo 1.100.1 / clippy 0.1.100 / rustfmt 1.11.0 (rustup 1.29.3, bez zmiany PATH)** · cargo-audit 0.23.0 · cargo-deny 0.22.2 (lokalnie, `tools/`) · MSVC link.exe 14.29.30158 (VS 2019) · Windows SDK 10.0.19041.0 · FFmpeg 8.1 (GPL, tylko dev) · Git 2.38.1 · brak PresentMon.

## Wyniki bramek

- Phase 00 (historyczna): [raport fazy](phases/PHASE_00_FOUNDATION.md#wyniki-bramek). Zapisy ręczne: [MANUAL_REVIEWS.md](MANUAL_REVIEWS.md).
- P01-0: [raport](phases/PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md) (wyniki historyczne zachowane; opis skorygowany).
- **P01-0R:** `quality.ps1 -Mode full -Strict` → 16 PASS / 0 FAIL (Q-16 `N/A` w tym trybie); `test-gates.ps1` → 32 przypadki, 0 odstępstw; rewalidacja H01–H10 przez `quality.ps1 -Mode measure` (40,1 min) — H01–H05, 3× H10, GPUPROBE PASS, TESTS PASS po poprawce narzędzia; **cel dodatkowy p95 < 3 ms niespełniony** (p95 4,25–4,53 ms przy wątkach co 5 s, margines 0,47–0,75 ms) — [raport P01-0R §7, §10](phases/PHASE_01_P01_0R_HARNESS_HARDENING.md).

## Decyzje i ryzyka

- Decyzje: [DECISIONS.md](DECISIONS.md) — ADR 0001–0003 i 0005 Accepted; ADR 0004 i 0006 Proposed; D-010, D-012–D-017 zatwierdzone; D-018 rekomendowana; D-011 (licencja aplikacji) otwarta — rekomendacja: projekt prywatny, prawa zastrzeżone, brak pliku LICENSE.
- Ryzyka: [KNOWN_ISSUES.md](KNOWN_ISSUES.md) — R-01…R-19, ograniczenia L-01…L-15 (L-13: niestabilny test `peak_working_set` czeka na decyzję właściciela).
- Pomiary: **brak pomiarów aplikacji**; wyłącznie walidacja harnessu na procesach testowych ([PERFORMANCE.md §7](PERFORMANCE.md#7-wyniki-pomiarów)) oraz (po zakończeniu) pomiary PoC P01-A na własnym oknie testowym.

## Blokery

1. Przechwytywanie **całego monitora** (DXGI Desktop Duplication, A12) wymaga potwierdzenia wskazanego monitora przez właściciela przed uruchomieniem — bez tego A12 = `BLOCKED`.
2. Brak zgody na PresentMon, audio/mikrofon, gry, zmiany konfiguracji środowiska.
3. Commit P01-A wymaga odrębnej zgody właściciela.
4. Brak decyzji o licencji aplikacji (D-011) — nie blokuje P01-A.
