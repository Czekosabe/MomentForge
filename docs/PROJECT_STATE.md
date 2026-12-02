# PROJECT_STATE — aktualny, faktyczny stan projektu

Źródło prawdy o tym, **co faktycznie istnieje**. Aktualizować na końcu każdego zadania. Nie traktować jako dowodu aktualności bez weryfikacji (protokół: [CLAUDE.md](../CLAUDE.md)). Punkt wznowienia: [HANDOFF.md](HANDOFF.md).

**Ostatnia aktualizacja:** 2026-12-01 (Task 008: P01-G domknięcie ograniczone (bez commita), P01-H wykonane — niezatwierdzone, niezacommitowane)

## Faza

| Pole | Wartość |
|---|---|
| Faza zamknięta | **Phase 00 — Project Foundation: ZAMKNIĘTA, zatwierdzona przez koordynatora, data zamknięcia 2026-11-30** ([raport fazy](phases/PHASE_00_FOUNDATION.md#zamknięcie-phase-00)); baseline: commit w [BASELINES.md](BASELINES.md) |
| Faza bieżąca | **Phase 01 — Technical Proof of Concept: W TOKU.** Zatwierdzone przez koordynatora: P01-0; implementacja P01-0R. **Wykonane, NIEZATWIERDZONE:** P01-A, P01-AR oraz **Task 005** (izolacja procesowa capture + finalna rewalidacja; [raport końcowy](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md)). **P01-D: wykonane (Task 006) i DOMKNIĘTE W OGRANICZONYM ZAKRESIE (Task 007; do przeglądu koordynatora), zacommitowane lokalnie** ([raport](phases/PHASE_01_P01_D_HARDWARE_ENCODING.md), [§15](phases/PHASE_01_P01_D_HARDWARE_ENCODING.md#15-task-007--ograniczone-domknięcie-p01-d-2026-12-01)): dwie działające sprzętowe ścieżki H.264 zintegrowane z workerem — NVENC i AMD VCN; V4 potwierdzone; przyczyna pominiętych slotów AMD→AMD zmierzona i naprawiona (AMD→AMD **niekwalifikowane do automatycznego wyboru**); twardy limit zapisu; historyczne FAIL D04 i D07–D10 zachowane. **P01-G (odtwarzacz i mikser, Task 007 część C): wykonane, NIEZATWIERDZONE, kod niezacommitowany** ([raport](phases/PHASE_01_P01_G_PLAYBACK.md): Media Foundation Source Reader, G01–G12 PASS, sprzętowe dekodowanie H.264 z V4 na obu GPU, seek, mikser 1–8 ścieżek; HEVC nieobsługiwane). **P01-H, P01-B/C/E/F NIE rozpoczęte.** **P01-B/C/E–F NIE rozpoczęte.** Phase 01 nie jest ukończona |
| Ostatnie zakończone zadanie | **Task 006** (część A: capture domknięte i zacommitowane; część B: P01-D wykonane, patrz wyżej). Wcześniej Task 005 (zaakceptowany przez koordynatora w raportowanym zakresie; domknięty w Task 006 część A: **A04R3 PASS, H10R PASS**). **Dwa FAIL Task 005 zachowane historycznie:** **A04R2** (1 pominięty slot w fazie animowanej; reszta kontroli PASS, L-29) i **H10 @1000 ms ×3** (p95 kosztu ticku 11,1–11,8 ms > 5 ms; przyczyna: koszt odczytu wątków zależny od stanu systemu, brak regresji względem `9bc7493`, L-30). **Historyczne FAIL zachowane:** A04R, A07R `same-item`, A11R |

## Git (stan faktyczny)

Gałąź: `main`
Liczba commitów: 7
Zdalne repozytorium: brak
Uwagi: commit 1 = baseline Phase 00 (D-012); commit 2 = `feat(poc): establish validated measurement harness and quality gates` (P01-0 + P01-0R, D-017); commit 3 = `9bc7493` `feat(poc): validate video capture lifecycle and frame scheduling` — lokalny checkpoint nieukończonej pracy, **nie** zweryfikowany baseline ([D-026](DECISIONS.md)); commit 4 = `feat(poc): complete validated capture and process isolation baseline` — **zweryfikowany fundament capture** (Task 005 + Task 006 część A: izolacja procesowa Supervisor + Worker, A07R2, A11R2, A03F, A04R3, H10R, manifest pomiarowy, bramki PASS). commit 5 = `feat(poc): establish hardware video encoding baseline` — **kod i dokumentacja P01-D (Task 006 część B + domknięcie Task 007)** oraz utrwalenie wymagań właściciela (Task 007 część A), za warunkową zgodą właściciela po spełnieniu bramek; **bez kodu P01-G**. commit 6 = `b2d6b38` `feat(poc): establish limited media playback and audio mixing baseline` (P01-G jako **ograniczony baseline badawczy**, Task 009; bramka `-Strict` PASS=17, 187 testów; `sink.rs` niezgodny bajt w bajt z `manifest-a.json` — [raport G §18](phases/PHASE_01_P01_G_PLAYBACK.md#18-uzupełnienie-akceptacyjne-i-zakres-commita-task-009-2026-12-02)); commit 7 = baseline UI P01-H (ograniczony baseline badawczy, wraz z dokumentacją obu zakresów Task 008). **Task 009 (2026-12-02):** za zgodą właściciela **jednorazowo przepisano lokalną, nigdy nieopublikowaną historię** (commity 1–5: usunięty trailer współautorstwa, autor i committer = tożsamość właściciela z adresem GitHub noreply; drzewa plików identyczne, zweryfikowane); kopia sprzed przepisania: lokalna gałąź `backup/pre-rewrite` (nie publikowana); hashe w dokumentacji zaktualizowane (odwzorowanie starych → nowych hashy: [BASELINES.md](BASELINES.md)). Bez push. Hashe: `git log --oneline`. Skrypt `scripts/check-docs.ps1` porównuje linię „Liczba commitów” z rzeczywistością.

## Zawartość repozytorium (poza baseline)

- Logo: `assets/branding/Logo MomentForge.png` — **nietknięte** (SHA-256 w [BRANDING.md](BRANDING.md), kontrole Q-03/DOC-04/G0-04).
- Kod **eksperymentalny** (nie produkcyjny): `poc/toolchain-smoke`, `poc/measurement-harness` (`mf-harness`, `mf-target`, `examples/ws_anomaly.rs`), `poc/capture-poc` (`mf-source`, `mf-capture`, **`mf-worker`**, **`mf-supervisor`**, `mf-fake-worker` (test double), **`mf-encode`, `mf-encode-dgpu`, `mf-worker-dgpu` (P01-D)**; moduły: `wgc`, `dxgi_dup`, `scheduler`, `texpool`, `stream_stats`, `identity`, `handles`, `lifecycle`, `compare`, `gpuinfo`, `source`, `ids`, **`ipc`, `supervisor`, `worker`, `isolation`, `criteria`, `phases`**, **P01-D: `mfenc`, `nv12`, `scene`, `encode_pipeline`, `probe`**); `poc/playback-poc` (**P01-G**: `mf-play`; moduły `media`, `clock`, `mixer`, `sink`, `player`, `sysinfo`); workspace `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` (rustc **1.100.1**), `clippy.toml`, `deny.toml`.
- Skrypty: `env.ps1`, `check-docs.ps1`, `quality.ps1` (quick/full/measure, `-Strict`, **Q-18 / `-ManifestPath`**), `measure-lib.ps1`, **`measure-manifest.ps1`**, `run-p010-measurements.ps1`, `run-p01a.ps1`, `run-p01ar.ps1`, **`run-task005.ps1`**, **`run-p01d.ps1`, `run-p01d-supplement.ps1`, `measure-manifest-ext.ps1`, `harness-profiles.ps1`, `check-ps-scripts.ps1`, `test-p01d-parallel.ps1`, `run-p01g.ps1`, `make-p01g-media.ps1`**, `test-gates.ps1` (**58 przypadki**), `install-cargo-tools.ps1`.
- Dokumentacja: komplet Phase 00 + [MANUAL_REVIEWS.md](MANUAL_REVIEWS.md), [DEPENDENCIES.md](DEPENDENCIES.md), [UNSAFE_INVENTORY.md](UNSAFE_INVENTORY.md), [BASELINES.md](BASELINES.md), raporty P01-0, P01-0R, P01-A, P01-AR (z dopiskami Task 005), **[raport końcowego domknięcia](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md)**, ADR 0005 (Accepted), 0006/0007 (Proposed), **ADR 0008 (Accepted jako kierunek ograniczonego PoC)**, **ADR 0009 (Proposed — ścieżka kodowania sprzętowego, Media Foundation)**, [raport P01-D](phases/PHASE_01_P01_D_HARDWARE_ENCODING.md).
- Surowe pomiary: `perf-results/` (w tym `perf-results/task005/`: manifest, wyniki, logi, bramki) oraz narzędzia `tools/` (lokalnie, ignorowane przez Git).

## Środowisko (skrót; źródło: [ENVIRONMENT.md](ENVIRONMENT.md))

Windows 11 Pro (konfiguracja środowiska: R-19) · Ryzen 5 5600H (6C/12T) · 31,4 GiB RAM · RTX 3060 Laptop 6 GiB + iGPU AMD (+ Microsoft Basic Render Driver) · 2× NVMe · **Rust 1.100.1 / cargo 1.100.1 / clippy 0.1.100 / rustfmt 1.11.0 (rustup 1.29.3, bez zmiany PATH)** · cargo-audit 0.23.0 · cargo-deny 0.22.2 (lokalnie, `tools/`) · MSVC link.exe 14.29.30158 (VS 2019) · Windows SDK 10.0.19041.0 · FFmpeg 8.1 (GPL, tylko dev) · Git 2.38.1 · brak PresentMon. Zmiana stanu systemu między sesjami (liczba procesów/wątków) wpływa na koszt odczytu wątków harnessu (L-30).

## Wyniki bramek

- Phase 00 (historyczna): [raport fazy](phases/PHASE_00_FOUNDATION.md#wyniki-bramek). Zapisy ręczne: [MANUAL_REVIEWS.md](MANUAL_REVIEWS.md).
- **Task 007 część C (P01-G):** pełna bramka `-Strict` PASS=17 (179 testów), manifest `manifest-d.json` PASS przed i po pomiarach; G01–G12 **PASS** (zakres: syntetyczne materiały, bez okna i urządzenia audio); szczegóły: [raport P01-G](phases/PHASE_01_P01_G_PLAYBACK.md).
- **Task 006 część B (P01-D), stan na koniec zadania:** pełna bramka `-Strict` PASS=16 przed zamrożeniem (169 testów debug i release), testy negatywne 58/58 (przed pomiarami), manifest podstawowy i rozszerzony PASS przed i po pomiarach; wyniki scenariuszy D01–D15: **PASS** D01, D02, D03, D05, D06, D11, D12, D13, D14, D15; **FAIL** D04 (AMD→AMD 6,6% pominiętych slotów), D07–D10 (formalnie, usterka skryptu — dane rozmiarów poprawne, jakość uzupełniona osobnym pomiarem 14/14 PASS); szczegóły i liczby w [raporcie P01-D](phases/PHASE_01_P01_D_HARDWARE_ENCODING.md).
- **Task 005:** wyniki końcowych bramek, testów negatywnych (58 przypadków), pomiarów i rozliczenie P010R/AR/AC: [raport końcowy §K–§L](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md#k-wyniki-bramek-jakości).
- **Pomiary Task 005 (zamrożony build, manifest, jedno urządzenie, własne okno syntetyczne, ok. 89,6 min aktywnych):** PASS — A03F (99,994%), A15F, A05F, A06F, A07R2-A ×2, A07R2-B ×2, A08F, A09F, A11R2 ×3, A12 (za zgodą), A13F, A14F, H01–H05, H10@100 ms, GPUPROBE, TESTS; **FAIL — A04R2, H10@1000 ms ×3**; **NOT RUN — A10F** (budżet).

## Decyzje i ryzyka

- Decyzje: [DECISIONS.md](DECISIONS.md) — ADR 0001–0003, 0005, 0008 Accepted; ADR 0004, 0006, 0007, 0010 Proposed, 0009 Accepted (ścieżka badawcza); **D-034** (ścieżka kodowania MF, propozycja); **D-022 ZATWIERDZONA jako kierunek ograniczonego PoC**; D-026…D-030 (reguła commita, kryteria A04R2/A07R2/A11R2, manifest, PowerShell, zgody Task 005); D-011 (licencja aplikacji) otwarta.
- Ryzyka: [KNOWN_ISSUES.md](KNOWN_ISSUES.md) — R-01…R-19 (R-03, R-04, R-08 nadal **otwarte**), ograniczenia L-01…L-40 (P01-G: L-37…L-40) (**P01-D: L-31…L-34**; wcześniej L-25 ważność A12, L-26 zasoby GPU/jądra nieprzypisywalne, L-27 granice kryteriów A07R2, L-28 budżet, L-29 pominięte sloty, L-30 koszt odczytu wątków).
- Pomiary: **brak pomiarów aplikacji**; PoC capture na własnym oknie testowym i jednym monitorze (A12 powtórzony za zgodą w Task 005); harness na procesach testowych ([PERFORMANCE.md §7](PERFORMANCE.md#7-wyniki-pomiarów), §7.5 (Task 005)).

## Blokery

1. Każde kolejne przechwytywanie **monitora/gry** wymaga osobnej zgody i potwierdzenia celu (zgoda Task 005 na A12 wykorzystana jednorazowo).
2. Brak zgody na PresentMon, audio/mikrofon, gry, zmiany konfiguracji środowiska, `git push`, **commit** (do przeglądu koordynatora; commit wymaga zgody i spełnienia jej warunków — D-026).
3. Decyzje koordynatora po P01-D: (a) zatwierdzenie/zmiana wyboru ADR 0009 (MF) i zakresu porównania z natywnym NVENC/AMF/FFmpeg; (b) D04 AMD→AMD — czy badać przyczynę pominiętych slotów przed dalszymi fazami; (c) polityka dopełniania CBR (AMD dopełnia do celu, NVIDIA nie); (d) **zgoda na commit kodu P01-D** (warunki: komplet bramek PASS — sprawdzić ponownie przed commitem).
4. Brak decyzji o licencji aplikacji (D-011) — nie blokuje P01.

## Stan po Task 008 (2026-12-01)

- **HEAD przed Task 009: `2cfa405`** (5 commitów lokalnych). **Stan Git po Task 009 część A:** kod P01-G i P01-H zacommitowane osobno (commity 6 i 7), patrz sekcja Git powyżej; niezacommitowany pozostaje wyłącznie nowy kod i dokumentacja Task 009.
- **P01-G:** ograniczony baseline dekodowania H.264 i miksowania; G09R PASS; tożsamość ścieżek z kontenera; **L38-B FAIL w rejestrze** (plateau w 600 cyklach); brak commita — [raport §17](phases/PHASE_01_P01_G_PLAYBACK.md#17-domknięcie-p01-g--task-008-część-a-2026-12-01), D-043.
- **P01-H:** okno egui/eframe 0.37.0 + wgpu (DX12): biblioteka do 50 000 klipów płynna (p99 interwału 7,8 ms przy 144 Hz), wideo 1080p60 w oknie 1199/1200 klatek, **nie zero-copy**; HUI-09 anulowanie FAIL w oficjalnym (wariant wolnego I/O PASS) — [raport](phases/PHASE_01_P01_H_UI_PERFORMANCE.md), [ADR 0012](adr/0012-ui-framework-egui.md).
- **Bramki:** `quality.ps1 -Mode full -Strict` PASS=17 (192 testy); `check-docs.ps1 -Mode All` PASS; zależności: `Cargo.lock` 351 wpisów (346 zewnętrznych pakietów) (122 kompilowane na Windows), `deny.toml` + `Zlib`, `ISC`.
- **Nie rozpoczęto:** P01-B/C/E/F, produkcyjna biblioteka (SQLite, skaner), edytor, Export Engine, nagrywanie mikrofonu/aplikacji, urządzenie audio.
- Zakres Phase 01 **nie jest ukończony.**
