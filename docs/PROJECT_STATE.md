# PROJECT_STATE — aktualny, faktyczny stan projektu

Źródło prawdy o tym, **co faktycznie istnieje**. Aktualizować na końcu każdego zadania. Nie traktować jako dowodu aktualności bez weryfikacji (protokół: [CLAUDE.md](../CLAUDE.md)). Punkt wznowienia: [HANDOFF.md](HANDOFF.md).

**Ostatnia aktualizacja:** 2026-11-30 (koniec Task 004: domknięcie P01-0R i P01-AR)

## Faza

| Pole | Wartość |
|---|---|
| Faza zamknięta | **Phase 00 — Project Foundation: ZAMKNIĘTA, zatwierdzona przez koordynatora, data zamknięcia 2026-11-30** ([raport](phases/PHASE_00_FOUNDATION.md#zamknięcie-phase-00)); baseline: commit w [BASELINES.md](BASELINES.md) |
| Faza bieżąca | **Phase 01 — Technical Proof of Concept: W TOKU.** Zatwierdzone przez koordynatora: P01-0; P01-0R (implementacja zaakceptowana, formalnie domknięta w Task 004: Q-16, numeracja P010R, L-13). **Wykonane, NIEZATWIERDZONE:** P01-A (capture obrazu, [raport](phases/PHASE_01_P01_A_VIDEO_CAPTURE.md)) i **P01-AR** (niezawodność capture + scheduler klatek, [raport](phases/PHASE_01_P01_AR_CAPTURE_RELIABILITY.md)). **P01-B…P01-Z NIE rozpoczęte.** Phase 01 nie jest ukończona |
| Ostatnie zakończone zadanie | Task 004 — P01-0R Closure & P01-AR (oczekuje na przegląd koordynatora). **Zarejestrowane FAIL zachowane:** A04R, A07R `same-item`, A11R; AR-03 (uchwyty przy zmianie źródła) i AR-08 otwarte |

## Git (stan faktyczny)

Gałąź: `main`
Liczba commitów: 3
Zdalne repozytorium: brak
Uwagi: commit 1 = baseline Phase 00 (D-012); commit 2 = `feat(poc): establish validated measurement harness and quality gates` (P01-0 + P01-0R, D-017). Task 004: lokalny commit `feat(poc): validate video capture lifecycle and frame scheduling` obejmujący P01-A, P01-AR i korekty domykające P01-0R (zgoda właściciela D-025) — **nie jest zweryfikowanym baseline'em** (zob. zarejestrowane FAIL powyżej). Bez push. Hashe: `git log --oneline`. Skrypt `scripts/check-docs.ps1` porównuje linię „Liczba commitów” z rzeczywistością.

## Zawartość repozytorium (poza baseline)

- Logo: `assets/branding/Logo MomentForge.png` — **nietknięte** (SHA-256 w [BRANDING.md](BRANDING.md), kontrole Q-03/DOC-04/G0-04).
- Kod **eksperymentalny** (nie produkcyjny): `poc/toolchain-smoke`, `poc/measurement-harness` (`mf-harness`, `mf-target`, `examples/ws_anomaly.rs`), `poc/capture-poc` (`mf-source`, `mf-capture`; moduły: `wgc`, `dxgi_dup`, `scheduler`, `texpool`, `stream_stats`, `identity`, `handles`, `lifecycle`, `compare`, `gpuinfo`, `source`, `ids`); workspace `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` (rustc **1.100.1**), `clippy.toml`, `deny.toml`.
- Skrypty: `env.ps1`, `check-docs.ps1`, `quality.ps1` (quick/full/measure, `-Strict`), `measure-lib.ps1`, `run-p010-measurements.ps1` (z `H10S`), `run-p01a.ps1`, `run-p01ar.ps1` (A03R–A15), `test-gates.ps1` (44 przypadki), `install-cargo-tools.ps1`.
- Dokumentacja: komplet Phase 00 + [MANUAL_REVIEWS.md](MANUAL_REVIEWS.md), [DEPENDENCIES.md](DEPENDENCIES.md), [UNSAFE_INVENTORY.md](UNSAFE_INVENTORY.md), [BASELINES.md](BASELINES.md), raporty P01-0, P01-0R, P01-A, P01-AR, ADR 0005 (Accepted), 0006 i 0007 (Proposed).
- Surowe pomiary: `perf-results/` oraz narzędzia `tools/` (lokalnie, ignorowane przez Git).

## Środowisko (skrót; źródło: [ENVIRONMENT.md](ENVIRONMENT.md))

Windows 11 Pro (konfiguracja środowiska: R-19) · Ryzen 5 5600H (6C/12T) · 31,4 GiB RAM · RTX 3060 Laptop 6 GiB + iGPU AMD (+ Microsoft Basic Render Driver) · 2× NVMe · **Rust 1.100.1 / cargo 1.100.1 / clippy 0.1.100 / rustfmt 1.11.0 (rustup 1.29.3, bez zmiany PATH)** · cargo-audit 0.23.0 · cargo-deny 0.22.2 (lokalnie, `tools/`) · MSVC link.exe 14.29.30158 (VS 2019) · Windows SDK 10.0.19041.0 · FFmpeg 8.1 (GPL, tylko dev) · Git 2.38.1 · brak PresentMon.

## Wyniki bramek

- Phase 00 (historyczna): [raport fazy](phases/PHASE_00_FOUNDATION.md#wyniki-bramek). Zapisy ręczne: [MANUAL_REVIEWS.md](MANUAL_REVIEWS.md).
- P01-0: [raport](phases/PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md); P01-0R: [raport](phases/PHASE_01_P01_0R_HARNESS_HARDENING.md) + dopisek §11 (korekta rozliczenia P010R, Q-16).
- **Task 004:** `quality.ps1 -Mode full -Strict` → exit 0, **16 PASS / 0 FAIL**, 119 testów; `quality.ps1 -Mode measure -Only Q-16 -Scenarios H10S,TESTS` na finalnym buildzie → PASS (wynik związany z hashami binariów); `test-gates.ps1` → 44 przypadki ([raport P01-AR §14](phases/PHASE_01_P01_AR_CAPTURE_RELIABILITY.md)).
- **Pomiary P01-AR (własne okno syntetyczne, WGC, jedno urządzenie, ok. 51 min aktywnych):** A03R PASS (100% unikalnych klatek 1080p60, pamięć STABLE), A05R/A06R/A08R/A09R/A10R/A13R/A14/A15 PASS; **FAIL: A04R, A07R `same-item`, A11R** ([raport §13](phases/PHASE_01_P01_AR_CAPTURE_RELIABILITY.md)).

## Decyzje i ryzyka

- Decyzje: [DECISIONS.md](DECISIONS.md) — ADR 0001–0003 i 0005 Accepted; ADR 0004, 0006, 0007 Proposed; D-010, D-012–D-017, D-020, D-025 zatwierdzone/wykorzystane; D-018, D-019 (z korektą), D-021, D-023, D-024 rekomendowane/wdrożone do przeglądu; **D-022 (izolacja procesowa sesji capture) OTWARTA — wymaga decyzji koordynatora**; D-011 (licencja aplikacji) otwarta.
- Ryzyka: [KNOWN_ISSUES.md](KNOWN_ISSUES.md) — R-01…R-19 (R-03, R-04, R-08 nadal **otwarte**), ograniczenia L-01…L-24.
- Pomiary: **brak pomiarów aplikacji**; walidacja harnessu na procesach testowych ([PERFORMANCE.md §7](PERFORMANCE.md#7-wyniki-pomiarów)) oraz PoC capture na własnym oknie testowym i jednym monitorze (A12 z Task 003).

## Blokery

1. Każde kolejne przechwytywanie **monitora/gry** wymaga osobnej zgody i potwierdzenia celu (zgoda z Task 003 dotyczyła jednego uruchomienia A12; w Task 004 nie wykonano ponownego przechwytywania monitora).
2. Brak zgody na PresentMon, audio/mikrofon, gry, zmiany konfiguracji środowiska, `git push`.
3. Decyzje koordynatora przed P01-D: D-022 (izolacja procesowa), redefinicja kryterium A04R, kryteria A07R/A11R ([raport §17](phases/PHASE_01_P01_AR_CAPTURE_RELIABILITY.md)).
4. Brak decyzji o licencji aplikacji (D-011) — nie blokuje P01.
