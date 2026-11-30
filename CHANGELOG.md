# CHANGELOG

Historia rzeczywiście wykonanych zmian (nie planów). Format: najnowsze na górze. Wersjonowanie produktu rozpocznie się wraz z pierwszym wydaniem (brak wydań).

## [Unreleased]

### 2026-11-30 — Task 004 — P01-0R Closure & P01-AR: niezawodność przechwytywania obrazu i scheduler klatek
**Dodano**
- `poc/capture-poc`: `scheduler.rs` (Frame Scheduler: CFR/VFR, arytmetyka wymierna, raport pominiętych slotów, 18 testów deterministycznych w tym 24 h), `texpool.rs` (ograniczona pula tekstur GPU + pomiar czasu kopii GPU), `stream_stats.rs` (histogramy o stałym rozmiarze, `IdTracker`), `identity.rs` (tożsamość źródła: proces/HWND/PID/generacja), `handles.rs` (spis typów uchwytów własnego procesu), `lifecycle.rs` (scenariusze cyklu życia A07R); generacja okna w `mf-source`, fazy `--phases`, znacznik chwili zamknięcia.
- `scripts/run-p01ar.ps1` (A03R–A15, kryteria zarejestrowane w nagłówku), `scripts/measure-lib.ps1` (dopasowanie nazw testów, pokrycie scenariuszy, wiązanie wyników z hashami binariów), scenariusz `H10S`, testy negatywne bramek N27–N38.
- Harness: `--gpu-interval-ms` (osobna kadencja GPU, koszt odczytu GPU raportowany osobno), `ProcMetrics::ws_exceeds_peak_bytes` i liczniki w `summary.json` (L-13), `examples/ws_anomaly.rs`.
- ADR 0007; D-020…D-025; L-21…L-24; raport `docs/phases/PHASE_01_P01_AR_CAPTURE_RELIABILITY.md`.
**Zmieniono**
- `wgc.rs` przepisany: `Capture` z idempotentnym `shutdown`, jawne powody zakończenia, tryby elementu `Direct`/`Reuse`, kotwica MTA, brak struktur rosnących z czasem (przyczyna wzrostu pamięci A03), koszt ticku harnessu bez odczytu GPU.
- Q-16: wynik musi być związany z bieżącymi binariami i pokrywać zamówione scenariusze; orkiestrator zgłasza `NOT RUN` dla scenariusza bez wyniku.
**Wyniki:** A03R 100% unikalnych klatek (pamięć STABLE, −0,09 MiB), A05R/A06R/A08R/A09R/A10R/A13R/A14/A15 PASS; **FAIL zachowane: A04R (kryterium serii powtórzeń), A07R `same-item` (nachylenie 0,103 > 0,1), A11R (p95 ticku harnessu)**; `quality.ps1 -Mode full -Strict`: 16 PASS, 119 testów; aktywny pomiar ok. 51 min.
### 2026-11-30 — Task 003 część B — P01-A: PoC przechwytywania obrazu (niezacommitowane)
**Dodano**
- `poc/capture-poc` (workspace): `mf-source` (syntetyczne okno D3D11 z maszynowo czytelnym id klatki, bez ramki), `mf-capture` (WGC własnego okna, DXGI Desktop Duplication, inwentarz GPU/LUID, `compare`, `leakprobe`); `scripts/run-p01a.ps1` (scenariusze A01–A13, A07B); zależność `windows` 0.62.2 i pakiety pomocnicze (DEPENDENCIES.md), licencja `Unicode-3.0` w `deny.toml` tylko dla `unicode-ident`.
- Raport `docs/phases/PHASE_01_P01_A_VIDEO_CAPTURE.md`; ADR 0006 (wyniki spike'u), D-019; wpisy L-16…L-20 w KNOWN_ISSUES; `PERFORMANCE.md §7.3`.
**Zmieniono**
- Dokumentacja: ENVIRONMENT (wyświetlacz, mapowanie LUID), ARCHITECTURE §4 i Q-ARCH-07/08, TESTING, RESEARCH, ROADMAP, PROJECT_STATE, HANDOFF; R-03/R-04/R-08 uzupełnione o wynik PoC (**nie zamknięte**).
**Wyniki:** A03 (10 min 1080p60) PASS 100% unikalnych klatek; A12 (DXGI DD, `\\.\DISPLAY1`, za zgodą) PASS; A04/A06/A07 FAIL (przeanalizowane); aktywny pomiar 22,6 min; `quality.ps1 -Mode full -Strict` 16 PASS/0 FAIL w drzewie roboczym.
### 2026-11-30 — Task 003 część A — P01-0R: hardening harnessu pomiarowego (zacommitowane lokalnie)
**Dodano**
- Kontrola drzewa procesów bez wyścigu (start wstrzymany → job → wznowienie), wstrzykiwanie błędów i tryb `legacy` wyłącznie do eksperymentu; metryka wątków na własnym interwale z dynamicznym `NtQuerySystemInformation` (walidacja + zapas Toolhelp); ograniczona, strumieniowa analiza trendów (`analysis.rs`); testy `process_control`, `analysis_limits`, `threads_cadence`.
- `deny.toml`, `scripts/install-cargo-tools.ps1`; cargo-audit 0.23.0 i cargo-deny 0.22.2 lokalnie w `tools/` (ignorowane przez Git); Q-13/Q-14 wymagane.
- ADR 0005 (kontrola procesów i metryka wątków, Accepted), ADR 0006 (wiązania Windows dla P01-A, Proposed); D-016…D-018; raport `docs/phases/PHASE_01_P01_0R_HARNESS_HARDENING.md`.
**Zmieniono**
- `quality.ps1` (Q-16 wymaga rzeczywistych wyników, unikalne nazwy plików wyników, walidacja argumentów, zero wykonanych kontroli = exit 2), `run-p010-measurements.ps1` (dopasowanie nazw testów z prefiksem modułu), `test-gates.ps1` (32 przypadki; oczekiwanie N11 zaostrzone zgodnie z nową polityką).
- Dokumentacja skorygowana (5,1% interwału, margines 0,11 ms, „Ryzen 5 5600H”, rozróżnienie wielkości); wyniki P01-0 zachowane.
**Wyniki:** `quality.ps1 -Mode full -Strict` 16 PASS/0 FAIL; rewalidacja H01–H10 (40,1 min) PASS; cel p95 < 3 ms niespełniony (zob. raport). Commit lokalny: `feat(poc): establish validated measurement harness and quality gates`.
### 2026-11-30 — Task 002 — Phase 01 / P01-0: Rust toolchain i measurement harness (zacommitowane w commicie 2)
**Dodano**
- Środowisko Rust (zgoda D-010): rustup 1.29.3, rustc/cargo **1.100.1**, clippy 0.1.100, rustfmt 1.11.0; `rust-toolchain.toml` (przypięta wersja), `scripts/env.ps1` (PATH tylko w sesji; PATH systemu nietknięty).
- Workspace `Cargo.toml` + `Cargo.lock` + `clippy.toml`; `poc/toolchain-smoke` (dowód kompilacji/linkowania MSVC/x64) i `poc/measurement-harness` (`mf-harness`, `mf-target`): metryki procesu i drzewa (private bytes, working set, CPU, uchwyty, wątki, I/O, wolne miejsce, liczniki GPU per PID), detekcja trendów (Theil–Sen + Mann–Kendall), zapis CSV/JSON, anulowanie, limity i sprzątanie.
- Zależności: `windows-sys 0.61.2`, `windows-link 0.2.1` (rejestr: `docs/DEPENDENCIES.md`); inwentarz `unsafe` (`docs/UNSAFE_INVENTORY.md`).
- `scripts/quality.ps1` (Quality Gate v1: quick/full/measure), `scripts/run-p010-measurements.ps1` (H01–H05, H10, GPU), `scripts/test-gates.ps1` (testy negatywne bramek).
- 59 testów (jednostkowe, H09, end-to-end H06–H08); raport `docs/phases/PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md`.
- `docs/BASELINES.md` (hash baseline commita Phase 00).

**Zmieniono**
- `docs/ENVIRONMENT.md` (Rust, MSVC, SDK, liczniki GPU), `docs/PERFORMANCE.md` (§5.1 parametry trendów, §7.1 wyniki walidacji harnessu), `docs/TESTING.md`, `docs/QUALITY_GATES.md` (§3 bramka kodu), `docs/KNOWN_ISSUES.md` (R-14, L-01, L-07…L-12), `docs/DEPENDENCIES.md`, `docs/UNSAFE_INVENTORY.md`, `README.md`, `.gitignore` (bez zmian merytorycznych — `perf-results/` i `target/` już ignorowane).
- Naprawione w trakcie (kod eksperymentalny/skrypty): pusty katalog wyników po błędnym PID; koszt próbki (Toolhelp → `NtQuerySystemInformation`); argumenty tablicowe `pwsh -File` i „zielony” wynik bez wykonanej kontroli w `run-p010-measurements.ps1` i `quality.ps1`; filtr ścieżek w `check-docs.ps1`.

### 2026-11-30 — Task 002 — zamknięcie Phase 00 (przed P01-0; w baseline commicie)
**Dodano**
- `docs/MANUAL_REVIEWS.md` (zapisy ręcznych kontroli G0-09/G0-10), `docs/DEPENDENCIES.md`, `docs/UNSAFE_INVENTORY.md`.
- Decyzje D-012…D-015 w `docs/DECISIONS.md`; rejestr dokumentacji pierwotnej w `docs/RESEARCH.md`; ryzyko R-19 (konfiguracja środowiska testowego).
- `scripts/check-docs.ps1`: tryby `Historical` (względem baseline commita lub kandydata) i `Current`; raportowanie osobno kontroli automatycznych i ręcznych.

**Zmieniono**
- ADR 0002 → Accepted; ADR 0003 → Accepted jako kierunek polityki (konfiguracja i zgodność prawna niezatwierdzone); ADR 0004 pozostaje Proposed (plan badawczy Phase 01); D-011 (licencja aplikacji) otwarta, bez pliku LICENSE.
- `docs/ENVIRONMENT.md`: poziomy weryfikacji sprzętowej V1–V5 w testach FFmpeg.
- `docs/QUALITY_GATES.md` §2: bramki historyczne i aktualne.
- Phase 00 oznaczona jako zamknięta (zatwierdzona przez koordynatora).

### 2026-11-30 — Phase 00 — Project Foundation
**Dodano**
- Lokalne repozytorium Git (`main`).
- `CLAUDE.md`, `AGENTS.md`, `README.md`, `.gitignore`.
- Dokumentacja `docs/`: `PROJECT_VISION`, `REQUIREMENTS`, `ARCHITECTURE`, `ROADMAP`, `PROJECT_STATE`, `HANDOFF`, `DECISIONS`, `QUALITY_GATES`, `PERFORMANCE`, `TESTING`, `KNOWN_ISSUES`, `ENVIRONMENT`, `BRANDING`, `RESEARCH`.
- ADR: `docs/adr/` 0001–0004 + `README.md`.
- Raport fazy `docs/phases/PHASE_00_FOUNDATION.md`.
- `scripts/check-docs.ps1` — bramka dokumentacyjna Phase 00.

**Zmieniono**
- Brak zmian w istniejących plikach (jedynym istniejącym plikiem było logo `assets/branding/Logo MomentForge.png` — nietknięte, hash w `docs/BRANDING.md`).

**Uwagi**
- Brak kodu produkcyjnego, brak instalacji narzędzi, brak przechwytywania ekranu/audio/mikrofonu.
