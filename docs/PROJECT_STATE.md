# PROJECT_STATE — aktualny, faktyczny stan projektu

Źródło prawdy o tym, **co faktycznie istnieje**. Aktualizować na końcu każdego zadania. Nie traktować jako dowodu aktualności bez weryfikacji (protokół: [CLAUDE.md](../CLAUDE.md)). Punkt wznowienia: [HANDOFF.md](HANDOFF.md).

**Ostatnia aktualizacja:** 2026-12-01 (Task 006, część A: formalne domknięcie capture i lokalny commit fundamentu; część B — P01-D — w toku)

## Faza

| Pole | Wartość |
|---|---|
| Faza zamknięta | **Phase 00 — Project Foundation: ZAMKNIĘTA, zatwierdzona przez koordynatora, data zamknięcia 2026-11-30** ([raport fazy](phases/PHASE_00_FOUNDATION.md#zamknięcie-phase-00)); baseline: commit w [BASELINES.md](BASELINES.md) |
| Faza bieżąca | **Phase 01 — Technical Proof of Concept: W TOKU.** Zatwierdzone przez koordynatora: P01-0; implementacja P01-0R. **Wykonane, NIEZATWIERDZONE:** P01-A, P01-AR oraz **Task 005** (izolacja procesowa capture + finalna rewalidacja; [raport końcowy](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md)). **P01-B…P01-Z NIE rozpoczęte** (w tym P01-D). Phase 01 nie jest ukończona |
| Ostatnie zakończone zadanie | Task 005 (zaakceptowany przez koordynatora w raportowanym zakresie; domknięty w Task 006 część A: **A04R3 PASS, H10R PASS**). **Dwa FAIL Task 005 zachowane historycznie:** **A04R2** (1 pominięty slot w fazie animowanej; reszta kontroli PASS, L-29) i **H10 @1000 ms ×3** (p95 kosztu ticku 11,1–11,8 ms > 5 ms; przyczyna: koszt odczytu wątków zależny od stanu systemu, brak regresji względem `9bc7493`, L-30). **Historyczne FAIL zachowane:** A04R, A07R `same-item`, A11R |

## Git (stan faktyczny)

Gałąź: `main`
Liczba commitów: 4
Zdalne repozytorium: brak
Uwagi: commit 1 = baseline Phase 00 (D-012); commit 2 = `feat(poc): establish validated measurement harness and quality gates` (P01-0 + P01-0R, D-017); commit 3 = `9bc7493` `feat(poc): validate video capture lifecycle and frame scheduling` — lokalny checkpoint nieukończonej pracy, **nie** zweryfikowany baseline ([D-026](DECISIONS.md)); commit 4 = `feat(poc): complete validated capture and process isolation baseline` — **zweryfikowany fundament capture** (Task 005 + Task 006 część A: izolacja procesowa Supervisor + Worker, A07R2, A11R2, A03F, A04R3, H10R, manifest pomiarowy, bramki PASS; kod P01-D **nie** wchodzi w ten commit). Historia nie jest przepisywana. Bez push. Hashe: `git log --oneline`. Skrypt `scripts/check-docs.ps1` porównuje linię „Liczba commitów” z rzeczywistością.

## Zawartość repozytorium (poza baseline)

- Logo: `assets/branding/Logo MomentForge.png` — **nietknięte** (SHA-256 w [BRANDING.md](BRANDING.md), kontrole Q-03/DOC-04/G0-04).
- Kod **eksperymentalny** (nie produkcyjny): `poc/toolchain-smoke`, `poc/measurement-harness` (`mf-harness`, `mf-target`, `examples/ws_anomaly.rs`), `poc/capture-poc` (`mf-source`, `mf-capture`, **`mf-worker`**, **`mf-supervisor`**, `mf-fake-worker` (test double); moduły: `wgc`, `dxgi_dup`, `scheduler`, `texpool`, `stream_stats`, `identity`, `handles`, `lifecycle`, `compare`, `gpuinfo`, `source`, `ids`, **`ipc`, `supervisor`, `worker`, `isolation`, `criteria`, `phases`**); workspace `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` (rustc **1.100.1**), `clippy.toml`, `deny.toml`.
- Skrypty: `env.ps1`, `check-docs.ps1`, `quality.ps1` (quick/full/measure, `-Strict`, **Q-18 / `-ManifestPath`**), `measure-lib.ps1`, **`measure-manifest.ps1`**, `run-p010-measurements.ps1`, `run-p01a.ps1`, `run-p01ar.ps1`, **`run-task005.ps1`**, `test-gates.ps1` (**58 przypadki**), `install-cargo-tools.ps1`.
- Dokumentacja: komplet Phase 00 + [MANUAL_REVIEWS.md](MANUAL_REVIEWS.md), [DEPENDENCIES.md](DEPENDENCIES.md), [UNSAFE_INVENTORY.md](UNSAFE_INVENTORY.md), [BASELINES.md](BASELINES.md), raporty P01-0, P01-0R, P01-A, P01-AR (z dopiskami Task 005), **[raport końcowego domknięcia](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md)**, ADR 0005 (Accepted), 0006/0007 (Proposed), **ADR 0008 (Accepted jako kierunek ograniczonego PoC)**.
- Surowe pomiary: `perf-results/` (w tym `perf-results/task005/`: manifest, wyniki, logi, bramki) oraz narzędzia `tools/` (lokalnie, ignorowane przez Git).

## Środowisko (skrót; źródło: [ENVIRONMENT.md](ENVIRONMENT.md))

Windows 11 Pro (konfiguracja środowiska: R-19) · Ryzen 5 5600H (6C/12T) · 31,4 GiB RAM · RTX 3060 Laptop 6 GiB + iGPU AMD (+ Microsoft Basic Render Driver) · 2× NVMe · **Rust 1.100.1 / cargo 1.100.1 / clippy 0.1.100 / rustfmt 1.11.0 (rustup 1.29.3, bez zmiany PATH)** · cargo-audit 0.23.0 · cargo-deny 0.22.2 (lokalnie, `tools/`) · MSVC link.exe 14.29.30158 (VS 2019) · Windows SDK 10.0.19041.0 · FFmpeg 8.1 (GPL, tylko dev) · Git 2.38.1 · brak PresentMon. Zmiana stanu systemu między sesjami (liczba procesów/wątków) wpływa na koszt odczytu wątków harnessu (L-30).

## Wyniki bramek

- Phase 00 (historyczna): [raport fazy](phases/PHASE_00_FOUNDATION.md#wyniki-bramek). Zapisy ręczne: [MANUAL_REVIEWS.md](MANUAL_REVIEWS.md).
- **Task 005:** wyniki końcowych bramek, testów negatywnych (58 przypadków), pomiarów i rozliczenie P010R/AR/AC: [raport końcowy §K–§L](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md#k-wyniki-bramek-jakości).
- **Pomiary Task 005 (zamrożony build, manifest, jedno urządzenie, własne okno syntetyczne, ok. 89,6 min aktywnych):** PASS — A03F (99,994%), A15F, A05F, A06F, A07R2-A ×2, A07R2-B ×2, A08F, A09F, A11R2 ×3, A12 (za zgodą), A13F, A14F, H01–H05, H10@100 ms, GPUPROBE, TESTS; **FAIL — A04R2, H10@1000 ms ×3**; **NOT RUN — A10F** (budżet).

## Decyzje i ryzyka

- Decyzje: [DECISIONS.md](DECISIONS.md) — ADR 0001–0003, 0005, 0008 Accepted; ADR 0004, 0006, 0007 Proposed; **D-022 ZATWIERDZONA jako kierunek ograniczonego PoC**; D-026…D-030 (reguła commita, kryteria A04R2/A07R2/A11R2, manifest, PowerShell, zgody Task 005); D-011 (licencja aplikacji) otwarta.
- Ryzyka: [KNOWN_ISSUES.md](KNOWN_ISSUES.md) — R-01…R-19 (R-03, R-04, R-08 nadal **otwarte**), ograniczenia L-01…L-30 (nowe: L-25 ważność A12, L-26 zasoby GPU/jądra nieprzypisywalne, L-27 granice kryteriów A07R2, L-28 budżet, L-29 pominięte sloty, L-30 koszt odczytu wątków).
- Pomiary: **brak pomiarów aplikacji**; PoC capture na własnym oknie testowym i jednym monitorze (A12 powtórzony za zgodą w Task 005); harness na procesach testowych ([PERFORMANCE.md §7](PERFORMANCE.md#7-wyniki-pomiarów), §7.5 (Task 005)).

## Blokery

1. Każde kolejne przechwytywanie **monitora/gry** wymaga osobnej zgody i potwierdzenia celu (zgoda Task 005 na A12 wykorzystana jednorazowo).
2. Brak zgody na PresentMon, audio/mikrofon, gry, zmiany konfiguracji środowiska, `git push`, **commit** (do przeglądu koordynatora; commit wymaga zgody i spełnienia jej warunków — D-026).
3. Decyzje koordynatora przed P01-D: (a) tolerancja pominiętych slotów w scenariuszu nieprzeciążonym (A04R2, L-29); (b) kryterium H10 wobec zmiennego kosztu odczytu wątków (L-30); (c) czy A10 ma zostać powtórzony na finalnym buildzie (NOT RUN, L-25); (d) zatwierdzenie stanu Task 005 i zgoda na commit.
4. Brak decyzji o licencji aplikacji (D-011) — nie blokuje P01.
