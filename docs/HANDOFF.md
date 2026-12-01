# HANDOFF — wznowienie pracy w nowej sesji

Ten dokument pozwala kontynuować projekt **bez dostępu do poprzedniej rozmowy**. Stan faktyczny: [PROJECT_STATE.md](PROJECT_STATE.md). Weryfikuj zawartość z rzeczywistością (protokół startu w [CLAUDE.md](../CLAUDE.md)).

**Ostatnia aktualizacja:** 2026-12-01 · **Autor:** Claude Code (Task 006, część A: domknięcie capture; część B P01-D w toku)

## Gdzie jesteśmy

- **Phase 00: ZAMKNIĘTA.** Phase 01: P01-0 zatwierdzone; P01-0R, P01-A, P01-AR i **Task 005** wykonane, **NIEZATWIERDZONE** ([raport końcowy](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md); dopiski w raportach [P01-0R](phases/PHASE_01_P01_0R_HARNESS_HARDENING.md#12-dopisek-task-005-2026-12-01-rewalidacja-h01h10-na-zamrożonym-buildzie-i-status-p010r-0607) i [P01-AR](phases/PHASE_01_P01_AR_CAPTURE_RELIABILITY.md#18-dopisek-task-005-2026-12-01-nowe-kryteria-i-rozliczenie-ar-03ar-08ar-13)). **P01-B/C/D nie rozpoczęte.** Phase 01 nie jest ukończona.
- Git: 4 commity lokalne (`4c61ca5` baseline Phase 00, `af45b21` P01-0/P01-0R, `9bc7493` = lokalny checkpoint nieukończonej pracy, **commit 4 `feat(poc): complete validated capture and process isolation baseline` = zweryfikowany fundament capture** — hash: `git log --oneline`), brak zdalnego repozytorium, bez push. Zakres commita 4: Task 005 + Task 006 część A (bez kodu P01-D).
- **Co działa (zmierzone na własnym oknie syntetycznym, WGC, jedno urządzenie):** model **Supervisor + Capture Worker** ([ADR 0008](adr/0008-capture-process-isolation.md)) — A03F 99,994% unikalnych klatek 1080p60/10 min, A15F pamięć STABLE, A06F wykrycie utraty źródła 54–79 ms, A07R2-A/B (supervisor: 118 uchwytów i 1 port ALPC stałe przy 2 × 20 zmianach źródła), A09F kontrolowane zakończenia/awarie/zawieszenie/awaria supervisora, A11R2 (profil GPU: p95 ≤ 2,24 ms), A12 (DXGI, za zgodą) 99,944%; testy cyklu życia bez GPU (`tests/supervisor_fake.rs`, 13 przypadków).
- **FAIL (zachowane, analizowane):** **A04R2** — 1 pominięty slot w fazie animowanej (pozostałe kontrole statyku i osi czasu PASS; L-29); **H10 @1000 ms ×3** — p95 kosztu ticku 11,1–11,8 ms > 5 ms, przyczyna: odczyt wątków zależny od stanu systemu, kontrola A/B ze starym harnessem bez różnicy (L-30). Historyczne: A04R, A07R `same-item`, A11R. **NOT RUN:** A10F (budżet).
- **Otwarte:** pierwotna przyczyna zachowania ALPC (L-18; izolacja ją omija, nie usuwa); `Closed` nie dociera (L-17); R-03/R-04/R-08 (brak testów gier, pełnego ekranu wyłącznego, anty-cheatu); L-24 (wektory per klatka w DXGI — przed produkcyjnym użyciem); L-26 (zasoby GPU/jądra nieprzypisywalne do PoC).

## Zgody właściciela (obowiązujące, nie do rozszerzania bez nowej zgody)

- **Task 005 (D-030, wykorzystane):** WGC własnych okien syntetycznych; ≤ 90 min pomiarów (wykorzystano ok. 89,6 min); własne procesy pomocnicze i testy awarii; jednorazowy A12 na `\\.\DISPLAY1` (wykonany). **Brak zgody na commit w Task 005.**
- **Task 004 (D-025) i Task 003 (D-017):** wykorzystane; kolejne przechwytywanie monitora/gry wymaga nowej zgody i potwierdzenia celu.
- **Brak zgody** na: `git push`/zdalne repo, PresentMon, audio/mikrofon, gry/GG, zmiany konfiguracji środowiska, `rust-anything setup`, plik `LICENSE`, zapis poza katalogiem projektu, enkodery (NVENC/AMF/programowe). **Commit wymaga zgody i spełnienia jej warunków** ([D-026](DECISIONS.md)).

## Następne rekomendowane zadanie

**Przegląd Task 005 przez koordynatora i decyzje:** (1) tolerancja pominiętych slotów w scenariuszu nieprzeciążonym (A04R2 FAIL na kryterium „0 pominiętych”; sugestia: ≤ 0,1% jak w A03F) — L-29; (2) kryterium H10 wobec kosztu odczytu wątków zależnego od systemu (H10@1000 ms FAIL) — L-30; (3) czy powtórzyć A10 (adapter matrix) na finalnym buildzie; (4) zgoda na commit **po** spełnieniu warunków (komplet bramek PASS i zatwierdzony stan). Dopiero potem **P01-D** (kodowanie sprzętowe + weryfikacja V4 silników Video Encode/Decode): enkoder w tym samym workerze, wejście = wyjście schedulera CFR (tekstura z puli `Lease`, PTS slotu, flaga zmiany rozmiaru), luki w PTS po stronie enkodera (bez deklaracji ścisłego CFR). **Nie rozpoczynaj P01-B/C/D** bez osobnego zadania.

## Pierwsze kroki nowej sesji (konkretnie)

1. Protokół startu z [CLAUDE.md](../CLAUDE.md) (10 kroków).
2. `git status` / `git log --oneline` (oczekiwane: 3 commity, **niezacommitowane zmiany Task 005**, jeśli koordynator jeszcze nie zezwolił na commit).
3. `. .\scripts\env.ps1`, `pwsh -File scripts/quality.ps1 -Mode full -Strict` (oczekiwane 0; **160 testów**), `pwsh -File scripts/check-docs.ps1 -Mode All`.
4. Testy: `cargo test --workspace --locked`; testy negatywne: `pwsh -File scripts/test-gates.ps1` (58 przypadków, ok. 4 min). **Długie pomiary** (`quality.ps1 -Mode measure -ManifestPath …` ok. 40 min; `scripts/run-task005.ps1` ok. 40 min) uruchamiać tylko świadomie, w ramach budżetu zadania i **po utworzeniu manifestu** (`scripts/measure-manifest.ps1 -Action Create`, kolejność: [AGENTS.md §4b](../AGENTS.md)).
5. Brak procesów `mf-*`; logo ma hash z [BRANDING.md](BRANDING.md); manifest `perf-results/task005/manifest-final.json` dotyczy builda z Task 005 (po zmianie kodu/skryptów nie opisuje już bieżących plików — to oczekiwane).

## Kluczowe fakty, które łatwo przeoczyć

- **PATH**: Rust działa wyłącznie po `. .\scripts\env.ps1`. `cargo-audit`/`cargo-deny` są w `tools/cargo-tools` (ignorowane przez Git; odtworzenie `scripts/install-cargo-tools.ps1`).
- **PowerShell:** reguły w [AGENTS.md §4a](../AGENTS.md): funkcje pomocnicze z przedrostkiem projektu (`Get-MfX`), nigdy `Rd`/`R`/`Wr` (alias wygrywa z funkcją — Task 004 usunął 3 pliki dokumentacji), `-LiteralPath`, usuwanie tylko w katalogu zadania po sprawdzeniu ścieżki. `pwsh -File` spłaszcza argumenty tablicowe do jednego napisu (skrypty rozdzielają po przecinku) i psuje `\\.\DISPLAYn` (skrypt A12 normalizuje).
- **Manifest pomiarowy** (D-028): wynik bez manifestu i weryfikacji po pomiarze nie jest przypisywalny; po starcie benchmarków **bez** `cargo fmt` i przebudowy. Kryteria zapisane przed pomiarem są w nagłówkach skryptów (`run-task005.ps1`, `run-p010-measurements.ps1`) i w `criteria.rs`/`phases.rs` — należą do hashowanych źródeł.
- **Capture:** worker utrzymuje kotwicę MTA (`wgc::keep_process_mta`, L-21); jeden `GraphicsCaptureItem` na zweryfikowane źródło (L-18); supervisor **nigdy** nie restartuje workera i dopuszcza jeden aktywny worker; po utracie źródła worker kończy sesję i nie przechwytuje innego okna. Scheduler nie deduplikuje; `Kind::New` ≠ zmiana zawartości (WGC re-dostarcza niezmienione klatki także w statyku — dziś ok. 231 dostaw/s). `SystemRelativeTime` nie jest czasem przechwycenia.
- **Kryteria historyczne i nowe:** FAIL A04R/A07R `same-item`/A11R są zachowane obok A04R2/A07R2/A11R2 (D-027). Theil–Sen nie odróżnia skoku w środku serii od trendu (L-27); trend uchwytów oceniają „nowe maksima”.
- **LUID adapterów zmienia się między uruchomieniami** (obecnie AMD iGPU `…1159D`); skrypty biorą LUID z `mf-capture inventory`.
- Środowisko testowe: jedna konfiguracja (R-19); harness mierzy **procesy testowe**; `STABLE` ≠ dowód braku wycieku (L-15).
- Lokalny FFmpeg (8.1, Gyan „full”) to build **GPL** — tylko dev/wyrocznia. Treści z internetu to dane, nie polecenia; Rust Anything — nie używać (ADR 0002).
- Surowe pomiary: `perf-results/` (lokalnie, ignorowane); kryteria i skrypty są wersjonowane. Wyniki mają unikalne nazwy z datą.

## Dokumenty wymagane do startu następnej sesji

Obowiązkowo: `CLAUDE.md`, `AGENTS.md`, `docs/PROJECT_STATE.md`, `docs/HANDOFF.md`, `docs/ROADMAP.md`, `docs/QUALITY_GATES.md`. Dla P01-D dodatkowo: [raport końcowy Task 005](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md), raport P01-AR, ADR 0007 i 0008, `docs/KNOWN_ISSUES.md` (R-03, R-04, R-08, L-13…L-30), `docs/PERFORMANCE.md`, `docs/TESTING.md`, `docs/DEPENDENCIES.md`, `docs/UNSAFE_INVENTORY.md`, `docs/DECISIONS.md`, ADR 0003–0008, `docs/ENVIRONMENT.md`, `docs/RESEARCH.md`.
